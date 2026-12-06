//! The runtime bridge without gpui: the test thread plays the GPUI foreground
//! (no Tokio context), the engine runs on the bridge's runtime thread.
use robotrun_core::{
    discovery,
    engine::ShutdownReport,
    protocol::{CoreEvent, Effect},
};
use robotrun_gui::bridge::{Bridge, EngineLink};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::{
    runtime::Handle,
    sync::mpsc::{Receiver, error::TryRecvError},
};

fn demo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo")
}

/// The next event, polled from a non-runtime thread like the GUI does.
fn next(events: &mut Receiver<CoreEvent>) -> CoreEvent {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match events.try_recv() {
            Ok(event) => return event,
            Err(TryRecvError::Empty) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("no engine event: {error:?}"),
        }
    }
}

/// The runtime is gone: a task spawned on its handle is cancelled at once.
fn assert_runtime_stopped(handle: Handle) {
    let probe = handle.spawn(async {});
    let local = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let joined = local.block_on(probe);
    assert!(joined.unwrap_err().is_cancelled(), "the runtime still runs");
}

#[test]
fn refresh_round_trips_through_the_runtime_thread() {
    let mut bridge = Bridge::start().unwrap();
    let mut events = bridge.take_events().unwrap();
    assert!(bridge.take_events().is_none());
    bridge.execute(Effect::Refresh {
        root: demo(),
        respect_gitignore: true,
    });
    let CoreEvent::Refreshed(project) = next(&mut events) else {
        panic!("expected Refreshed");
    };
    let expected = discovery::discover(&demo(), true).unwrap();
    assert_eq!(project.tests.len(), expected.tests.len());
    // Front-end effects are not engine work.
    bridge.execute(Effect::RunStarted);
    let handle = bridge.handle().clone();
    assert_eq!(EngineLink::shutdown(&mut bridge), ShutdownReport::default());
    assert_runtime_stopped(handle);
    // Idempotent: later calls (and the drop) have nothing left to do.
    assert_eq!(bridge.shutdown(), ShutdownReport::default());
    assert!(matches!(events.try_recv(), Err(TryRecvError::Disconnected)));
}

#[cfg(unix)]
mod fake {
    use super::*;
    use robotrun_core::{
        config::Config,
        engine::Engine,
        execution::{
            ExecutionPlan,
            planner::{Scope, plan},
        },
        filter::CompiledFilter,
    };
    use std::{collections::HashSet, fs, os::unix::fs::PermissionsExt};

    /// A fake Robot that reports version 7 and, when run, records its PID and sleeps.
    struct FakeEngine {
        dir: tempfile::TempDir,
    }
    impl FakeEngine {
        fn sleeping() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let script = "#!/bin/sh\n\
                 if [ \"$1\" = \"--version\" ]; then\n\
                 \x20 echo 'Robot Framework 7.5.1'\n\
                 \x20 exit 251\n\
                 fi\n\
                 dir=$(dirname \"$0\")\n\
                 echo $$ > \"$dir/run.pid.tmp\"\n\
                 mv \"$dir/run.pid.tmp\" \"$dir/run.pid\"\n\
                 exec sleep 30\n";
            let engine = dir.path().join("fake-robot");
            fs::write(&engine, script).unwrap();
            fs::set_permissions(&engine, fs::Permissions::from_mode(0o755)).unwrap();
            Self { dir }
        }
        fn plan(&self) -> ExecutionPlan {
            let dir = self.dir.path();
            let suite = dir.join("suite.robot");
            fs::write(&suite, "*** Test Cases ***\nOne\n    No Operation\n").unwrap();
            let project = discovery::discover(&suite, true).unwrap();
            let config = Config {
                robot: dir.join("fake-robot").display().to_string(),
                working_dir: Some(dir.into()),
                output_dir: dir.join("out"),
                ..Config::default()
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
        fn run_pid(&self) -> i32 {
            let path = self.dir.path().join("run.pid");
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Some(pid) = fs::read_to_string(&path)
                    .ok()
                    .and_then(|pid| pid.trim().parse().ok())
                {
                    return pid;
                }
                assert!(Instant::now() < deadline, "the fake run never started");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    fn alive(pid: i32) -> bool {
        unsafe { libc::kill(pid, 0) == 0 }
    }
    fn group_alive(pid: i32) -> bool {
        unsafe { libc::kill(-pid, 0) == 0 }
    }

    /// Start a run, wait until its process exists; returns its PID.
    fn running(bridge: &mut Bridge, fake: &FakeEngine) -> i32 {
        let mut events = bridge.take_events().unwrap();
        bridge.execute(Effect::Start(Box::new(fake.plan())));
        assert!(matches!(next(&mut events), CoreEvent::Launched));
        let pid = fake.run_pid();
        assert!(alive(pid));
        pid
    }

    #[test]
    fn shutdown_reaps_the_run_and_joins_the_runtime_thread() {
        let fake = FakeEngine::sleeping();
        let mut bridge = Bridge::start().unwrap();
        let pid = running(&mut bridge, &fake);
        let handle = bridge.handle().clone();
        let started = Instant::now();
        let report = bridge.shutdown();
        assert!(
            started.elapsed() < Engine::LAUNCH_GRACE + Engine::FINISH_GRACE,
            "shutdown took {:?}",
            started.elapsed()
        );
        assert_eq!(
            report,
            ShutdownReport {
                launch_resolved: false,
                run_finished: true,
                had_run: true,
            }
        );
        assert!(!alive(pid) && !group_alive(pid), "the run survived");
        assert_runtime_stopped(handle);
    }

    #[test]
    fn dropping_the_bridge_also_reaps_the_run() {
        let fake = FakeEngine::sleeping();
        let mut bridge = Bridge::start().unwrap();
        let pid = running(&mut bridge, &fake);
        let handle = bridge.handle().clone();
        drop(bridge);
        assert!(!alive(pid) && !group_alive(pid), "the run survived");
        assert_runtime_stopped(handle);
    }
}
