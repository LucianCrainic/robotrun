//! `rebot --merge` through Session + Engine with real Robot Framework
//! (ADR 0002 D6). Enabled with ROBOTRUN_TEST_PYTHON, like the other
//! real-engine tests.
use robotrun_core::{
    config::Config,
    discovery,
    engine::Engine,
    execution::{
        PlanKind,
        planner::{Scope, plan},
        results::{RunResults, Status},
        runner::{self, RunEvent},
    },
    filter::CompiledFilter,
    history::{RunMeta, write_meta},
    model::Project,
    protocol::{Command, CoreEvent, Effect, Notice, RunOutcome},
    session::{Restore, Session},
};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Receiver;

const SUITE: &str = "*** Test Cases ***
Flaky
    Should Be Equal    ${FLAKY}    pass
Steady
    No Operation
Only First
    Should Be Equal    ${FLAKY}    pass
";

fn python() -> Option<String> {
    std::env::var("ROBOTRUN_TEST_PYTHON").ok()
}

/// The absolute path of `python` (CI may give a bare name such as `python`,
/// whose `Path::parent` is empty): the interpreter's own `sys.executable`.
fn absolute_python(python: &str) -> PathBuf {
    let output = std::process::Command::new(python)
        .args(["-c", "import sys; print(sys.executable)"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let path = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    assert!(path.is_absolute(), "{}", path.display());
    path
}

/// `<temp>/project/suite.robot` and an empty history in `<temp>/results`.
struct Fixture {
    _temp: tempfile::TempDir,
    project: Project,
    results: PathBuf,
}
fn fixture() -> Fixture {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("project");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("suite.robot"), SUITE).unwrap();
    Fixture {
        _temp: temp,
        project: discovery::discover(&root, true).unwrap(),
        results: base.join("results"),
    }
}
impl Fixture {
    fn ids(&self, names: &[&str]) -> HashSet<String> {
        (self.project.tests.iter())
            .filter(|test| names.contains(&test.name.as_str()))
            .map(|test| test.id.clone())
            .collect()
    }
    fn config(&self, python: &str) -> Config {
        Config {
            python: Some(python.to_owned()),
            output_dir: self.results.clone(),
            ..Config::default()
        }
    }

    /// Run `names` (all tests when empty) with `${FLAKY}` set to `flaky` into a
    /// fresh history run directory, and record it as started at `start_ms`.
    async fn run(&self, python: &str, names: &[&str], flaky: &str, start_ms: u64) -> String {
        let config = Config {
            variables: vec![format!("FLAKY:{flaky}")],
            ..self.config(python)
        };
        let (selected, scope) = if names.is_empty() {
            (HashSet::new(), Scope::Project)
        } else {
            (self.ids(names), Scope::Selected)
        };
        let plan = plan(
            &self.project,
            &config,
            &selected,
            &CompiledFilter::default(),
            scope,
        )
        .unwrap();
        let mut handle = runner::start(plan.clone()).await.unwrap();
        let results = loop {
            let event = tokio::time::timeout(Duration::from_secs(60), handle.events.recv())
                .await
                .expect("robot went quiet")
                .expect("robot stopped");
            if let RunEvent::Finished { results, .. } = event {
                break results.unwrap();
            }
        };
        let meta = RunMeta {
            format: 1,
            start_unix_ms: start_ms,
            verdict: if results.failed() > 0 {
                "failed"
            } else {
                "passed"
            }
            .into(),
            ..RunMeta::default()
        };
        write_meta(&plan.output_dir, &meta).unwrap();
        plan.output_dir
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }
}

/// The front-end loop: route effects, feed engine events back, until an
/// event matching `until` has been handled. Returns the front-end effects.
async fn drive(
    session: &mut Session,
    engine: &Engine,
    events: &mut Receiver<CoreEvent>,
    effects: Vec<Effect>,
    until: impl Fn(&CoreEvent) -> bool,
) -> Vec<Effect> {
    let mut pending = effects;
    let mut seen = vec![];
    loop {
        for effect in pending.drain(..) {
            if effect.is_engine() {
                engine.execute(effect);
            } else {
                seen.push(effect);
            }
        }
        let event = tokio::time::timeout(Duration::from_secs(60), events.recv())
            .await
            .expect("engine went quiet")
            .expect("engine stopped");
        let stop = until(&event);
        pending = session.handle(event, Instant::now());
        if stop {
            for effect in pending.drain(..) {
                if effect.is_engine() {
                    engine.execute(effect);
                } else {
                    seen.push(effect);
                }
            }
            return seen;
        }
    }
}

/// A restored session over the fixture's history, scanned and with its
/// newest run loaded.
async fn session(fixture: &Fixture, config: Config) -> (Session, Engine, Receiver<CoreEvent>) {
    let mut session = Session::new(fixture.project.clone(), config, true);
    let (engine, mut events) = Engine::spawn();
    let effects = session.restore(Restore::default(), Instant::now());
    drive(&mut session, &engine, &mut events, effects, |event| {
        matches!(event, CoreEvent::RunLoaded { .. })
    })
    .await;
    (session, engine, events)
}

/// Merge `ids` through the review and the run path; returns the merged run's id
/// once its sidecar is recorded.
async fn merge(
    session: &mut Session,
    engine: &Engine,
    events: &mut Receiver<CoreEvent>,
    ids: &[&str],
) -> String {
    let command = Command::MergeRuns {
        ids: ids.iter().map(|id| (*id).to_owned()).collect(),
    };
    let review = session.apply(command, Instant::now());
    assert!(
        matches!(
            review.as_slice(),
            [Effect::Notify(Notice::Review { tests: 0 })]
        ),
        "{review:?}"
    );
    let effects = session.apply(Command::ConfirmRun, Instant::now());
    let seen = drive(session, engine, events, effects, |event| {
        matches!(event, CoreEvent::RunRecorded { .. })
    })
    .await;
    assert!(
        seen.iter().any(|e| matches!(
            e,
            Effect::Notify(Notice::RunFinished(
                RunOutcome::Passed | RunOutcome::Failures
            ))
        )),
        "{seen:?} {:?}",
        session.run().result_error
    );
    let viewed = session.viewed().expect("the merged run is viewed");
    viewed.id.clone()
}

fn status(session: &Session, name: &str) -> Option<Status> {
    let test = session
        .project()
        .tests
        .iter()
        .position(|test| test.name == name)
        .unwrap();
    session.status_of(test)
}
fn merged_results(session: &Session) -> &RunResults {
    let viewed = session.viewed().unwrap();
    match &viewed.results {
        robotrun_core::history::Loaded::Ready(results) => results,
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_later_pass_wins_and_tests_only_in_the_first_run_are_kept() {
    let Some(python) = python() else {
        eprintln!("skipped: set ROBOTRUN_TEST_PYTHON to a Robot Framework 7 Python");
        return;
    };
    let fixture = fixture();
    // First: Flaky and Only First fail. Then: Flaky passes; Only First is not run.
    let first = fixture.run(&python, &[], "fail", 1_000_000).await;
    let second = fixture
        .run(&python, &["Flaky", "Steady"], "pass", 2_000_000)
        .await;
    let (mut session, engine, mut events) = session(&fixture, fixture.config(&python)).await;
    assert_eq!(session.viewed().unwrap().id, second);
    assert_eq!(status(&session, "Only First"), None);

    // Marked newest first; rebot gets them oldest first.
    let merged = merge(&mut session, &engine, &mut events, &[&second, &first]).await;
    let plan = session.run().last_plan.clone().unwrap();
    assert_eq!(
        plan.kind,
        PlanKind::Merge {
            sources: vec![first.clone(), second.clone()]
        }
    );
    assert_eq!(plan.args[..3], ["-m", "robot.rebot", "--merge"]);
    let outputs: Vec<_> = plan
        .args
        .iter()
        .filter(|a| a.ends_with("output.xml") && Path::new(a).is_absolute())
        .collect();
    assert!(
        outputs[0].contains(&first) && outputs[1].contains(&second),
        "{outputs:?}"
    );

    let entry = session.viewed().unwrap();
    assert_eq!(entry.merged_from(), [first.as_str(), second.as_str()]);
    assert!(entry.meta.as_ref().unwrap().start_unix_ms > 0, "recorded");
    assert_eq!(session.history().len(), 3);
    assert_eq!(session.history()[0].id, merged);
    for artifact in [entry.output(), entry.log(), entry.report()] {
        assert!(artifact.is_file(), "{} is missing", artifact.display());
    }
    assert_eq!(entry.dir.parent(), Some(fixture.results.as_path()));

    assert_eq!(
        status(&session, "Flaky"),
        Some(Status::Pass),
        "the later run wins"
    );
    assert_eq!(status(&session, "Steady"), Some(Status::Pass));
    assert_eq!(status(&session, "Only First"), Some(Status::Fail), "kept");
    let results = merged_results(&session);
    assert_eq!(results.total(), 3);
    let flaky = results.tests.iter().find(|t| t.name == "Flaky").unwrap();
    assert!(
        flaky
            .message
            .contains("Test has been re-executed and results merged."),
        "rebot's merge message is kept: {:?}",
        flaky.message
    );
    assert!(flaky.elapsed.is_some());

    // Rerunning failures of the merged run targets what still fails.
    let review = session.apply(Command::ReviewFailed, Instant::now());
    assert!(
        matches!(
            review.as_slice(),
            [Effect::Notify(Notice::Review { tests: 1 })]
        ),
        "{review:?}"
    );
    let plan = session.review().unwrap().plan.as_ref().unwrap();
    assert_eq!(plan.test_ids, Vec::from_iter(fixture.ids(&["Only First"])));
    assert_eq!(engine.shutdown().await, Default::default());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_later_failure_wins_with_rebot_beside_the_robot_command() {
    let Some(python) = python() else {
        eprintln!("skipped: set ROBOTRUN_TEST_PYTHON to a Robot Framework 7 Python");
        return;
    };
    let fixture = fixture();
    let first = fixture.run(&python, &[], "pass", 1_000_000).await;
    let second = fixture.run(&python, &["Flaky"], "fail", 2_000_000).await;
    // `robot` beside the test Python (in `Scripts` on Windows): the merge
    // runs the `rebot` beside it.
    let interpreter = absolute_python(&python);
    let robot_name = if cfg!(windows) { "robot.exe" } else { "robot" };
    let beside = interpreter.parent().unwrap();
    let scripts = [beside.to_path_buf(), beside.join("Scripts")]
        .into_iter()
        .find(|dir| dir.join(robot_name).is_file())
        .unwrap_or_else(|| beside.to_path_buf());
    let robot = scripts.join(robot_name);
    let config = if robot.is_file() {
        Config {
            robot: robot.to_string_lossy().into_owned(),
            output_dir: fixture.results.clone(),
            ..Config::default()
        }
    } else {
        eprintln!("no robot command beside {python}; merging with python -m robot.rebot");
        fixture.config(&python)
    };
    let (mut session, engine, mut events) = session(&fixture, config.clone()).await;
    merge(&mut session, &engine, &mut events, &[&first, &second]).await;
    let plan = session.run().last_plan.clone().unwrap();
    if config.python.is_none() {
        let rebot = scripts.join(if cfg!(windows) { "rebot.exe" } else { "rebot" });
        assert_eq!(Path::new(&plan.program), rebot);
        assert_eq!(plan.args[0], "--merge");
    }
    assert_eq!(
        status(&session, "Flaky"),
        Some(Status::Fail),
        "the later run wins"
    );
    assert_eq!(status(&session, "Steady"), Some(Status::Pass));
    assert_eq!(status(&session, "Only First"), Some(Status::Pass));
    let review = session.apply(Command::ReviewFailed, Instant::now());
    assert!(
        matches!(
            review.as_slice(),
            [Effect::Notify(Notice::Review { tests: 1 })]
        ),
        "{review:?}"
    );
    let plan = session.review().unwrap().plan.as_ref().unwrap();
    assert_eq!(plan.test_ids, Vec::from_iter(fixture.ids(&["Flaky"])));
    assert_eq!(engine.shutdown().await, Default::default());
}
