//! The runtime bridge (ADR 0001 §7): a multi-threaded Tokio runtime on a
//! background thread runs the core `Engine`; GPUI's foreground calls `execute`
//! directly and drains the event receiver on its own executor.
use robotrun_core::{
    engine::{Engine, ShutdownReport},
    protocol::{CoreEvent, Effect},
};
use std::{future::Future, io, thread::JoinHandle, time::Duration};
use tokio::{
    runtime::{Builder, Handle},
    sync::{mpsc::Receiver, oneshot},
};

/// What the GUI needs from the engine; the bridge in the app, a recording fake in tests.
pub trait EngineLink {
    /// Carry out an engine effect without blocking.
    fn execute(&self, effect: Effect);
    /// Reap any run and stop the engine. Later calls return a default report.
    fn shutdown(&mut self) -> ShutdownReport;
    /// Shut down a link the window no longer uses (it switched projects).
    /// The bridge does it on a thread of its own, so the window never waits.
    fn retire(mut self: Box<Self>) {
        self.shutdown();
    }
}

/// The engine on its own runtime thread.
pub struct Bridge {
    engine: Option<Engine>,
    events: Option<Receiver<CoreEvent>>,
    handle: Handle,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Bridge {
    /// Start the runtime thread and spawn the engine on it.
    pub fn start() -> io::Result<Self> {
        let runtime = Builder::new_multi_thread()
            .enable_all()
            .thread_name("robotrun-worker")
            .build()?;
        let handle = runtime.handle().clone();
        let (stop, stopped) = oneshot::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("robotrun-runtime".into())
            .spawn(move || {
                runtime.block_on(async {
                    let _ = stopped.await;
                });
                runtime.shutdown_timeout(Duration::from_secs(2));
            })?;
        let (engine, events) = Engine::spawn_on(&handle);
        Ok(Self {
            engine: Some(engine),
            events: Some(events),
            handle,
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    /// The engine's events; `None` after the first call.
    pub fn take_events(&mut self) -> Option<Receiver<CoreEvent>> {
        self.events.take()
    }

    /// The runtime, e.g. for startup discovery.
    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    /// Run `future` on the runtime from a non-runtime thread.
    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        self.handle.block_on(future)
    }

    /// Reap like the TUI (≤10 s for a launch, ≤6 s for the run), then stop and
    /// join the runtime thread. Blocks the calling (non-runtime) thread.
    pub fn shutdown(mut self) -> ShutdownReport {
        EngineLink::shutdown(&mut self)
    }
}

impl EngineLink for Bridge {
    fn execute(&self, effect: Effect) {
        if let Some(engine) = &self.engine {
            engine.execute(effect);
        }
    }

    fn retire(self: Box<Self>) {
        let spawned = std::thread::Builder::new()
            .name("robotrun-retire".into())
            .spawn(move || drop(self));
        if let Err(error) = spawned {
            eprintln!("Cannot stop the previous engine in the background: {error}");
        }
    }

    fn shutdown(&mut self) -> ShutdownReport {
        let report = match self.engine.take() {
            Some(engine) => self.handle.block_on(engine.shutdown()),
            None => ShutdownReport::default(),
        };
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        report
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        EngineLink::shutdown(self);
    }
}
