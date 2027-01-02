//! RobotRun's graphical front-end: the engine behind a local web UI.
//!
//! The Rust core (discovery, planning, the Robot process, results, history)
//! runs natively in this process; the desktop window's webview, or a browser,
//! renders the session and sends commands over a WebSocket.
//!
//! `start` is everything the two binaries share: open a project, start the
//! host and serve the UI on loopback. `robotrun-desktop` (`src/main.rs`, the
//! `desktop` feature) shows it in a native window; `robotrun-web`
//! (`src/bin/robotrun-web.rs`) serves it to a browser.
use anyhow::{Context, Result};
use robotrun_core::dirs::{self, Dirs};
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
};

mod host;
mod notice;
mod profiles;
mod server;
mod settings;
mod view;
mod wire;

pub use host::{OpenOptions, PickRequest, Picker};
pub use robotrun_core::config::ConfigOverrides;

/// `~` and `~/…` against the home directory.
pub fn expand_home(path: &str) -> String {
    let home = Dirs::from_env().home;
    match path.strip_prefix('~') {
        Some("") => home.display().to_string(),
        Some(rest) if rest.starts_with(std::path::is_separator) => {
            format!("{}{rest}", home.display())
        }
        _ => path.to_string(),
    }
}

/// The test suite opened last (`gui-profiles.toml`), with its interpreter,
/// when it can still be opened.
pub fn last_suite() -> Option<(PathBuf, Option<PathBuf>)> {
    let all = profiles::Profiles::load(&Dirs::from_env()).ok()?;
    let last = all.last.as_ref()?;
    let profile = all.profiles.iter().find(|p| &p.name == last)?;
    profile
        .problem()
        .is_none()
        .then(|| (profile.root.clone(), profile.python.clone()))
}

/// The test suite a server starts with.
#[derive(Clone, Debug, Default)]
pub enum Initial {
    /// None: the UI asks for a test suite to be added or picked.
    #[default]
    Empty,
    /// Open this suite before serving; an error fails `start`.
    Open {
        path: PathBuf,
        python: Option<PathBuf>,
    },
    /// Serve at once and open this suite in the background; an error is
    /// shown in the UI, which then offers the saved suites.
    Background {
        path: PathBuf,
        python: Option<PathBuf>,
    },
}

/// A running server.
pub struct Running {
    pub url: String,
    pub port: u16,
    /// The project opened before serving (`Initial::Open`): its name and tests.
    pub project: Option<(String, usize)>,
    requests: mpsc::Sender<host::Request>,
    stop: oneshot::Sender<()>,
    server: JoinHandle<std::io::Result<()>>,
    active: Arc<AtomicBool>,
}

impl Running {
    /// Whether a run (or its launch) is under way.
    pub fn run_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    /// Stop serving, cancel and reap any run, and let the project state save
    /// land (at most ~12 s).
    pub async fn shutdown(self) {
        self.close(false).await;
    }

    /// Stop serving and leave any run going: the next RobotRun reconnects to
    /// it (ADR 0003 D6). The project state save lands first.
    pub async fn detach(self) {
        self.close(true).await;
    }

    async fn close(self, leave_run: bool) {
        let _ = self.stop.send(());
        let _ = tokio::time::timeout(Duration::from_secs(2), self.server).await;
        let (done, wait) = oneshot::channel();
        let request = host::Request::Shutdown { done, leave_run };
        if self.requests.send(request).await.is_ok() {
            let _ = tokio::time::timeout(Duration::from_secs(12), wait).await;
        }
    }

    /// Serve until `signal` completes, then shut down leaving any run going.
    pub async fn serve_until(self, signal: impl std::future::Future<Output = ()>) {
        signal.await;
        self.detach().await;
    }
}

/// Start the host with `initial` and serve on `127.0.0.1:port` (0 picks a
/// free port). Must run inside a multi-threaded Tokio runtime.
pub async fn start(initial: Initial, port: u16, options: OpenOptions) -> Result<Running> {
    let (opened, background) = match initial {
        Initial::Empty => (None, None),
        Initial::Open { path, python } => {
            let path = canonical(&path)?;
            (Some(host::open(&path, python, &options).await?), None)
        }
        Initial::Background { path, python } => (None, Some((path, python))),
    };
    let project = (opened.as_ref()).map(|opened| {
        let project = opened.session.project();
        (view::project_name(project), project.tests.len())
    });
    let active = Arc::new(AtomicBool::new(false));
    let requests = host::spawn(opened, background, options, active.clone());

    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)))
        .await
        .with_context(|| format!("Cannot listen on 127.0.0.1:{port}"))?;
    let port = listener.local_addr()?.port();
    let state = server::AppState {
        host: requests.clone(),
        allowed_hosts: vec![format!("127.0.0.1:{port}"), format!("localhost:{port}")],
    };
    let (stop, stopped) = oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        axum::serve(listener, server::router(state))
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
    });
    Ok(Running {
        url: format!("http://127.0.0.1:{port}/"),
        port,
        project,
        requests,
        stop,
        server,
        active,
    })
}

fn canonical(path: &Path) -> Result<PathBuf> {
    dirs::canonicalize(path).with_context(|| format!("Cannot open {}", path.display()))
}
