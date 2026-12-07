//! `Engine` contracts carried from the old TUI loop (ADR 0001 §3), against fake engine
//! scripts on Unix; the real-Robot smoke test needs ROBOTRUN_TEST_PYTHON.
use robotrun_core::{
    config::Config,
    discovery,
    engine::{Engine, ShutdownReport},
    execution::{
        ExecutionPlan,
        planner::{Scope, plan},
    },
    filter::CompiledFilter,
    protocol::{CoreEvent, Effect},
};
use std::{collections::HashSet, fs, path::Path, time::Duration};
use tokio::sync::mpsc::Receiver;

async fn next(events: &mut Receiver<CoreEvent>) -> CoreEvent {
    tokio::time::timeout(Duration::from_secs(30), events.recv())
        .await
        .expect("timed out waiting for an engine event")
        .expect("the engine stopped")
}

/// A one-test project in `dir`, planned for `config` with artifacts under `dir/out`.
fn one_test_plan(dir: &Path, config: Config) -> ExecutionPlan {
    let suite = dir.join("suite.robot");
    fs::write(&suite, "*** Test Cases ***\nOne\n    No Operation\n").unwrap();
    let project = discovery::discover(&suite, true).unwrap();
    let config = Config {
        working_dir: Some(dir.into()),
        output_dir: dir.join("out"),
        ..config
    };
    plan(
        &project,
        &config,
        &HashSet::new(),
        &CompiledFilter::default(),
        Scope::Project,
    )
    .unwrap()
}

#[tokio::test]
async fn a_missing_engine_fails_to_start_with_an_actionable_message() {
    let temp = tempfile::tempdir().unwrap();
    let plan = one_test_plan(
        temp.path(),
        Config {
            robot: "robotrun-nonexistent-engine-9c2a".into(),
            ..Default::default()
        },
    );
    let (engine, mut events) = Engine::spawn();
    engine.execute(Effect::Start(Box::new(plan)));
    let CoreEvent::StartFailed { error } = next(&mut events).await else {
        panic!("expected StartFailed");
    };
    assert!(error.starts_with("Cannot launch"), "{error}");
    assert!(error.contains("--robot / --python"), "{error}");
    assert_eq!(engine.shutdown().await, ShutdownReport::default());
    assert!(!temp.path().join("out").exists());
}

#[tokio::test]
async fn refresh_reports_the_rediscovered_project_or_the_failure() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(
        temp.path().join("suite.robot"),
        "*** Test Cases ***\nOne\n    No Operation\nTwo\n    No Operation\n",
    )
    .unwrap();
    let (engine, mut events) = Engine::spawn();
    engine.execute(Effect::Refresh {
        root: temp.path().into(),
        respect_gitignore: true,
    });
    let CoreEvent::Refreshed(project) = next(&mut events).await else {
        panic!("expected Refreshed");
    };
    assert_eq!(project.tests.len(), 2);
    let missing = temp.path().join("missing");
    engine.execute(Effect::Refresh {
        root: missing.clone(),
        respect_gitignore: true,
    });
    let CoreEvent::RefreshFailed { error } = next(&mut events).await else {
        panic!("expected RefreshFailed");
    };
    assert!(!error.is_empty());
    engine.shutdown().await;
}

#[tokio::test]
async fn real_robot_run_finishes_with_its_results() {
    let Ok(python) = std::env::var("ROBOTRUN_TEST_PYTHON") else {
        eprintln!("Set ROBOTRUN_TEST_PYTHON to run the real-Robot engine smoke test");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let plan = one_test_plan(
        temp.path(),
        Config {
            python: Some(python),
            ..Default::default()
        },
    );
    let (engine, mut events) = Engine::spawn();
    engine.execute(Effect::Start(Box::new(plan)));
    assert!(matches!(next(&mut events).await, CoreEvent::Launched));
    let (code, cancelled, results) = loop {
        match next(&mut events).await {
            // A line Robot has not finished yet (the test name before its
            // status) arrives as a partial first, depending on timing.
            CoreEvent::Output { .. } | CoreEvent::OutputPartial { .. } => {}
            CoreEvent::Finished {
                code,
                cancelled,
                results,
                ..
            } => break (code, cancelled, results),
            other => panic!("unexpected {other:?}"),
        }
    };
    assert_eq!((code, cancelled), (Some(0), false));
    let results = results.unwrap();
    assert_eq!(results.total(), 1);
    assert_eq!(results.passed(), 1);
    assert_eq!(results.tests[0].name, "One");
    assert_eq!(engine.shutdown().await, ShutdownReport::default());
}

#[cfg(not(unix))]
#[test]
fn fake_engine_contracts_need_unix() {
    eprintln!("Skipping fake-engine contracts: they use /bin/sh scripts and process groups");
}

#[cfg(unix)]
mod fake {
    use super::*;
    use std::{os::unix::fs::PermissionsExt, path::PathBuf};

    /// Everything delivered until the actor exits.
    async fn drain(mut events: Receiver<CoreEvent>) -> Vec<CoreEvent> {
        let mut all = Vec::new();
        while let Some(event) = events.recv().await {
            all.push(event);
        }
        all
    }

    /// A fake engine: `--version` reports Robot 7 (after recording its PID and sleeping
    /// `probe_sleep` seconds, if non-zero); a run executes `body`.
    struct FakeEngine {
        dir: tempfile::TempDir,
    }
    impl FakeEngine {
        fn new(probe_sleep: u32, body: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let probe = dir.path().join("probe.pid").display().to_string();
            let slow = if probe_sleep > 0 {
                format!("echo $$ > '{probe}.tmp'; mv '{probe}.tmp' '{probe}'; sleep {probe_sleep}")
            } else {
                ":".into()
            };
            let script = format!(
                "#!/bin/sh\n\
                 if [ \"$1\" = \"--version\" ]; then\n\
                 \x20 {slow}\n\
                 \x20 echo 'Robot Framework 7.5.1'\n\
                 \x20 exit 251\n\
                 fi\n\
                 {body}\n"
            );
            let engine = dir.path().join("fake-robot");
            fs::write(&engine, script).unwrap();
            fs::set_permissions(&engine, fs::Permissions::from_mode(0o755)).unwrap();
            Self { dir }
        }
        /// A run that records its PID (next to the script) and sleeps in place.
        fn sleeping(probe_sleep: u32) -> Self {
            Self::new(
                probe_sleep,
                "dir=$(dirname \"$0\")\n\
                 echo $$ > \"$dir/run.pid.tmp\"\n\
                 mv \"$dir/run.pid.tmp\" \"$dir/run.pid\"\n\
                 exec sleep 30",
            )
        }
        fn path(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }
        fn plan(&self) -> ExecutionPlan {
            one_test_plan(
                self.dir.path(),
                Config {
                    robot: self.path("fake-robot").display().to_string(),
                    ..Default::default()
                },
            )
        }
    }

    fn alive(pid: i32) -> bool {
        unsafe { libc::kill(pid, 0) == 0 }
    }
    fn group_alive(pid: i32) -> bool {
        unsafe { libc::kill(-pid, 0) == 0 }
    }
    /// Read a PID file written with an atomic rename; None until it exists.
    fn read_pid(path: &Path) -> Option<i32> {
        fs::read_to_string(path).ok()?.trim().parse().ok()
    }
    /// Re-check `ready` every 10 ms; panics after `timeout`.
    async fn wait_until<T>(
        timeout: Duration,
        what: &str,
        mut ready: impl FnMut() -> Option<T>,
    ) -> T {
        let start = tokio::time::Instant::now();
        loop {
            if let Some(value) = ready() {
                return value;
            }
            assert!(start.elapsed() < timeout, "Timed out waiting for {what}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn a_run_reports_launched_then_its_output_then_finished() {
        let engine = FakeEngine::new(0, "echo 'out line'\necho 'err line' >&2\nexit 3");
        let (core, mut events) = Engine::spawn();
        core.execute(Effect::Start(Box::new(engine.plan())));
        assert!(matches!(next(&mut events).await, CoreEvent::Launched));
        let mut output = HashSet::new();
        let (code, cancelled, results) = loop {
            match next(&mut events).await {
                CoreEvent::Output { stderr, line } => {
                    output.insert((stderr, line));
                }
                CoreEvent::Finished {
                    code,
                    cancelled,
                    results,
                    ..
                } => break (code, cancelled, results),
                other => panic!("unexpected {other:?}"),
            }
        };
        assert_eq!(
            output,
            HashSet::from([(false, "out line".into()), (true, "err line".into())])
        );
        assert_eq!((code, cancelled), (Some(3), false));
        assert!(results.is_err(), "the fake writes no output.xml");
        // The finished run is gone: shutdown has nothing to reap.
        assert_eq!(core.shutdown().await, ShutdownReport::default());
        assert!(drain(events).await.is_empty());
    }

    #[tokio::test]
    async fn cancelling_a_run_finishes_it_as_cancelled_and_kills_it() {
        let engine = FakeEngine::sleeping(0);
        let (core, mut events) = Engine::spawn();
        core.execute(Effect::Start(Box::new(engine.plan())));
        assert!(matches!(next(&mut events).await, CoreEvent::Launched));
        let pidfile = engine.path("run.pid");
        let pid = wait_until(Duration::from_secs(10), "the run to start", || {
            read_pid(&pidfile)
        })
        .await;
        assert!(alive(pid));
        core.execute(Effect::Cancel);
        let finished = loop {
            match next(&mut events).await {
                CoreEvent::Output { .. } | CoreEvent::OutputPartial { .. } => {}
                event => break event,
            }
        };
        assert!(
            matches!(
                finished,
                CoreEvent::Finished {
                    cancelled: true,
                    ..
                }
            ),
            "{finished:?}"
        );
        assert!(!alive(pid) && !group_alive(pid));
        assert_eq!(core.shutdown().await, ShutdownReport::default());
    }

    #[tokio::test]
    async fn cancelling_during_launch_kills_the_version_probe() {
        let engine = FakeEngine::sleeping(5);
        let (core, mut events) = Engine::spawn();
        core.execute(Effect::Start(Box::new(engine.plan())));
        let probe = engine.path("probe.pid");
        let pid = wait_until(Duration::from_secs(10), "the version probe", || {
            read_pid(&probe)
        })
        .await;
        assert!(alive(pid));
        core.execute(Effect::Cancel);
        assert!(matches!(next(&mut events).await, CoreEvent::StartCancelled));
        // Killed at once; its zombie is reaped by Tokio shortly after.
        wait_until(Duration::from_secs(3), "the probe to die", || {
            (!alive(pid)).then_some(())
        })
        .await;
        // Its process group, including the `sleep`, goes as well (SIGKILL is asynchronous).
        wait_until(Duration::from_secs(3), "the probe's group to die", || {
            (!group_alive(pid)).then_some(())
        })
        .await;
        assert!(!engine.path("run.pid").exists(), "the run never started");
        assert!(!engine.path("out").exists(), "no run directory was created");
        assert_eq!(core.shutdown().await, ShutdownReport::default());
        assert!(drain(events).await.is_empty());
    }

    #[tokio::test]
    async fn shutdown_reaps_a_running_engine() {
        let engine = FakeEngine::sleeping(0);
        let (core, mut events) = Engine::spawn();
        core.execute(Effect::Start(Box::new(engine.plan())));
        assert!(matches!(next(&mut events).await, CoreEvent::Launched));
        let pidfile = engine.path("run.pid");
        let pid = wait_until(Duration::from_secs(10), "the run to start", || {
            read_pid(&pidfile)
        })
        .await;
        assert!(alive(pid));
        let report = core.shutdown().await;
        assert_eq!(
            report,
            ShutdownReport {
                launch_resolved: false,
                run_finished: true,
                had_run: true,
            }
        );
        assert!(!alive(pid) && !group_alive(pid));
        // `Finished` was consumed by the shutdown, not delivered.
        assert!(
            drain(events)
                .await
                .iter()
                .all(|event| matches!(event, CoreEvent::Output { .. }))
        );
    }

    #[tokio::test]
    async fn shutdown_waits_for_a_pending_launch_then_reaps_its_run() {
        // Long enough that `shutdown()` surely starts while the probe still sleeps.
        let engine = FakeEngine::sleeping(3);
        let (core, events) = Engine::spawn();
        core.execute(Effect::Start(Box::new(engine.plan())));
        let probe = engine.path("probe.pid");
        let probe_pid = wait_until(Duration::from_secs(10), "the version probe", || {
            read_pid(&probe)
        })
        .await;
        let report = core.shutdown().await;
        assert_eq!(
            report,
            ShutdownReport {
                launch_resolved: true,
                run_finished: true,
                had_run: true,
            }
        );
        assert!(!group_alive(probe_pid));
        // The run may be cancelled before its shell records a PID.
        if let Some(pid) = read_pid(&engine.path("run.pid")) {
            assert!(!alive(pid) && !group_alive(pid));
        }
        assert!(engine.path("out").exists(), "the launch completed");
        assert!(drain(events).await.is_empty(), "nothing after shutdown");
    }
}
