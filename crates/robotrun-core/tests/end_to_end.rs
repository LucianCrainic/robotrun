//! Session + Engine wired the way every front-end wires them (ADR 0001 D3):
//! commands → effects → engine → events → session.
use robotrun_core::{
    config::Config,
    discovery,
    engine::Engine,
    execution::results::Status,
    protocol::{Command, CoreEvent, Effect, Notice, RunOutcome},
    session::Session,
    tree::NodeKind,
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Receiver;

// On Windows this also lets the test program lead the runs it starts.
mod common;

fn demo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/demo")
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
    let root = robotrun_core::dirs::canonicalize(scratch.path())
        .unwrap()
        .join("repo");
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
        root.join("examples").join("demo").to_str().unwrap().into(),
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

/// Names Robot resolves or that repeat: the whole project runs, and every
/// result finds its test although Robot reports `Price ${1+1}` as `Price 2`.
#[tokio::test(flavor = "multi_thread")]
async fn resolved_and_repeated_names_run_and_find_their_results() {
    let Ok(python) = std::env::var("ROBOTRUN_TEST_PYTHON") else {
        eprintln!("skipped: set ROBOTRUN_TEST_PYTHON to a Robot Framework 7 Python");
        return;
    };
    let scratch = tempfile::tempdir().unwrap();
    let root = robotrun_core::dirs::canonicalize(scratch.path())
        .unwrap()
        .join("project");
    std::fs::create_dir_all(&root).unwrap();
    let tests = [
        ("Ordinary", Status::Pass),
        ("Price ${1+1}", Status::Pass),
        (r"C:\\temp", Status::Fail),
        ("Twin", Status::Pass),
        ("Twin", Status::Fail),
        ("${EMPTY}Ordinary", Status::Fail),
    ];
    let mut suite = String::from("*** Test Cases ***\n");
    for (name, status) in tests {
        let step = match status {
            Status::Pass => "No Operation",
            _ => "Fail",
        };
        suite.push_str(&format!("{name}\n    {step}\n"));
    }
    std::fs::write(root.join("names.robot"), suite).unwrap();
    let config = Config {
        python: Some(python),
        output_dir: scratch.path().join("results"),
        ..Config::default()
    };
    let project = discovery::discover(&root, true).unwrap();
    let mut session = Session::new(project, config, true);
    let (engine, mut events) = Engine::spawn();
    let finished = |effect: &Effect| matches!(effect, Effect::Notify(Notice::RunFinished(_)));

    session.apply(Command::ReviewProject, Instant::now());
    let effects = session.apply(Command::ConfirmRun, Instant::now());
    let seen = drive(&mut session, &engine, &mut events, effects, finished).await;
    assert_eq!(session.run().result_error, None);
    let expected: Vec<_> = tests.iter().map(|(_, status)| Some(*status)).collect();
    let statuses: Vec<_> = (0..tests.len())
        .map(|test| session.status_of(test))
        .collect();
    assert_eq!(statuses, expected);
    // The console alone had marked all of them: nothing was left to correct.
    let before_the_end = (seen.iter())
        .take_while(|effect| !matches!(effect, Effect::RunEnded))
        .filter(|effect| matches!(effect, Effect::StatusChanged { .. }))
        .count();
    assert_eq!(before_the_end, tests.len());

    // On its own, such a test is selected by the name in the file.
    for (test, (name, status)) in tests.iter().enumerate().take(3) {
        let key = (session.tree().nodes().iter())
            .find(|node| node.kind == NodeKind::Test && node.tests == [test])
            .unwrap()
            .key
            .clone();
        session.apply(Command::ReviewNode { key }, Instant::now());
        let effects = session.apply(Command::ConfirmRun, Instant::now());
        assert!(session.run().active(), "{name} is not refused");
        drive(&mut session, &engine, &mut events, effects, finished).await;
        assert_eq!(session.run().result_error, None, "{name}");
        assert_eq!(session.run().results.len(), 1, "{name}");
        assert_eq!(session.status_of(test), Some(*status), "{name}");
    }
    assert_eq!(engine.shutdown().await, Default::default());
}

/// Thirty tests in one suite, with everything that rewrites Robot's console
/// line: long names sharing a truncated prefix, documentation, console
/// output, warnings between markers, more keywords than marker room,
/// templates, multi-line failures and skips. Each one is marked live.
#[tokio::test(flavor = "multi_thread")]
async fn every_test_of_a_large_suite_is_marked_live() {
    let Ok(python) = std::env::var("ROBOTRUN_TEST_PYTHON") else {
        eprintln!("skipped: set ROBOTRUN_TEST_PYTHON to a Robot Framework 7 Python");
        return;
    };
    let scratch = tempfile::tempdir().unwrap();
    let root = robotrun_core::dirs::canonicalize(scratch.path())
        .unwrap()
        .join("project");
    std::fs::create_dir_all(&root).unwrap();
    let mut suite =
        String::from("*** Settings ***\nDocumentation    Thirty tests.\n\n*** Test Cases ***\n");
    for i in 1..=30 {
        let name = match i % 6 {
            0 => format!(
                "T01-TC{i:02} Verify that the account lockout policy is enforced after many consecutive attempts variant {i}"
            ),
            1 => format!("T01-TC{i:02} Login Failed Then Passed"),
            _ => format!("T01-TC{i:02} Check {i}"),
        };
        suite.push_str(&name);
        suite.push('\n');
        if i % 4 == 0 {
            suite.push_str("    [Documentation]    Documented test that fails when broken.\n");
        }
        match i % 5 {
            0 => suite.push_str("    Log To Console    console output\n    Sleep    0.02s\n"),
            1 => suite.push_str("    No Operation\n    Log    careful    WARN\n    No Operation\n"),
            2 => {
                for _ in 0..11 {
                    suite.push_str("    No Operation\n");
                }
            }
            3 => {
                suite.push_str("    [Template]    Should Be True\n    True\n    1 < 2\n    2 < 3\n")
            }
            _ => suite.push_str("    Sleep    0.02s\n"),
        }
        match i % 7 {
            3 => suite.push_str("    Fail    first line\\nsecond line\n"),
            5 => suite.push_str("    Skip    not today\n"),
            _ => {}
        }
        suite.push('\n');
    }
    // Documented names Robot cuts inside ` :: `: `Name :...`, `Name ...`.
    for length in 60..=70 {
        let mut name = format!("T01-TC{length} Documented name of {length} chars ");
        while name.len() < length {
            name.push('x');
        }
        suite.push_str(&format!(
            "{name}\n    [Documentation]    Cut by the console width.\n    No Operation\n\n"
        ));
    }
    std::fs::write(root.join("T01_Large.robot"), suite).unwrap();
    let config = Config {
        python: Some(python),
        output_dir: scratch.path().join("results"),
        ..Config::default()
    };
    let project = discovery::discover(&root, true).unwrap();
    let tests = project.tests.len();
    assert_eq!(tests, 41);
    let mut session = Session::new(project, config, true);
    let key = (session.tree().nodes().iter())
        .find(|node| node.kind == NodeKind::Suite)
        .unwrap()
        .key
        .clone();
    session.apply(Command::ToggleSelection { key }, Instant::now());
    session.apply(Command::ReviewSelection, Instant::now());
    let effects = session.apply(Command::ConfirmRun, Instant::now());
    let (engine, mut events) = Engine::spawn();
    // Route effects until Robot finishes; what is live then came from the
    // console, before output.xml settles every status.
    let mut pending = effects;
    let live = loop {
        for effect in pending.drain(..) {
            if effect.is_engine() {
                engine.execute(effect);
            }
        }
        let event = tokio::time::timeout(Duration::from_secs(60), events.recv())
            .await
            .expect("engine went quiet")
            .expect("engine stopped");
        if matches!(event, CoreEvent::Finished { .. }) {
            break session.run().live.clone();
        }
        pending = session.handle(event, Instant::now());
    };
    let missing: Vec<_> = (session.project().tests.iter())
        .filter(|test| !live.contains_key(&test.id))
        .map(|test| test.name.clone())
        .collect();
    assert!(missing.is_empty(), "not marked live: {missing:#?}\n{}", {
        let logs: Vec<_> = session.run().logs.iter().map(|(_, l)| l.clone()).collect();
        logs.join("\n")
    });
    assert_eq!(engine.shutdown().await, Default::default());
}
