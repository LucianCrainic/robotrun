//! Carries out engine effects on Tokio and reports `CoreEvent`s (ADR 0001 D3).
//! One actor task owns the launch, the run and the discovery cache. Requests are
//! unbounded so `execute` never blocks; events are bounded like the runner's.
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
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    runtime::Handle,
    sync::mpsc,
    task::{JoinError, JoinHandle, JoinSet},
};

/// The front-end's handle on the engine actor.
pub struct Engine {
    requests: mpsc::UnboundedSender<Effect>,
    actor: JoinHandle<ShutdownReport>,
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
        (Engine { requests, actor }, receiver)
    }

    /// Non-blocking, callable from any thread. Front-end effects are ignored.
    pub fn execute(&self, effect: Effect) {
        if effect.is_engine() {
            let _ = self.requests.send(effect);
        }
    }

    /// Reap exactly like the old TUI loop: wait ≤10 s for a pending launch, cancel the
    /// run, wait ≤6 s for `Finished`. Requests sent before it are carried out first;
    /// events from here on are not delivered. With no run it returns at once.
    pub async fn shutdown(self) -> ShutdownReport {
        drop(self.requests);
        match self.actor.await {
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
            _ => {}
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
    async fn a_dropped_engine_cancels_its_run_and_exits() {
        let (tx, rx) = mpsc::channel(8);
        let (cancel, cancelled) = oneshot::channel();
        let (engine, mut events) = Engine::spawn_with(
            &Handle::current(),
            handing(RunHandle::from_parts(rx, cancel)),
        );
        engine.execute(Effect::Start(plan()));
        assert!(matches!(events.recv().await, Some(CoreEvent::Launched)));
        drop(engine);
        assert_eq!(cancelled.await, Ok(()));
        tx.send(finished(true)).await.unwrap();
        // The actor read Finished while reaping, then exited without delivering it.
        assert!(events.recv().await.is_none());
    }
}
