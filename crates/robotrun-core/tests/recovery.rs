//! Runs that outlive their front-end (ADR 0003 D3–D6), against a fake engine
//! script: detach and adopt with the console replayed once, a run that
//! finished while nobody watched, stopping an adopted run, the lease, an
//! interrupted run, and the session's side of discovery and adoption.
mod common;

use robotrun_core::{
    config::Config,
    discovery,
    engine::Engine,
    execution::{
        ExecutionPlan,
        live::{self, LiveState},
        planner::{Scope, plan},
        runner,
    },
    filter::CompiledFilter,
    history::{self, RunMeta},
    protocol::{Command, CoreEvent, Effect, Notice},
    session::{Restore, Session},
};
use std::{
    collections::HashSet,
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Receiver;

async fn next(events: &mut Receiver<CoreEvent>) -> CoreEvent {
    tokio::time::timeout(Duration::from_secs(30), events.recv())
        .await
        .expect("timed out waiting for an engine event")
        .expect("the engine stopped")
}

/// A project with one test in `dir` and a fake `robot` whose run executes
/// `body`; `--version` reports Robot 7.
struct Fake {
    dir: tempfile::TempDir,
}

impl Fake {
    fn new(body: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let script = format!(
            "if [ \"$1\" = \"--version\" ]; then echo 'Robot Framework 7.5.1'; exit 251; fi\n{body}"
        );
        common::program(&dir.path().join("fake-robot"), &script);
        fs::write(
            dir.path().join("suite.robot"),
            "*** Test Cases ***\nOne\n    No Operation\n",
        )
        .unwrap();
        Self { dir }
    }
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
    fn config(&self) -> Config {
        Config {
            robot: self.path("fake-robot").display().to_string(),
            working_dir: Some(self.dir.path().into()),
            output_dir: self.path("out"),
            ..Config::default()
        }
    }
    fn plan(&self) -> ExecutionPlan {
        let project = discovery::discover(&self.path("suite.robot"), true).unwrap();
        plan(
            &project,
            &self.config(),
            &HashSet::new(),
            &CompiledFilter::default(),
            Scope::Project,
        )
        .unwrap()
    }
    /// Wait for a file the fake writes (with an atomic rename).
    async fn wait_for(&self, name: &str) {
        let path = self.path(name);
        let start = Instant::now();
        while !path.exists() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "waiting for {name}"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

/// A fake run that prints `one` at once, waits for `go` next to the script,
/// prints `two` and exits with 4.
const GATED: &str = "dir=$(dirname \"$0\")\necho one\necho \"$$\" > \"$dir/started.tmp\"; mv \"$dir/started.tmp\" \"$dir/started\"\nwhile [ ! -e \"$dir/go\" ]; do sleep 0.02; done\necho two\necho oops >&2\nexit 4";

/// Console lines until `Finished`: `(stderr, line)` and the event itself.
async fn until_finished(events: &mut Receiver<CoreEvent>) -> (Vec<(bool, String)>, CoreEvent) {
    let mut lines = vec![];
    loop {
        match next(events).await {
            CoreEvent::Output { stderr, line } => lines.push((stderr, line)),
            CoreEvent::OutputPartial { .. } | CoreEvent::RunOwnership { .. } => {}
            event @ CoreEvent::Finished { .. } => return (lines, event),
            other => panic!("unexpected {other:?}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_detached_run_goes_on_and_is_adopted_with_its_console_once() {
    let fake = Fake::new(GATED);
    let plan = fake.plan();
    let dir = plan.output_dir.clone();
    let project = plan.root.clone();
    let (engine, mut events) = Engine::spawn();
    engine.execute(Effect::Start(Box::new(plan)));
    assert!(matches!(next(&mut events).await, CoreEvent::Launched));
    fake.wait_for("started").await;
    let report = engine.detach().await;
    assert!(report.had_run);
    // The run goes on without anybody watching.
    let runs = live::scan(dir.parent().unwrap(), &project).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].state, LiveState::Running);
    let leader = runs[0].manifest.as_ref().unwrap().leader.clone().unwrap();
    assert!(leader.alive());

    // A new engine adopts it: the console from the start, then what follows.
    let (engine, mut events) = Engine::spawn();
    engine.execute(Effect::AdoptRun { dir: dir.clone() });
    let CoreEvent::RunAdopted(adopted) = next(&mut events).await else {
        panic!("not adopted")
    };
    assert!(adopted.owner && !adopted.ended);
    assert!(adopted.plan.info.restored);
    assert_eq!(adopted.plan.test_ids.len(), 1);
    assert!(matches!(next(&mut events).await, CoreEvent::Launched));
    fs::write(fake.path("go"), "").unwrap();
    let (lines, finished) = until_finished(&mut events).await;
    let stdout: Vec<_> = lines
        .iter()
        .filter(|(e, _)| !e)
        .map(|(_, l)| l.as_str())
        .collect();
    assert_eq!(stdout, ["one", "two"], "replayed once, in order");
    assert!(lines.contains(&(true, "oops".into())));
    let CoreEvent::Finished {
        code, cancelled, ..
    } = finished
    else {
        unreachable!()
    };
    assert_eq!((code, cancelled), (Some(4), false));
    assert!(!leader.alive() && !common::group_alive(leader.pid));
    assert!(
        dir.join(live::STDOUT).exists(),
        "the console is an artifact"
    );
    engine.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_finished_while_detached_is_adopted_as_ended() {
    let fake = Fake::new(GATED);
    let plan = fake.plan();
    let dir = plan.output_dir.clone();
    let (engine, mut events) = Engine::spawn();
    engine.execute(Effect::Start(Box::new(plan)));
    assert!(matches!(next(&mut events).await, CoreEvent::Launched));
    fake.wait_for("started").await;
    drop(engine); // as a crash would: the run is left
    fs::write(fake.path("go"), "").unwrap();
    let start = Instant::now();
    while live::ExitRecord::read(&dir).is_none() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the run never ended"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let (record, _) = live::ExitRecord::read(&dir).unwrap();
    assert_eq!(record.code, Some(4));
    assert!(!record.cancelled);
    let (_handle, adopted) = runner::adopt(&dir).unwrap();
    assert!(adopted.ended && adopted.owner);
    let mut handle = _handle;
    let mut lines = vec![];
    let finished = loop {
        match handle.events.recv().await.expect("an event") {
            runner::RunEvent::Output { line, .. } => lines.push(line),
            runner::RunEvent::Partial { .. } | runner::RunEvent::Ownership { .. } => {}
            finished @ runner::RunEvent::Finished { .. } => break finished,
        }
    };
    assert_eq!(lines, ["one", "two", "oops"]);
    let runner::RunEvent::Finished {
        code, cancelled, ..
    } = finished
    else {
        unreachable!()
    };
    assert_eq!((code, cancelled), (Some(4), false));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_adopted_run_can_be_stopped() {
    let fake = Fake::new(
        "dir=$(dirname \"$0\")\necho \"$$\" > \"$dir/started.tmp\"; mv \"$dir/started.tmp\" \"$dir/started\"\nexec sleep 30",
    );
    let plan = fake.plan();
    let dir = plan.output_dir.clone();
    let (engine, mut events) = Engine::spawn();
    engine.execute(Effect::Start(Box::new(plan)));
    assert!(matches!(next(&mut events).await, CoreEvent::Launched));
    fake.wait_for("started").await;
    engine.detach().await;
    let (engine, mut events) = Engine::spawn();
    engine.execute(Effect::AdoptRun { dir: dir.clone() });
    assert!(matches!(next(&mut events).await, CoreEvent::RunAdopted(_)));
    assert!(matches!(next(&mut events).await, CoreEvent::Launched));
    engine.execute(Effect::Cancel);
    let (_, finished) = until_finished(&mut events).await;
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
    let manifest = live::Manifest::read(&dir).unwrap();
    let leader = manifest.leader.unwrap();
    assert!(!leader.alive() && !common::group_alive(leader.pid));
    let (record, _) = live::ExitRecord::read(&dir).unwrap();
    assert!(record.cancelled);
    engine.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_one_watcher_owns_a_run() {
    let fake = Fake::new(GATED);
    let plan = fake.plan();
    let dir = plan.output_dir.clone();
    let (engine, mut events) = Engine::spawn();
    engine.execute(Effect::Start(Box::new(plan)));
    assert!(matches!(next(&mut events).await, CoreEvent::Launched));
    fake.wait_for("started").await;
    // The starting engine still owns it: another watcher is a viewer.
    let (viewer, adopted) = runner::adopt(&dir).unwrap();
    assert!(!adopted.owner);
    drop(viewer);
    // Repeated detach and adopt: the run is there each time.
    engine.detach().await;
    for _ in 0..3 {
        let (handle, adopted) = runner::adopt(&dir).unwrap();
        assert!(adopted.owner && !adopted.ended);
        drop(handle);
        // The watcher lets go of the lease when it notices the handle is gone.
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    fs::write(fake.path("go"), "").unwrap();
    let (mut handle, adopted) = runner::adopt(&dir).unwrap();
    assert!(adopted.owner);
    while let Some(event) = handle.events.recv().await {
        if matches!(event, runner::RunEvent::Finished { .. }) {
            break;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_interrupted_run_is_classified_and_ends_at_once_when_adopted() {
    let history = tempfile::tempdir().unwrap();
    let dir = history.path().join("run-20260101-000000-0001");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join(live::STDOUT), "before the crash\n").unwrap();
    let manifest = live::Manifest {
        format: live::MANIFEST_FORMAT,
        id: "run-20260101-000000-0001".into(),
        project: "/p".into(),
        started_unix_ms: 1_000,
        // A leader that is not running (this process, another start).
        leader: Some(live::ProcessIdentity {
            pid: std::process::id(),
            start: "another-start".into(),
        }),
        ..live::Manifest::default()
    };
    manifest.write(&dir).unwrap();
    assert_eq!(live::classify(&dir, &manifest), LiveState::Interrupted);
    let (mut handle, adopted) = runner::adopt(&dir).unwrap();
    assert!(adopted.ended);
    let mut lines = vec![];
    let finished = loop {
        match handle.events.recv().await.expect("an event") {
            runner::RunEvent::Output { line, .. } => lines.push(line),
            runner::RunEvent::Finished { code, results, .. } => break (code, results.is_err()),
            _ => {}
        }
    };
    assert_eq!(lines, ["before the crash"]);
    assert_eq!(finished, (None, true), "no exit code, no output.xml");
    assert!(live::ExitRecord::read(&dir).is_some(), "recorded as ended");
}

// ---- the session ----

fn session_for(fake: &Fake) -> Session {
    let project = discovery::discover(&fake.path("suite.robot"), true).unwrap();
    Session::new(project, fake.config(), true)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restored_session_adopts_the_newest_run_and_finalizes_the_rest() {
    let fake = Fake::new(GATED);
    // An old run that ended unwatched, and a newer one still running.
    let old = fake.plan();
    let old_dir = old.output_dir.clone();
    fs::create_dir_all(&old_dir).unwrap();
    let mut manifest = live::Manifest::new(
        &old,
        &old.root,
        std::time::UNIX_EPOCH + Duration::from_secs(1),
    );
    manifest.label = "old run".into();
    manifest.write(&old_dir).unwrap();
    live::ExitRecord {
        code: Some(0),
        cancelled: false,
    }
    .write_if_missing(&old_dir)
    .unwrap();
    let (engine, mut events) = Engine::spawn();
    let mut plan = fake.plan();
    plan.info.label = "Whole project".into();
    let dir = plan.output_dir.clone();
    engine.execute(Effect::Start(Box::new(plan)));
    assert!(matches!(next(&mut events).await, CoreEvent::Launched));
    fake.wait_for("started").await;
    engine.detach().await;

    let mut s = session_for(&fake);
    let effects = s.restore(
        Restore {
            live_runs: true,
            ..Restore::default()
        },
        Instant::now(),
    );
    let discover = effects
        .into_iter()
        .find(|effect| matches!(effect, Effect::DiscoverLiveRuns { .. }))
        .expect("discovery");
    let (engine, mut events) = Engine::spawn();
    engine.execute(discover);
    let CoreEvent::LiveRuns(Ok(runs)) = next(&mut events).await else {
        panic!("no live runs")
    };
    assert_eq!(runs.len(), 2);
    let effects = s.handle(CoreEvent::LiveRuns(Ok(runs)), Instant::now());
    assert!(
        matches!(&effects[0], Effect::AdoptRun { dir: adopt } if *adopt == dir),
        "{effects:?}"
    );
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::FinalizeRun { dir } if *dir == old_dir))
    );
    assert!(s.adopting());
    // While adopting, no run is reviewed.
    assert!(
        s.apply(Command::ReviewProject, Instant::now())
            .iter()
            .any(|effect| matches!(effect, Effect::Notify(Notice::RunAlreadyActive)))
    );
    for effect in effects {
        engine.execute(effect);
    }
    let mut adopted = false;
    let mut finalized = false;
    while !(adopted && finalized) {
        let event = next(&mut events).await;
        match &event {
            CoreEvent::RunAdopted(_) => adopted = true,
            CoreEvent::RunFinalized { result, .. } => {
                assert!(result.is_ok(), "{result:?}");
                finalized = true;
            }
            _ => {}
        }
        let effects = s.handle(event, Instant::now());
        if adopted && s.run().active() {
            assert!(
                s.run()
                    .adoption
                    .as_ref()
                    .is_some_and(|adoption| adoption.owner)
            );
        }
        for effect in effects {
            if effect.is_engine() {
                engine.execute(effect);
            }
        }
    }
    assert_eq!(s.run_label(), "Whole project");
    assert!(s.run().active());
    assert!(
        old_dir.join(robotrun_core::history::SIDECAR).exists(),
        "the old run is in History"
    );
    assert!(!old_dir.join(live::MANIFEST).exists());
    // The run ends; the session records it, which removes its live files.
    fs::write(fake.path("go"), "").unwrap();
    loop {
        let event = next(&mut events).await;
        let finished = matches!(event, CoreEvent::Finished { .. });
        let effects = s.handle(event, Instant::now());
        if finished {
            assert!(
                effects
                    .iter()
                    .any(|effect| matches!(effect, Effect::RecordRun { .. })),
                "the owner records the run"
            );
            assert!(
                !effects
                    .iter()
                    .any(|effect| matches!(effect, Effect::Start(_))),
                "an adopted run never starts reruns"
            );
            for effect in effects {
                engine.execute(effect);
            }
            break;
        }
    }
    let CoreEvent::RunRecorded { result, .. } = next(&mut events).await else {
        panic!("not recorded")
    };
    let entry = result.unwrap();
    assert_eq!(entry.meta.unwrap().scope, "Whole project");
    assert!(!dir.join(live::MANIFEST).exists() && !dir.join(live::EXIT).exists());
    engine.shutdown().await;
}

/// A run of `fake` that goes on with nobody watching; its directory.
async fn left_running(fake: &Fake) -> PathBuf {
    let plan = fake.plan();
    let dir = plan.output_dir.clone();
    let (engine, mut events) = Engine::spawn();
    engine.execute(Effect::Start(Box::new(plan)));
    assert!(matches!(next(&mut events).await, CoreEvent::Launched));
    fake.wait_for("started").await;
    engine.detach().await;
    dir
}

/// Give `s` the engine's events, and the engine its answers, up to and with
/// the first event that `last` accepts.
async fn drive(
    s: &mut Session,
    engine: &Engine,
    events: &mut Receiver<CoreEvent>,
    last: impl Fn(&CoreEvent) -> bool,
) {
    loop {
        let event = next(events).await;
        let done = last(&event);
        for effect in s.handle(event, Instant::now()) {
            if effect.is_engine() {
                engine.execute(effect);
            }
        }
        if done {
            return;
        }
    }
}

/// `RefreshHistory`, up to the answers to both of its scans.
async fn refresh(s: &mut Session, engine: &Engine, events: &mut Receiver<CoreEvent>) {
    let effects = s.apply(Command::RefreshHistory, Instant::now());
    scanned(s, engine, events, effects).await;
}

/// Runs `effects`, up to the answers to a history scan and a live run scan.
async fn scanned(
    s: &mut Session,
    engine: &Engine,
    events: &mut Receiver<CoreEvent>,
    effects: Vec<Effect>,
) {
    for effect in effects.into_iter().filter(Effect::is_engine) {
        engine.execute(effect);
    }
    let left = std::cell::Cell::new(2);
    drive(s, engine, events, |event| {
        if matches!(event, CoreEvent::HistoryScanned(_) | CoreEvent::LiveRuns(_)) {
            left.set(left.get() - 1);
        }
        left.get() == 0
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pin_set_on_an_adopted_run_is_recorded() {
    let fake = Fake::new(GATED);
    let dir = left_running(&fake).await;
    let id = dir.file_name().unwrap().to_string_lossy().into_owned();
    // History lists the run once Robot has begun its output.
    fs::write(dir.join("output.xml"), "<robot>").unwrap();
    let mut s = session_for(&fake);
    let (engine, mut events) = Engine::spawn();
    for effect in s.restore(Restore::default(), Instant::now()) {
        if effect.is_engine() {
            engine.execute(effect);
        }
    }
    drive(&mut s, &engine, &mut events, |event| {
        matches!(event, CoreEvent::HistoryScanned(_))
    })
    .await;
    engine.execute(Effect::AdoptRun { dir: dir.clone() });
    drive(&mut s, &engine, &mut events, |event| {
        matches!(event, CoreEvent::Launched)
    })
    .await;
    for effect in s.apply(Command::TogglePin { id: id.clone() }, Instant::now()) {
        if effect.is_engine() {
            engine.execute(effect);
        }
    }
    assert!(s.history_entry(&id).unwrap().pinned());
    fs::write(fake.path("go"), "").unwrap();
    drive(&mut s, &engine, &mut events, |event| {
        matches!(event, CoreEvent::RunRecorded { .. })
    })
    .await;
    assert!(s.history_entry(&id).unwrap().pinned());
    engine.shutdown().await;
    let meta = history::read_meta(&dir).unwrap().unwrap();
    assert!(meta.pinned, "{meta:?}");
    assert_eq!(meta.exit_code, Some(4), "and the run is recorded");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pin_the_session_has_not_seen_survives_recording() {
    // Pinned from another window, or before this RobotRun scanned History.
    let fake = Fake::new(GATED);
    let dir = left_running(&fake).await;
    let id = dir.file_name().unwrap().to_string_lossy().into_owned();
    let mut s = session_for(&fake);
    s.restore(Restore::default(), Instant::now());
    let (engine, mut events) = Engine::spawn();
    engine.execute(Effect::AdoptRun { dir: dir.clone() });
    drive(&mut s, &engine, &mut events, |event| {
        matches!(event, CoreEvent::Launched)
    })
    .await;
    let pin = RunMeta {
        pinned: true,
        ..RunMeta::default()
    };
    history::write_meta(&dir, &pin).unwrap();
    fs::write(fake.path("go"), "").unwrap();
    drive(&mut s, &engine, &mut events, |event| {
        matches!(event, CoreEvent::RunRecorded { .. })
    })
    .await;
    assert!(s.history_entry(&id).unwrap().pinned());
    engine.shutdown().await;
    let meta = history::read_meta(&dir).unwrap().unwrap();
    assert!(meta.pinned, "{meta:?}");
    assert_eq!(meta.exit_code, Some(4), "and the run is recorded");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refresh_shows_a_run_of_another_robotrun_as_in_progress() {
    let fake = Fake::new(GATED);
    let mut s = session_for(&fake);
    let (engine, mut events) = Engine::spawn();
    let restore = Restore {
        live_runs: true,
        ..Restore::default()
    };
    let effects = s.restore(restore, Instant::now());
    scanned(&mut s, &engine, &mut events, effects).await;

    // Another window starts a run; Robot has begun its output.
    let dir = left_running(&fake).await;
    let id = dir.file_name().unwrap().to_string_lossy().into_owned();
    fs::write(dir.join("output.xml"), "<robot>").unwrap();
    refresh(&mut s, &engine, &mut events).await;
    let entry = s.history_entry(&id).unwrap();
    assert!(entry.live);
    assert!(matches!(entry.results, history::Loaded::NotLoaded));
    let meta = entry.meta.as_ref().unwrap();
    assert_eq!(meta.scope, live::Manifest::read(&dir).unwrap().label);
    let listed: Vec<_> = s.live_runs().iter().map(|run| run.id.as_str()).collect();
    assert_eq!(listed, [id.as_str()], "it can be attached to");
    assert!(!s.adopting() && !s.run().active(), "only when asked to");
    assert!(s.viewed().is_none());

    // It has no results to show yet, and deleting it would break it.
    let effects = s.apply(Command::ViewRun { id: id.clone() }, Instant::now());
    assert!(
        matches!(
            &effects[..],
            [Effect::Notify(Notice::RunUnavailable { .. })]
        ),
        "{effects:?}"
    );
    let ids = vec![id.clone()];
    s.apply(Command::DeleteRuns { ids }, Instant::now());
    assert_eq!(s.pending_delete(), None);
    engine.execute(Effect::DeleteRuns {
        runs: vec![(id.clone(), dir.clone())],
        prune: true,
    });
    let CoreEvent::RunsDeleted { ids, errors, .. } = next(&mut events).await else {
        panic!("no answer")
    };
    assert!(ids.is_empty() && errors.len() == 1, "{ids:?} {errors:?}");
    assert!(dir.join("output.xml").exists());

    fs::write(fake.path("go"), "").unwrap();
    while !dir.join(live::EXIT).exists() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    refresh(&mut s, &engine, &mut events).await;
    assert!(!s.history_entry(&id).unwrap().live);
    assert!(s.live_runs().is_empty());
    assert_eq!(s.viewed().unwrap().id, id);
    engine.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refresh_does_not_offer_to_attach_to_the_run_shown_here() {
    let fake = Fake::new(GATED);
    let dir = left_running(&fake).await;
    let mut s = session_for(&fake);
    let (engine, mut events) = Engine::spawn();
    let restore = Restore {
        live_runs: true,
        ..Restore::default()
    };
    for effect in s.restore(restore, Instant::now()) {
        if effect.is_engine() {
            engine.execute(effect);
        }
    }
    // Attached, and the history scan answered: `refresh` waits for new answers.
    let left = std::cell::Cell::new(2);
    drive(&mut s, &engine, &mut events, |event| {
        if matches!(event, CoreEvent::Launched | CoreEvent::HistoryScanned(_)) {
            left.set(left.get() - 1);
        }
        left.get() == 0
    })
    .await;
    assert!(s.run().active());
    refresh(&mut s, &engine, &mut events).await;
    assert!(s.live_runs().is_empty(), "{:?}", s.live_runs());
    assert!(dir.exists());
    fs::write(fake.path("go"), "").unwrap();
    engine.shutdown().await;
}

#[test]
fn quitting_leaving_the_run_detaches_instead_of_stopping() {
    let fake = Fake::new(GATED);
    let mut s = session_for(&fake);
    s.apply(Command::ReviewProject, Instant::now());
    let started = s.apply(Command::ConfirmRun, Instant::now());
    assert!(
        started
            .iter()
            .any(|effect| matches!(effect, Effect::Start(_)))
    );
    let effects = s.apply(Command::QuitLeavingRun, Instant::now());
    let kinds: Vec<String> = effects.iter().map(|effect| format!("{effect:?}")).collect();
    assert!(kinds.iter().any(|k| k.contains("LeavingRun")), "{kinds:?}");
    assert!(
        matches!(effects[effects.len() - 2], Effect::Detach),
        "{kinds:?}"
    );
    assert!(matches!(effects.last(), Some(Effect::Exit)));
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Cancel))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn overrides_reach_the_run_and_secrets_stay_out_of_its_manifest() {
    use robotrun_core::overrides::{OverrideScope, Overrides};
    // A variable every process has. Git's `bash` on Windows sets a `HOME`.
    let home = if cfg!(windows) { "APPDATA" } else { "HOME" };
    let fake = Fake::new(&format!(
        "echo \"greeting=$GREETING token=$API_TOKEN home=${{{home}:-unset}}\"\nfor arg in \"$@\"; do echo \"arg=$arg\"; done",
    ));
    let mut s = session_for(&fake);
    let mut run = Overrides::default();
    run.env.insert("GREETING".into(), "hello world".into());
    run.env.insert("API_TOKEN".into(), "s3cr3t-value".into());
    run.unset_env.insert(home.into());
    run.variables.insert("PASSWORD".into(), "hunter2".into());
    s.apply(
        Command::SetOverrides {
            scope: OverrideScope::Run,
            overrides: Box::new(run),
        },
        Instant::now(),
    );
    s.apply(Command::ReviewProject, Instant::now());
    let effects = s.apply(Command::ConfirmRun, Instant::now());
    let plan = effects
        .into_iter()
        .find_map(|effect| match effect {
            Effect::Start(plan) => Some(plan),
            _ => None,
        })
        .expect("a start");
    let dir = plan.output_dir.clone();
    let (engine, mut events) = Engine::spawn();
    engine.execute(Effect::Start(plan));
    assert!(matches!(next(&mut events).await, CoreEvent::Launched));
    let (lines, _) = until_finished(&mut events).await;
    let stdout: Vec<_> = lines.iter().map(|(_, line)| line.as_str()).collect();
    assert!(
        stdout.contains(&"greeting=hello world token=s3cr3t-value home=unset"),
        "{stdout:?}"
    );
    assert!(stdout.contains(&"arg=PASSWORD:hunter2"), "{stdout:?}");
    // The manifest (and anything else RobotRun wrote) never holds a secret.
    let manifest = fs::read_to_string(dir.join(live::MANIFEST)).unwrap();
    assert!(!manifest.contains("s3cr3t-value") && !manifest.contains("hunter2"));
    assert!(
        manifest.contains("hello world"),
        "non-secret values are kept"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(dir.join(live::MANIFEST))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    engine.shutdown().await;
}
