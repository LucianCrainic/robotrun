//! `robotrun-gui [PATH]`: open a Robot Framework project in a desktop window.
//!
//! Started from a terminal without PATH it opens the current directory.
//! Started from Finder, a desktop launcher or the Dock (no terminal on stdin)
//! it asks for a folder instead of scanning whatever directory the launcher
//! happened to use, which is `/` for a macOS app bundle.
use anyhow::Result;
use clap::Parser;
use gpui::{
    App, Application, Bounds, PathPromptOptions, WindowBounds, WindowOptions, prelude::*, px, size,
};
use robotrun_core::{
    config::{Config, ConfigOverrides},
    session::Session,
    startup,
};
use robotrun_gui::{app::RobotRunApp, bridge::Bridge, input};
use std::io::IsTerminal;
use std::path::PathBuf;

/// Robot Framework test explorer and runner (experimental desktop UI).
#[derive(Debug, Clone, Parser)]
#[command(version, about)]
struct Args {
    /// Project directory or suite; defaults to the current directory when
    /// started from a terminal, otherwise a folder picker opens.
    path: Option<PathBuf>,
    /// TOML configuration (default: ~/.config/robotrun/config.toml).
    #[arg(long)]
    config: Option<PathBuf>,
    /// Include paths excluded by .gitignore.
    #[arg(long)]
    no_gitignore: bool,
    /// Robot Framework executable (default: robot).
    #[arg(long, conflicts_with = "python")]
    robot: Option<String>,
    /// Invoke this Python executable with -m robot instead.
    #[arg(long)]
    python: Option<String>,
    /// Where Robot writes its artifacts.
    #[arg(long)]
    output_dir: Option<PathBuf>,
}

impl Args {
    fn overrides(&self) -> ConfigOverrides {
        ConfigOverrides {
            robot: self.robot.clone(),
            python: self.python.clone(),
            output_dir: self.output_dir.clone(),
            ..ConfigOverrides::default()
        }
    }
}

/// The project to open without asking, or `None` when the user must pick one.
fn initial_path(explicit: Option<PathBuf>, from_terminal: bool) -> Option<PathBuf> {
    explicit.or_else(|| from_terminal.then(|| PathBuf::from(".")))
}

fn main() -> Result<()> {
    let args = Args::parse();
    let from_terminal = std::io::stdin().is_terminal();
    #[cfg(unix)]
    if !from_terminal && let Some(path) = login_shell_path() {
        // SAFETY: no other thread exists yet; login_shell_path joined its helper.
        unsafe { std::env::set_var("PATH", path) };
    }
    let path = initial_path(args.path.clone(), from_terminal);
    // A path from the command line fails fast on the terminal, before any window.
    let ready = match &path {
        Some(path) => Some(load_project(&args, path)?),
        None => None,
    };
    Application::new().run(move |cx: &mut App| {
        input::bind_keys(cx);
        robotrun_gui::app::bind_keys(cx);
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        if let Some((session, bridge)) = ready {
            open_window(session, bridge, cx);
            return;
        }
        cx.activate(true);
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open Robot Framework project".into()),
        });
        cx.spawn(async move |cx| {
            let folder = match picked.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(error)) => {
                    eprintln!("Cannot open a folder picker: {error:#}");
                    None
                }
                _ => None,
            };
            cx.update(|cx| match folder.map(|path| load_project(&args, &path)) {
                Some(Ok((session, bridge))) => open_window(session, bridge, cx),
                Some(Err(error)) => {
                    eprintln!("Cannot open the project: {error:#}");
                    cx.quit();
                }
                None => cx.quit(),
            })
        })
        .detach();
    });
    Ok(())
}

/// Finder, the Dock and desktop launchers start apps with a minimal `PATH`,
/// so `robot` from Homebrew, pipx or a virtualenv would not be found. Ask
/// the user's login shell for the `PATH` a terminal would have, giving up
/// after a few seconds on a shell whose startup files hang.
#[cfg(unix)]
fn login_shell_path() -> Option<String> {
    use std::process::{Command, Stdio};
    use std::time::Duration;
    const MARKER: &str = "__ROBOTRUN_ENV__";
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
    let child = Command::new(shell)
        .args(["-l", "-i", "-c", &format!("echo {MARKER}; /usr/bin/env")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let (sender, receiver) = std::sync::mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let _ = sender.send(child.wait_with_output());
    });
    let output = receiver.recv_timeout(Duration::from_secs(5)).ok()?.ok()?;
    waiter.join().ok()?;
    path_from_env_dump(&String::from_utf8_lossy(&output.stdout), MARKER)
}

/// The `PATH=` line `env` printed after `marker`; shell startup noise before
/// the marker is ignored.
#[cfg(unix)]
fn path_from_env_dump(dump: &str, marker: &str) -> Option<String> {
    let (_, env) = dump.split_once(marker)?;
    env.lines()
        .find_map(|line| line.strip_prefix("PATH="))
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
}

/// Discovers the project at `path` and checks the Robot environment.
fn load_project(args: &Args, path: &std::path::Path) -> Result<(Session, Bridge)> {
    let config = Config::load(path, args.config.as_deref(), &args.overrides())?;
    let respect_gitignore = !args.no_gitignore;
    let bridge = Bridge::start()?;
    let project = bridge.block_on(async {
        let mut project = startup::discover(path, respect_gitignore).await?;
        startup::check_environment(&config, &mut project).await;
        anyhow::Ok(project)
    })?;
    Ok((Session::new(project, config, respect_gitignore), bridge))
}

fn open_window(session: Session, mut bridge: Bridge, cx: &mut App) {
    let events = bridge.take_events();
    let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| RobotRunApp::new(session, Box::new(bridge), events, window, cx)),
    );
    match opened {
        Ok(_) => cx.activate(true),
        Err(error) => {
            eprintln!("Cannot open a window: {error:#}");
            cx.quit();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_map_to_config_overrides() {
        let args = Args::parse_from([
            "robotrun-gui",
            "suite",
            "--config",
            "rr.toml",
            "--no-gitignore",
            "--python",
            "python3",
            "--output-dir",
            "out",
        ]);
        assert_eq!(args.path, Some(PathBuf::from("suite")));
        assert_eq!(args.config, Some(PathBuf::from("rr.toml")));
        assert!(args.no_gitignore);
        let overrides = args.overrides();
        assert_eq!(overrides.python.as_deref(), Some("python3"));
        assert_eq!(overrides.robot, None);
        assert_eq!(overrides.output_dir, Some(PathBuf::from("out")));
        assert!(Args::try_parse_from(["robotrun-gui", "--robot", "r", "--python", "p"]).is_err());
        let defaults = Args::parse_from(["robotrun-gui"]);
        assert_eq!(defaults.path, None);
        assert!(!defaults.no_gitignore);
    }

    #[test]
    fn launchers_without_a_terminal_ask_for_a_folder() {
        let explicit = Some(PathBuf::from("suite"));
        assert_eq!(initial_path(explicit.clone(), false), explicit);
        assert_eq!(initial_path(explicit.clone(), true), explicit);
        assert_eq!(initial_path(None, true), Some(PathBuf::from(".")));
        assert_eq!(initial_path(None, false), None);
    }

    #[cfg(unix)]
    #[test]
    fn login_shell_path_skips_startup_noise() {
        let dump = "PATH=/noise\nwelcome!\nMARK\nHOME=/h\nPATH=/opt/homebrew/bin:/usr/bin\n";
        assert_eq!(
            path_from_env_dump(dump, "MARK").as_deref(),
            Some("/opt/homebrew/bin:/usr/bin")
        );
        assert_eq!(path_from_env_dump("PATH=/x\n", "MARK"), None);
        assert_eq!(path_from_env_dump("MARK\nPATH=\n", "MARK"), None);
    }
}
