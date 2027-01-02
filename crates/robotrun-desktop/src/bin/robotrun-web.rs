//! `robotrun-web`: RobotRun in the browser, the desktop app's server and UI
//! without the window (see the library for the server).
use anyhow::Result;
use clap::Parser;
use robotrun_desktop::{ConfigOverrides, Initial, OpenOptions};
use std::{path::PathBuf, time::Duration};

#[derive(Debug, Parser)]
#[command(name = "robotrun-web", version, about = "RobotRun in the browser")]
struct Cli {
    /// Project directory or suite file; without it, the last opened test
    /// suite, else none (add one in the UI).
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

fn main() -> Result<()> {
    // On Windows this program also leads the runs it starts (ADR 0004 D2).
    robotrun_core::execution::run_helper();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(run());
    runtime.shutdown_timeout(Duration::from_secs(1));
    result
}

async fn run() -> Result<()> {
    let cli = Cli::parse();
    let options = OpenOptions {
        config: cli.config.clone(),
        no_gitignore: cli.no_gitignore,
        overrides: ConfigOverrides {
            robot: cli.robot.clone(),
            python: cli.python.clone(),
            output_dir: cli.output_dir.clone(),
            ..Default::default()
        },
        picker: None,
    };
    // Without a path: the test suite opened last, as the desktop app does,
    // else the UI's welcome page.
    let initial = match cli.path {
        Some(path) => Initial::Open { path, python: None },
        None => match robotrun_desktop::last_suite() {
            Some((path, python)) => Initial::Open { path, python },
            None => Initial::Empty,
        },
    };
    if let Initial::Open { path, .. } = &initial {
        eprintln!("robotrun-web: discovering {}", path.display());
    }
    let running = robotrun_desktop::start(initial, cli.port, options).await?;
    let opened = match &running.project {
        Some((name, tests)) => format!("{name} · {tests} tests"),
        None => "no test suite yet".into(),
    };
    eprintln!(
        "robotrun-web: {opened} · serving {}  (Ctrl-C stops the server; a run goes on and the next RobotRun reconnects to it)",
        running.url
    );
    if cli.open {
        let _ = open::that_detached(&running.url);
    }
    running
        .serve_until(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await;
    Ok(())
}
