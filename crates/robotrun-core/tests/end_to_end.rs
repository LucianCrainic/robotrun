//! Session + Engine wired the way every front-end wires them (ADR 0001 D3):
//! commands → effects → engine → events → session.
use robotrun_core::{
    config::Config,
    discovery,
    engine::Engine,
    protocol::{Command, CoreEvent, Effect, Notice, RunOutcome},
    session::Session,
    tree::NodeKind,
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Receiver;

fn demo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo")
}

/// The front-end loop: route engine effects, feed events back, collect
/// front-end effects, until `done` says the interesting part is over.
async fn drive(
    session: &mut Session,
    engine: &Engine,
    events: &mut Receiver<CoreEvent>,
    effects: Vec<Effect>,
    done: impl Fn(&Effect) -> bool,
) -> Vec<Effect> {
    let mut pending = effects;
    let mut seen = vec![];
    loop {
        for effect in pending.drain(..) {
            if effect.is_engine() {
                engine.execute(effect);
            } else {
                let stop = done(&effect);
                seen.push(effect);
                if stop {
                    return seen;
                }
            }
        }
        let event = tokio::time::timeout(Duration::from_secs(60), events.recv())
            .await
            .expect("engine went quiet")
            .expect("engine stopped");
        pending = session.handle(event, Instant::now());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn refresh_round_trips_through_the_engine() {
    let project = discovery::discover(&demo(), true).unwrap();
    let tests = project.tests.len();
    let mut session = Session::new(project, Config::default(), true);
    let (engine, mut events) = Engine::spawn();
    let effects = session.apply(Command::Refresh, Instant::now());
    assert!(session.refreshing());
    let seen = drive(&mut session, &engine, &mut events, effects, |effect| {
        matches!(effect, Effect::Notify(Notice::Refreshed { .. }))
    })
    .await;
    assert!(matches!(seen[0], Effect::Notify(Notice::Refreshing)));
    assert!(!session.refreshing());
    assert_eq!(session.project().tests.len(), tests);
    assert_eq!(engine.shutdown().await, Default::default());
}

#[tokio::test(flavor = "multi_thread")]
async fn discover_select_plan_run_and_associate_results_on_the_demo() {
    let Ok(python) = std::env::var("ROBOTRUN_TEST_PYTHON") else {
        eprintln!("skipped: set ROBOTRUN_TEST_PYTHON to a Robot Framework 7 Python");
        return;
    };
    let artifacts = tempfile::tempdir().unwrap();
    let config = Config {
        python: Some(python),
        output_dir: artifacts.path().join("results"),
        ..Config::default()
    };
    let project = discovery::discover(&demo(), true).unwrap();
    let mut session = Session::new(project, config, true);
    // Select one suite the way a click or Space on its row does.
    let suite = session
        .tree()
        .nodes()
        .iter()
        .find(|node| node.kind == NodeKind::Suite && node.label.starts_with("T01"))
        .expect("demo suite T01")
        .clone();
    session.apply(
        Command::ToggleSelection {
            key: suite.key.clone(),
        },
        Instant::now(),
    );
    assert_eq!(session.selected().len(), suite.tests.len());
    let review = session.apply(Command::ReviewSelection, Instant::now());
    assert!(matches!(
        review.as_slice(),
        [Effect::Notify(Notice::Review { tests })] if *tests == suite.tests.len()
    ));
    let effects = session.apply(Command::ConfirmRun, Instant::now());
    assert!(session.run().active());
    let (engine, mut events) = Engine::spawn();
    let seen = drive(&mut session, &engine, &mut events, effects, |effect| {
        matches!(effect, Effect::Notify(Notice::RunFinished(_)))
    })
    .await;
    assert!(matches!(seen[0], Effect::RunStarted));
    assert!(
        seen.iter()
            .any(|effect| matches!(effect, Effect::StatusChanged { .. })),
        "live console statuses reach the front-end"
    );
    let Some(Effect::Notify(Notice::RunFinished(outcome))) = seen.last() else {
        unreachable!()
    };
    assert!(
        matches!(outcome, RunOutcome::Passed | RunOutcome::Failures),
        "{outcome:?}: {:?}",
        session.run().result_error
    );
    let run = session.run();
    assert!(!run.active());
    assert_eq!(run.results.len(), suite.tests.len());
    for &test in &suite.tests {
        let id = &session.project().tests[test].id;
        assert!(run.result_by_id.contains_key(id), "{id} not associated");
        assert!(session.status_of(test).is_some());
    }
    assert!(artifacts.path().join("results").read_dir().unwrap().count() == 1);
    assert_eq!(engine.shutdown().await, Default::default());
}

/// A project opened above its tests (a repository root with `target/` and a
/// virtual environment beside them) runs from the directory holding the
/// suites, and every result still lands on its test, live and at the end.
#[tokio::test(flavor = "multi_thread")]
async fn a_project_opened_above_its_suites_runs_from_them_and_keeps_every_identity() {
    let Ok(python) = std::env::var("ROBOTRUN_TEST_PYTHON") else {
        eprintln!("skipped: set ROBOTRUN_TEST_PYTHON to a Robot Framework 7 Python");
        return;
    };
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap().join("repo");
    let suites = root.join("examples/demo");
    std::fs::create_dir_all(&suites).unwrap();
    for entry in std::fs::read_dir(demo()).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            std::fs::copy(&path, suites.join(path.file_name().unwrap())).unwrap();
        }
    }
    std::fs::create_dir_all(root.join("target/debug")).unwrap();
    std::fs::write(root.join("target/debug/broken.robot"), "not a suite").unwrap();
    let config = Config {
        python: Some(python),
        output_dir: scratch.path().join("results"),
        ..Config::default()
    };
    let project = discovery::discover(&root, true).unwrap();
    assert_eq!(
        project.robot_root.as_ref().map(|(dir, _)| dir),
        Some(&suites)
    );
    let mut session = Session::new(project, config, true);
    let suites: Vec<_> = (session.tree().nodes().iter())
        .filter(|node| node.kind == NodeKind::Suite)
        .map(|node| node.key.clone())
        .collect();
    for key in suites {
        session.apply(Command::ToggleSelection { key }, Instant::now());
    }
    let tests = session.project().tests.len();
    assert_eq!(session.selected().len(), tests);
    session.apply(Command::ReviewSelection, Instant::now());
    let effects = session.apply(Command::ConfirmRun, Instant::now());
    let (engine, mut events) = Engine::spawn();
    let seen = drive(&mut session, &engine, &mut events, effects, |effect| {
        matches!(effect, Effect::Notify(Notice::RunFinished(_)))
    })
    .await;
    let args = &session.run().last_plan.as_ref().unwrap().args;
    assert!(args.ends_with(&[
        "--name".into(),
        "Repo.Examples.Demo".into(),
        "--".into(),
        root.join("examples/demo").to_str().unwrap().into(),
    ]));
    let live: std::collections::HashSet<_> = (seen.iter())
        .filter_map(|effect| match effect {
            Effect::StatusChanged { id, .. } => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(
        live.len(),
        tests,
        "each test's status arrives while it runs"
    );
    let run = session.run();
    assert_eq!(run.results.len(), tests, "{:?}", run.result_error);
    for test in &session.project().tests {
        assert!(
            run.result_by_id.contains_key(&test.id),
            "{} not associated",
            test.id
        );
    }
    assert_eq!(engine.shutdown().await, Default::default());
}
