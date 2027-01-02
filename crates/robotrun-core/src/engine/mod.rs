//! Carries out engine effects on Tokio and reports `CoreEvent`s (ADR 0001 D3).
//! One actor task owns the launch, the run and the discovery cache. Requests are
//! unbounded so `execute` never blocks; events are bounded like the runner's.
//!
//! ADR 0002 work (history, state, environments) runs as background jobs: each
//! feature's submodule turns its effects into `Job`s, and the actor emits each
//! job's events, in order, when it completes.
use crate::{
    discovery::DiscoveryCache,
    execution::{
        ExecutionPlan,
        runner::{self, RunEvent, RunHandle},
    },
    model::Project,
    protocol::{CoreEvent, Effect},
};
use anyhow::{Result, anyhow};
use std::{
    collections::VecDeque,
    future::{Future, pending},
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    runtime::Handle,
    sync::mpsc,
    task::{JoinError, JoinHandle, JoinSet},
};

mod environments;
mod history;
mod state;

/// Background work for one effect: its events, emitted in order once it completes.
/// Blocking work belongs in `tokio::task::spawn_blocking` inside the job.
pub(crate) type Job = Pin<Box<dyn Future<Output = Vec<CoreEvent>> + Send + 'static>>;

/// How long shutdown waits for pending jobs (a `SaveState` sent before `Quit`).
const JOB_GRACE: Duration = Duration::from_secs(2);

/// The front-end's handle on the engine actor. Dropping it (a panic
/// unwinding, a front-end that just exits) leaves the active run running, as
/// `detach` does; `shutdown` stops it (ADR 0003 D6).
pub struct Engine {
    requests: Option<mpsc::UnboundedSender<Effect>>,
    actor: Option<JoinHandle<ShutdownReport>>,
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Some(requests) = self.requests.take() {
            let _ = requests.send(Effect::Detach);
        }
    }
}

/// What `Engine::shutdown` found and did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShutdownReport {
    /// A pending launch ended (in any way) within `LAUNCH_GRACE`.
    pub launch_resolved: bool,
    /// The cancelled run reported `Finished` within `FINISH_GRACE`.
    pub run_finished: bool,
    /// A run was active, or the pending launch produced one, and was cancelled.
    pub had_run: bool,
}

impl Engine {
    pub const EVENT_CAPACITY: usize = 256;
    pub const LAUNCH_GRACE: Duration = Duration::from_secs(10);
    pub const FINISH_GRACE: Duration = Duration::from_secs(6);

    /// Spawn the actor on the current Tokio runtime. Panics outside one.
    pub fn spawn() -> (Engine, mpsc::Receiver<CoreEvent>) {
        Self::spawn_on(&Handle::current())
    }

    /// Spawn on an explicit runtime handle (GUI: background runtime thread).
    pub fn spawn_on(runtime: &Handle) -> (Engine, mpsc::Receiver<CoreEvent>) {
        Self::spawn_with(runtime, runner::start)
    }

    pub(crate) fn spawn_with(
        runtime: &Handle,
        launcher: impl Launch,
    ) -> (Engine, mpsc::Receiver<CoreEvent>) {
        let (requests, inbox) = mpsc::unbounded_channel();
        let (events, receiver) = mpsc::channel(Self::EVENT_CAPACITY);
        let actor = runtime.spawn(Actor::new(launcher, events).run(inbox));
        let engine = Engine {
            requests: Some(requests),
            actor: Some(actor),
        };
        (engine, receiver)
    }

    /// Non-blocking, callable from any thread. Front-end effects are ignored.
    pub fn execute(&self, effect: Effect) {
        if effect.is_engine()
            && let Some(requests) = &self.requests
        {
            let _ = requests.send(effect);
        }
    }

    /// Like `shutdown`, but the active run goes on: it is left to run (its
    /// console and exit go to its run directory) and a later RobotRun adopts it.
    pub async fn detach(mut self) -> ShutdownReport {
        if let Some(requests) = &self.requests {
            let _ = requests.send(Effect::Detach);
        }
        self.finish().await
    }

    /// Reap exactly like the old TUI loop: wait ≤10 s for a pending launch, cancel the
    /// run, wait ≤6 s for `Finished`; then wait ≤2 s for background jobs (so a
    /// `SaveState` sent before it lands) and abort the rest. Requests sent before
    /// it are carried out first; events from here on are not delivered. With no
    /// run and no jobs it returns at once.
    pub async fn shutdown(mut self) -> ShutdownReport {
        self.finish().await
    }

    async fn finish(&mut self) -> ShutdownReport {
        drop(self.requests.take());
        let Some(actor) = self.actor.take() else {
            return ShutdownReport::default();
        };
        match actor.await {
            Ok(report) => report,
            Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
            Err(_) => ShutdownReport::default(),
        }
    }
}

/// Starts a run from a plan: `runner::start` outside unit tests.
pub(crate) trait Launch: Send + 'static {
    fn launch(
        &self,
        plan: ExecutionPlan,
    ) -> impl Future<Output = Result<RunHandle>> + Send + 'static;
}
impl<F, Fut> Launch for F
where
    F: Fn(ExecutionPlan) -> Fut + Send + 'static,
    Fut: Future<Output = Result<RunHandle>> + Send + 'static,
{
    fn launch(
        &self,
        plan: ExecutionPlan,
    ) -> impl Future<Output = Result<RunHandle>> + Send + 'static {
        self(plan)
    }
}

/// What woke the actor.
enum Step {
    Request(Option<Effect>),
    Delivered,
    Launched(Result<Result<RunHandle>, JoinError>),
    Run(Option<RunEvent>),
    Refreshed(Result<Result<Project>, JoinError>),
    Job(Result<Vec<CoreEvent>, JoinError>),
}

struct Actor<L> {
    launcher: L,
    events: mpsc::Sender<CoreEvent>,
    /// Events the front-end has not taken yet, oldest first.
    outbox: VecDeque<CoreEvent>,
    launch: Option<JoinHandle<Result<RunHandle>>>,
    run: Option<RunHandle>,
    cache: Arc<Mutex<DiscoveryCache>>,
    refreshes: JoinSet<Result<Project>>,
    /// Background jobs of ADR 0002 effects.
    jobs: JoinSet<Vec<CoreEvent>>,
    history: history::History,
    state: state::State,
    environments: environments::Environments,
    /// `Detach` was requested: reaping leaves the run running.
    detached: bool,
}

impl<L: Launch> Actor<L> {
    fn new(launcher: L, events: mpsc::Sender<CoreEvent>) -> Self {
        Self {
            launcher,
            events,
            outbox: VecDeque::new(),
            launch: None,
            run: None,
            cache: Arc::default(),
            refreshes: JoinSet::new(),
            jobs: JoinSet::new(),
            history: Default::default(),
            state: Default::default(),
            environments: Default::default(),
            detached: false,
        }
    }

    /// Serve requests until the `Engine` is shut down or dropped, then reap.
    async fn run(mut self, mut requests: mpsc::UnboundedReceiver<Effect>) -> ShutdownReport {
        loop {
            // Sources wait while an event is undelivered, so backpressure reaches the
            // runner; requests, and with them shutdown, are always served.
            let idle = self.outbox.is_empty();
            let step = tokio::select! {
                request = requests.recv() => Step::Request(request),
                permit = self.events.reserve(), if !idle => {
                    match permit {
                        Ok(permit) => permit.send(self.outbox.pop_front().expect("outbox is not empty")),
                        Err(_) => self.outbox.clear(),
                    }
                    Step::Delivered
                }
                result = launched(&mut self.launch), if idle && self.launch.is_some() => Step::Launched(result),
                event = run_event(&mut self.run), if idle && self.run.is_some() => Step::Run(event),
                Some(result) = self.refreshes.join_next(), if idle && !self.refreshes.is_empty() => {
                    Step::Refreshed(result)
                }
                Some(result) = self.jobs.join_next(), if idle && !self.jobs.is_empty() => {
                    Step::Job(result)
                }
            };
            match step {
                Step::Request(Some(effect)) => self.handle(effect).await,
                Step::Request(None) => return self.reap().await,
                Step::Delivered => {}
                Step::Launched(result) => {
                    self.launch = None;
                    self.launched(result);
                }
                Step::Run(event) => self.run_event(event),
                Step::Refreshed(result) => self.refreshed(result),
                Step::Job(result) => self.job_done(result),
            }
        }
    }

    fn emit(&mut self, event: CoreEvent) {
        if !self.outbox.is_empty() {
            self.outbox.push_back(event);
        } else if let Err(mpsc::error::TrySendError::Full(event)) = self.events.try_send(event) {
            self.outbox.push_back(event);
        }
    }

    async fn handle(&mut self, effect: Effect) {
        match effect {
            // The session never starts a second run while one is active.
            Effect::Start(plan) if self.launch.is_none() && self.run.is_none() => {
                self.launch = Some(tokio::spawn(self.launcher.launch(*plan)));
            }
            Effect::Cancel => self.cancel().await,
            // Only a request to stop the actor: reaping then leaves the run.
            Effect::Detach => self.detached = true,
            Effect::AdoptRun { dir } => self.adopt(&dir),
            Effect::DiscoverLiveRuns { dir, project } => {
                self.jobs.spawn(async move {
                    let scanned = tokio::task::spawn_blocking(move || {
                        crate::execution::live::scan(&dir, &project).map_err(|e| format!("{e:#}"))
                    })
                    .await;
                    vec![CoreEvent::LiveRuns(scanned.unwrap_or_else(|error| {
                        Err(format!("Live run discovery failed: {error}"))
                    }))]
                });
            }
            Effect::FinalizeRun { dir } => {
                self.jobs.spawn(async move {
                    let id = dir
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let done = tokio::task::spawn_blocking(move || {
                        crate::execution::live::finalize(&dir).map_err(|e| format!("{e:#}"))
                    })
                    .await;
                    let result =
                        done.unwrap_or_else(|error| Err(format!("Finalizing failed: {error}")));
                    vec![CoreEvent::RunFinalized { id, result }]
                });
            }
            Effect::Refresh {
                root,
                respect_gitignore,
            } => {
                let cache = self.cache.clone();
                self.refreshes.spawn_blocking(move || {
                    cache
                        .lock()
                        .map_err(|_| anyhow!("discovery cache lock poisoned"))
                        .and_then(|mut cache| cache.discover(&root, respect_gitignore))
                });
            }
            effect @ (Effect::ScanHistory { .. }
            | Effect::ResolveResultsDir { .. }
            | Effect::LoadRun { .. }
            | Effect::RecordRun { .. }
            | Effect::UpdateRunMeta { .. }
            | Effect::DeleteRuns { .. }) => {
                let jobs = self.history.start(effect);
                self.spawn_jobs(jobs);
            }
            effect @ Effect::SaveState { .. } => {
                let jobs = self.state.start(effect);
                self.spawn_jobs(jobs);
            }
            effect @ (Effect::DiscoverEnvironments(_)
            | Effect::ProbeEnvironments(_)
            | Effect::CheckEnvironment { .. }) => {
                let jobs = self.environments.start(effect);
                self.spawn_jobs(jobs);
            }
            _ => {}
        }
    }

    fn spawn_jobs(&mut self, jobs: Vec<Job>) {
        for job in jobs {
            self.jobs.spawn(job);
        }
    }

    /// Emit a finished job's events in order. A job that panicked or was aborted
    /// reports nothing; a job that must always answer catches its own failures.
    fn job_done(&mut self, result: Result<Vec<CoreEvent>, JoinError>) {
        for event in result.unwrap_or_default() {
            self.emit(event);
        }
    }

    async fn cancel(&mut self) {
        if let Some(launch) = self.launch.take() {
            launch.abort();
            // A launch that already produced a process keeps it; it is cancelled below.
            match launch.await {
                Ok(Ok(handle)) => {
                    self.emit(CoreEvent::Launched);
                    self.run = Some(handle);
                }
                _ => {
                    self.emit(CoreEvent::StartCancelled);
                    return;
                }
            }
        }
        // `RunHandle::request_cancel` cannot fail today; the mapping keeps the contract.
        if let Some(run) = self.run.as_mut()
            && let Err(error) = run.request_cancel()
        {
            self.emit(CoreEvent::CancelFailed {
                error: format!("{error:#}"),
            });
        }
    }

    /// Watch a live run; never while another run is watched or launching.
    fn adopt(&mut self, dir: &std::path::Path) {
        if self.launch.is_some() || self.run.is_some() {
            return self.emit(CoreEvent::AdoptFailed {
                error: "A run is already active".into(),
            });
        }
        match runner::adopt(dir) {
            Ok((handle, adopted)) => {
                self.run = Some(handle);
                self.emit(CoreEvent::RunAdopted(Box::new(adopted)));
                self.emit(CoreEvent::Launched);
            }
            Err(error) => self.emit(CoreEvent::AdoptFailed {
                error: format!("{error:#}"),
            }),
        }
    }

    fn launched(&mut self, result: Result<Result<RunHandle>, JoinError>) {
        match result {
            Ok(Ok(handle)) => {
                self.run = Some(handle);
                self.emit(CoreEvent::Launched);
            }
            Ok(Err(error)) => self.emit(CoreEvent::StartFailed {
                error: format!("{error:#}"),
            }),
            Err(_) => self.emit(CoreEvent::StartLost),
        }
    }

    fn run_event(&mut self, event: Option<RunEvent>) {
        match event {
            Some(RunEvent::Output { stderr, line }) => {
                self.emit(CoreEvent::Output { stderr, line });
            }
            Some(RunEvent::Partial { stderr, line }) => {
                self.emit(CoreEvent::OutputPartial { stderr, line });
            }
            Some(RunEvent::Ownership { owner }) => self.emit(CoreEvent::RunOwnership { owner }),
            Some(RunEvent::Finished {
                code,
                cancelled,
                elapsed,
                results,
            }) => {
                self.run = None;
                self.emit(CoreEvent::Finished {
                    code,
                    cancelled,
                    elapsed,
                    results,
                });
            }
            None => {
                self.run = None;
                self.emit(CoreEvent::RunLost);
            }
        }
    }

    fn refreshed(&mut self, result: Result<Result<Project>, JoinError>) {
        self.emit(match result {
            Ok(Ok(project)) => CoreEvent::Refreshed(project),
            Ok(Err(error)) => CoreEvent::RefreshFailed {
                error: format!("{error:#}"),
            },
            Err(error) => CoreEvent::RefreshFailed {
                error: format!("discovery task failed: {error}"),
            },
        });
    }

    /// Reap the process before the runtime goes away; nothing more is delivered.
    async fn reap(mut self) -> ShutdownReport {
        let mut report = ShutdownReport::default();
        if let Some(mut launch) = self.launch.take() {
            let result = match tokio::time::timeout(Engine::LAUNCH_GRACE, &mut launch).await {
                Ok(result) => {
                    report.launch_resolved = true;
                    result
                }
                Err(_) => {
                    launch.abort();
                    launch.await
                }
            };
            if let Ok(Ok(handle)) = result {
                self.run = Some(handle);
            }
        }
        if self.detached
            && let Some(run) = self.run.take()
        {
            // Stop watching; the run goes on, free for the next RobotRun to own.
            report.had_run = true;
            run.detach().await;
        }
        if let Some(mut run) = self.run.take() {
            report.had_run = true;
            let _ = run.request_cancel();
            report.run_finished = tokio::time::timeout(Engine::FINISH_GRACE, async {
                while let Some(event) = run.events.recv().await {
                    if matches!(event, RunEvent::Finished { .. }) {
                        return true;
                    }
                }
                false
            })
            .await
            .unwrap_or(false);
        }
        // Let pending jobs (e.g. a `SaveState` sent before `Quit`) land; their
        // events are not delivered. What is still running after the grace is aborted.
        let _ = tokio::time::timeout(JOB_GRACE, async {
            while self.jobs.join_next().await.is_some() {}
        })
        .await;
        self.jobs.abort_all();
        report
    }
}

async fn launched(
    launch: &mut Option<JoinHandle<Result<RunHandle>>>,
) -> Result<Result<RunHandle>, JoinError> {
    match launch {
        Some(launch) => launch.await,
        None => pending().await,
    }
}

async fn run_event(run: &mut Option<RunHandle>) -> Option<RunEvent> {
    match run {
        Some(run) => run.events.recv().await,
        None => pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::Scope;
    use std::{
        path::PathBuf,
        sync::atomic::{AtomicBool, Ordering},
    };
    use tokio::sync::oneshot;

    fn plan() -> Box<ExecutionPlan> {
        Box::new(ExecutionPlan {
            root: PathBuf::from("/nonexistent"),
            program: "robot".into(),
            args: Vec::new(),
            cwd: PathBuf::from("/nonexistent"),
            output_dir: PathBuf::from("/nonexistent/out"),
            test_ids: Vec::new(),
            scope: Scope::Project,
            selected_suites: Vec::new(),
            filter_expression: String::new(),
            expected_tests: Vec::new(),
            source_stamps: Vec::new(),
            selection_file: None,
            kind: Default::default(),
            virtual_env: None,
            env: vec![],
            info: Default::default(),
        })
    }

    /// A launcher that hands out one prepared handle.
    fn handing(handle: RunHandle) -> impl Launch {
        let handle = Mutex::new(Some(handle));
        move |_: ExecutionPlan| {
            let handle = handle.lock().unwrap().take().expect("launched once");
            async move { Ok::<_, anyhow::Error>(handle) }
        }
    }

    fn never(_: ExecutionPlan) -> impl Future<Output = Result<RunHandle>> + Send + 'static {
        pending()
    }

    async fn failing(_: ExecutionPlan) -> Result<RunHandle> {
        Err(anyhow!("No such file").context("Cannot launch \"robot\""))
    }

    async fn panicking(_: ExecutionPlan) -> Result<RunHandle> {
        panic!("launch panicked")
    }

    fn finished(cancelled: bool) -> RunEvent {
        RunEvent::Finished {
            code: Some(0),
            cancelled,
            elapsed: Duration::from_millis(5),
            results: Err("no output.xml".into()),
        }
    }

    /// Everything delivered until the actor exits.
    async fn drain(mut events: mpsc::Receiver<CoreEvent>) -> Vec<CoreEvent> {
        let mut all = Vec::new();
        while let Some(event) = events.recv().await {
            all.push(event);
        }
        all
    }

    #[tokio::test]
    async fn start_failures_are_reported_with_their_full_context() {
        let (engine, mut events) = Engine::spawn_with(&Handle::current(), failing);
        engine.execute(Effect::Start(plan()));
        let Some(CoreEvent::StartFailed { error }) = events.recv().await else {
            panic!("expected StartFailed");
        };
        assert_eq!(error, "Cannot launch \"robot\": No such file");
        assert_eq!(engine.shutdown().await, ShutdownReport::default());
    }

    #[tokio::test]
    async fn a_panicking_launch_is_reported_as_lost() {
        let (engine, mut events) = Engine::spawn_with(&Handle::current(), panicking);
        engine.execute(Effect::Start(plan()));
        assert!(matches!(events.recv().await, Some(CoreEvent::StartLost)));
        engine.shutdown().await;
    }

    #[tokio::test]
    async fn run_events_are_forwarded_and_the_handle_is_dropped_after_finished() {
        let (tx, rx) = mpsc::channel(8);
        let (cancel, _cancelled) = oneshot::channel();
        let (engine, mut events) = Engine::spawn_with(
            &Handle::current(),
            handing(RunHandle::from_parts(rx, cancel)),
        );
        engine.execute(Effect::Start(plan()));
        assert!(matches!(events.recv().await, Some(CoreEvent::Launched)));
        tx.send(RunEvent::Output {
            stderr: true,
            line: "warning".into(),
        })
        .await
        .unwrap();
        tx.send(finished(false)).await.unwrap();
        let Some(CoreEvent::Output { stderr, line }) = events.recv().await else {
            panic!("expected Output");
        };
        assert!(stderr);
        assert_eq!(line, "warning");
        let Some(CoreEvent::Finished {
            code,
            cancelled,
            elapsed,
            results,
        }) = events.recv().await
        else {
            panic!("expected Finished");
        };
        assert_eq!(
            (code, cancelled, elapsed, results.unwrap_err().as_str()),
            (Some(0), false, Duration::from_millis(5), "no output.xml")
        );
        // The handle is gone: its event stream is no longer read.
        tx.closed().await;
        assert_eq!(engine.shutdown().await, ShutdownReport::default());
        assert!(drain(events).await.is_empty());
    }

    #[tokio::test]
    async fn a_run_stream_that_closes_without_finished_is_lost() {
        let (tx, rx) = mpsc::channel(8);
        let (cancel, _cancelled) = oneshot::channel();
        let (engine, mut events) = Engine::spawn_with(
            &Handle::current(),
            handing(RunHandle::from_parts(rx, cancel)),
        );
        engine.execute(Effect::Start(plan()));
        assert!(matches!(events.recv().await, Some(CoreEvent::Launched)));
        drop(tx);
        assert!(matches!(events.recv().await, Some(CoreEvent::RunLost)));
        assert_eq!(engine.shutdown().await, ShutdownReport::default());
    }

    #[tokio::test]
    async fn cancelling_a_launch_that_never_resolves_aborts_it() {
        struct Dropped(Arc<AtomicBool>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let dropped = Arc::new(AtomicBool::new(false));
        let flag = dropped.clone();
        let (engine, mut events) =
            Engine::spawn_with(&Handle::current(), move |_: ExecutionPlan| {
                let guard = Dropped(flag.clone());
                async move {
                    let _guard = guard;
                    pending::<Result<RunHandle>>().await
                }
            });
        engine.execute(Effect::Start(plan()));
        engine.execute(Effect::Cancel);
        assert!(matches!(
            events.recv().await,
            Some(CoreEvent::StartCancelled)
        ));
        assert!(
            dropped.load(Ordering::SeqCst),
            "the launch future was dropped"
        );
        // Nothing is active any more: shutdown has nothing to wait for.
        assert_eq!(engine.shutdown().await, ShutdownReport::default());
        assert!(drain(events).await.is_empty());
    }

    #[tokio::test]
    async fn a_launch_that_won_the_race_with_cancel_is_kept_and_cancelled() {
        let (_tx, rx) = mpsc::channel(8);
        let (cancel, mut cancelled) = oneshot::channel();
        let (events, mut received) = mpsc::channel(Engine::EVENT_CAPACITY);
        let mut actor = Actor::new(never, events);
        // The launch has produced its handle, but the actor has not seen it yet.
        let launch = tokio::spawn(async move { Ok(RunHandle::from_parts(rx, cancel)) });
        while !launch.is_finished() {
            tokio::task::yield_now().await;
        }
        actor.launch = Some(launch);
        actor.handle(Effect::Cancel).await;
        assert!(actor.launch.is_none());
        assert!(actor.run.is_some(), "the handle is kept until Finished");
        assert_eq!(cancelled.try_recv(), Ok(()), "the run was asked to cancel");
        drop(actor);
        assert!(matches!(received.recv().await, Some(CoreEvent::Launched)));
        assert!(received.recv().await.is_none(), "no StartCancelled");
    }

    #[tokio::test]
    async fn cancel_while_running_requests_cancellation_once() {
        let (tx, rx) = mpsc::channel(8);
        let (cancel, cancelled) = oneshot::channel();
        let (engine, mut events) = Engine::spawn_with(
            &Handle::current(),
            handing(RunHandle::from_parts(rx, cancel)),
        );
        engine.execute(Effect::Start(plan()));
        assert!(matches!(events.recv().await, Some(CoreEvent::Launched)));
        engine.execute(Effect::Cancel);
        cancelled.await.unwrap();
        engine.execute(Effect::Cancel);
        tx.send(finished(true)).await.unwrap();
        assert!(matches!(
            events.recv().await,
            Some(CoreEvent::Finished {
                cancelled: true,
                ..
            })
        ));
        assert_eq!(engine.shutdown().await, ShutdownReport::default());
        // `CancelFailed` is unreachable: `RunHandle::request_cancel` always succeeds.
    }

    // The GUI calls `execute` from its foreground thread (ADR 0001 §7).
    const _: () = {
        fn shareable<T: Send + Sync>() {}
        let _ = shareable::<Engine>;
    };

    #[tokio::test]
    async fn cancel_with_nothing_active_and_front_end_effects_do_nothing() {
        use crate::execution::results::Status;
        use crate::protocol::Notice;
        let (engine, events) = Engine::spawn_with(&Handle::current(), never);
        for effect in [
            Effect::Cancel,
            Effect::Notify(Notice::Refreshing),
            Effect::StatusChanged {
                id: "id".into(),
                status: Status::Pass,
            },
            Effect::RunStarted,
            Effect::RunEnded,
            Effect::ShowOutput,
            Effect::Exit,
        ] {
            engine.execute(effect);
        }
        assert_eq!(engine.shutdown().await, ShutdownReport::default());
        assert!(drain(events).await.is_empty());
    }

    #[tokio::test]
    async fn a_poisoned_discovery_cache_fails_the_refresh() {
        let (events, mut received) = mpsc::channel(Engine::EVENT_CAPACITY);
        let mut actor = Actor::new(never, events);
        let cache = actor.cache.clone();
        let _ = std::thread::spawn(move || {
            let _held = cache.lock().unwrap();
            panic!("poison the discovery cache");
        })
        .join();
        actor
            .handle(Effect::Refresh {
                root: PathBuf::from("."),
                respect_gitignore: true,
            })
            .await;
        let result = actor.refreshes.join_next().await.unwrap();
        actor.refreshed(result);
        let Some(CoreEvent::RefreshFailed { error }) = received.recv().await else {
            panic!("expected RefreshFailed");
        };
        assert_eq!(error, "discovery cache lock poisoned");
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_gives_up_on_a_launch_after_the_grace_period() {
        let (engine, events) = Engine::spawn_with(&Handle::current(), never);
        engine.execute(Effect::Start(plan()));
        let started = tokio::time::Instant::now();
        let report = engine.shutdown().await;
        let waited = started.elapsed();
        assert!(
            waited >= Engine::LAUNCH_GRACE
                && waited < Engine::LAUNCH_GRACE + Duration::from_secs(1)
        );
        assert_eq!(report, ShutdownReport::default());
        assert!(drain(events).await.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_gives_up_on_a_run_that_never_finishes() {
        let (_tx, rx) = mpsc::channel(8);
        let (cancel, cancelled) = oneshot::channel();
        let (engine, mut events) = Engine::spawn_with(
            &Handle::current(),
            handing(RunHandle::from_parts(rx, cancel)),
        );
        engine.execute(Effect::Start(plan()));
        assert!(matches!(events.recv().await, Some(CoreEvent::Launched)));
        let started = tokio::time::Instant::now();
        let report = engine.shutdown().await;
        let waited = started.elapsed();
        assert!(
            waited >= Engine::FINISH_GRACE
                && waited < Engine::FINISH_GRACE + Duration::from_secs(1)
        );
        assert_eq!(cancelled.await, Ok(()));
        assert_eq!(
            report,
            ShutdownReport {
                launch_resolved: false,
                run_finished: false,
                had_run: true,
            }
        );
    }

    /// A run that floods output until it is cancelled, then reports `Finished`.
    fn flooding() -> RunHandle {
        let (tx, rx) = mpsc::channel(256);
        let (cancel, mut cancelled) = oneshot::channel::<()>();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut cancelled => break,
                    sent = tx.send(RunEvent::Output { stderr: false, line: "line".into() }) => {
                        if sent.is_err() {
                            return;
                        }
                    }
                }
            }
            let _ = tx.send(finished(true)).await;
        });
        RunHandle::from_parts(rx, cancel)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shutdown_completes_when_the_front_end_stopped_draining() {
        let (engine, mut events) = Engine::spawn_with(&Handle::current(), handing(flooding()));
        engine.execute(Effect::Start(plan()));
        assert!(matches!(events.recv().await, Some(CoreEvent::Launched)));
        // Let the event channel and the run's channel fill up, then stop listening.
        while events.len() < Engine::EVENT_CAPACITY {
            tokio::task::yield_now().await;
        }
        let report = tokio::time::timeout(Duration::from_secs(5), engine.shutdown())
            .await
            .expect("shutdown must not wait for the front-end");
        assert_eq!(
            report,
            ShutdownReport {
                launch_resolved: false,
                run_finished: true,
                had_run: true,
            }
        );
        // Only output from before shutdown was delivered.
        let delivered = drain(events).await;
        assert_eq!(delivered.len(), Engine::EVENT_CAPACITY);
        assert!(
            delivered
                .iter()
                .all(|event| matches!(event, CoreEvent::Output { .. }))
        );
    }

    #[tokio::test]
    async fn a_dropped_engine_leaves_its_run_running() {
        let (_tx, rx) = mpsc::channel(8);
        let (cancel, cancelled) = oneshot::channel();
        let (engine, mut events) = Engine::spawn_with(
            &Handle::current(),
            handing(RunHandle::from_parts(rx, cancel)),
        );
        engine.execute(Effect::Start(plan()));
        assert!(matches!(events.recv().await, Some(CoreEvent::Launched)));
        drop(engine);
        // The actor exits without delivering more, and drops the handle
        // without asking the run to stop (ADR 0003 D6).
        assert!(events.recv().await.is_none());
        assert!(cancelled.await.is_err(), "no stop request");
    }

    #[tokio::test]
    async fn detach_leaves_the_run_and_shutdown_stops_it() {
        let (_tx, rx) = mpsc::channel(8);
        let (cancel, cancelled) = oneshot::channel();
        let (engine, mut events) = Engine::spawn_with(
            &Handle::current(),
            handing(RunHandle::from_parts(rx, cancel)),
        );
        engine.execute(Effect::Start(plan()));
        assert!(matches!(events.recv().await, Some(CoreEvent::Launched)));
        let report = engine.detach().await;
        assert!(report.had_run && !report.run_finished);
        assert!(cancelled.await.is_err(), "no stop request");

        let (tx, rx) = mpsc::channel(8);
        let (cancel, cancelled) = oneshot::channel();
        let (engine, mut events) = Engine::spawn_with(
            &Handle::current(),
            handing(RunHandle::from_parts(rx, cancel)),
        );
        engine.execute(Effect::Start(plan()));
        assert!(matches!(events.recv().await, Some(CoreEvent::Launched)));
        let shutdown = tokio::spawn(engine.shutdown());
        assert_eq!(cancelled.await, Ok(()), "shutdown asks the run to stop");
        tx.send(finished(true)).await.unwrap();
        let report = shutdown.await.unwrap();
        assert!(report.had_run && report.run_finished);
    }

    fn output(line: &str) -> CoreEvent {
        CoreEvent::Output {
            stderr: false,
            line: line.into(),
        }
    }

    fn lines(events: &[CoreEvent]) -> Vec<&str> {
        events
            .iter()
            .map(|event| match event {
                CoreEvent::Output { line, .. } => line.as_str(),
                other => panic!("unexpected {other:?}"),
            })
            .collect()
    }

    #[tokio::test]
    async fn job_events_are_emitted_in_order_and_a_panicking_job_reports_nothing() {
        let (events, received) = mpsc::channel(Engine::EVENT_CAPACITY);
        let (requests, inbox) = mpsc::unbounded_channel();
        let mut actor = Actor::new(never, events);
        let (release, released) = oneshot::channel::<()>();
        actor.spawn_jobs(vec![
            Box::pin(async { panic!("job panicked") }),
            Box::pin(async {
                let _ = released.await;
                vec![output("1"), output("2"), output("3")]
            }),
        ]);
        let actor = tokio::spawn(actor.run(inbox));
        tokio::task::yield_now().await;
        release.send(()).unwrap();
        let mut received = received;
        let mut delivered = Vec::new();
        while delivered.len() < 3 {
            delivered.push(received.recv().await.expect("an event"));
        }
        assert_eq!(lines(&delivered), ["1", "2", "3"]);
        drop(requests);
        assert_eq!(actor.await.unwrap(), ShutdownReport::default());
        assert!(drain(received).await.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_waits_briefly_for_pending_jobs_then_aborts_them() {
        struct Dropped(Arc<AtomicBool>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let (events, received) = mpsc::channel(Engine::EVENT_CAPACITY);
        let mut actor = Actor::new(never, events);
        let landed = Arc::new(AtomicBool::new(false));
        let aborted = Arc::new(AtomicBool::new(false));
        let (flag, guard) = (landed.clone(), Dropped(aborted.clone()));
        actor.spawn_jobs(vec![
            Box::pin(async move {
                tokio::time::sleep(Duration::from_secs(1)).await;
                flag.store(true, Ordering::SeqCst);
                vec![output("saved")]
            }),
            Box::pin(async move {
                let _guard = guard;
                pending::<()>().await;
                vec![]
            }),
        ]);
        let started = tokio::time::Instant::now();
        assert_eq!(actor.reap().await, ShutdownReport::default());
        let waited = started.elapsed();
        assert!(landed.load(Ordering::SeqCst), "the short job finished");
        assert!(waited >= JOB_GRACE && waited < JOB_GRACE + Duration::from_secs(1));
        for _ in 0..100 {
            if aborted.load(Ordering::SeqCst) {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(aborted.load(Ordering::SeqCst), "the stuck job was aborted");
        assert!(
            drain(received).await.is_empty(),
            "nothing is delivered while reaping"
        );
    }
}
