//! `robotrun-web`: RobotRun's engine behind a local web UI.
//!
//! The Rust core (discovery, planning, the Robot process, results, history)
//! runs natively in this process; the browser renders the session and sends
//! commands over a WebSocket. The same server can later sit inside a desktop
//! shell (a system webview pointed at it), unchanged.
use anyhow::{Context, Result};
use clap::Parser;
use robotrun_core::{config::ConfigOverrides, dirs::Dirs};
use std::{net::SocketAddr, path::PathBuf, time::Duration};
use tokio::sync::oneshot;

mod host;
mod notice;
mod profiles;
mod server;
mod view;
mod wire;

#[derive(Debug, Parser)]
#[command(name = "robotrun-web", version, about = "RobotRun in the browser")]
struct Cli {
    /// Project directory or suite file; without it, the last opened test suite, else `.`.
    path: Option<PathBuf>,
    /// Port on 127.0.0.1 (0 picks a free one).
    #[arg(long, default_value_t = 7878)]
    port: u16,
    /// Open the UI in the default browser.
    #[arg(long)]
    open: bool,
    /// Configuration file instead of the global one.
    #[arg(long)]
    config: Option<PathBuf>,
    /// Include suites ignored by .gitignore.
    #[arg(long)]
    no_gitignore: bool,
    /// Run `<python> -m robot`.
    #[arg(long, conflicts_with = "robot")]
    python: Option<String>,
    /// The Robot Framework command.
    #[arg(long)]
    robot: Option<String>,
    /// Where runs are kept (replaces history.dir).
    #[arg(long)]
    output_dir: Option<PathBuf>,
}

/// `~` and `~/…` against the home directory.
pub fn expand_home(path: &str) -> String {
    let home = Dirs::from_env().home;
    match path.strip_prefix('~') {
        Some("") => home.display().to_string(),
        Some(rest) if rest.starts_with('/') => format!("{}{rest}", home.display()),
        _ => path.to_string(),
    }
}

fn main() -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(run());
    runtime.shutdown_timeout(Duration::from_secs(1));
    result
}

async fn run() -> Result<()> {
    let cli = Cli::parse();
    let options = host::OpenOptions {
        config: cli.config.clone(),
        no_gitignore: cli.no_gitignore,
        overrides: ConfigOverrides {
            robot: cli.robot.clone(),
            python: cli.python.clone(),
            output_dir: cli.output_dir.clone(),
            ..Default::default()
        },
    };
    // Without a path: the test suite opened last, as the desktop GUI does.
    let (path, python) = match &cli.path {
        Some(path) => (path.clone(), None),
        None => match profiles::Profiles::load(&Dirs::from_env()) {
            Ok(all) => (all.last.as_ref())
                .and_then(|last| all.profiles.iter().find(|p| &p.name == last))
                .filter(|profile| profile.problem().is_none())
                .map_or((PathBuf::from("."), None), |p| {
                    (p.root.clone(), p.python.clone())
                }),
            Err(_) => (PathBuf::from("."), None),
        },
    };
    let path = host::resolve(&path)?;
    eprintln!("robotrun-web: discovering {}", path.display());
    let opened = host::open(&path, python, &options).await?;
    eprintln!(
        "robotrun-web: {} tests in {} suites",
        opened.session.project().tests.len(),
        opened.session.project().suites.len()
    );
    let requests = host::spawn(opened, options);

    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], cli.port)))
        .await
        .with_context(|| format!("Cannot listen on 127.0.0.1:{}", cli.port))?;
    let port = listener.local_addr()?.port();
    let state = server::AppState {
        host: requests.clone(),
        allowed_hosts: vec![format!("127.0.0.1:{port}"), format!("localhost:{port}")],
    };
    let url = format!("http://127.0.0.1:{port}/");
    eprintln!("robotrun-web: serving {url}  (Ctrl-C stops the server and any run)");
    if cli.open {
        let _ = open::that_detached(&url);
    }
    axum::serve(listener, server::router(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    // Reap the run and let the state save land before exiting.
    let (done, wait) = oneshot::channel();
    if requests.send(host::Request::Shutdown(done)).await.is_ok() {
        let _ = tokio::time::timeout(Duration::from_secs(12), wait).await;
    }
    Ok(())
}
