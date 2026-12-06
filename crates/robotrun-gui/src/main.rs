//! `robotrun-gui [PATH]`: open a Robot Framework project in a desktop window.
use anyhow::Result;
use clap::Parser;
use gpui::{App, Application, Bounds, WindowBounds, WindowOptions, prelude::*, px, size};
use robotrun_core::{
    config::{Config, ConfigOverrides},
    session::Session,
    startup,
};
use robotrun_gui::{app::RobotRunApp, bridge::Bridge, input};
use std::path::PathBuf;

/// Robot Framework test explorer and runner (experimental desktop UI).
#[derive(Debug, Parser)]
#[command(version, about)]
struct Args {
    /// Project directory or suite; defaults to the current directory.
    #[arg(default_value = ".")]
    path: PathBuf,
    /// TOML configuration (default: robotrun.toml in the opened project).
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

fn main() -> Result<()> {
    let args = Args::parse();
    let config = Config::load(&args.path, args.config.as_deref(), &args.overrides())?;
    let respect_gitignore = !args.no_gitignore;
    let mut bridge = Bridge::start()?;
    let project = bridge.block_on(async {
        let mut project = startup::discover(&args.path, respect_gitignore).await?;
        startup::check_environment(&config, &mut project).await;
        anyhow::Ok(project)
    })?;
    let session = Session::new(project, config, respect_gitignore);
    let events = bridge.take_events();
    Application::new().run(move |cx: &mut App| {
        input::bind_keys(cx);
        robotrun_gui::app::bind_keys(cx);
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |window, cx| {
                cx.new(|cx| RobotRunApp::new(session, Box::new(bridge), events, window, cx))
            },
        );
        match opened {
            Ok(_) => cx.activate(true),
            Err(error) => {
                eprintln!("Cannot open a window: {error:#}");
                cx.quit();
            }
        }
    });
    Ok(())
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
        assert_eq!(args.path, PathBuf::from("suite"));
        assert_eq!(args.config, Some(PathBuf::from("rr.toml")));
        assert!(args.no_gitignore);
        let overrides = args.overrides();
        assert_eq!(overrides.python.as_deref(), Some("python3"));
        assert_eq!(overrides.robot, None);
        assert_eq!(overrides.output_dir, Some(PathBuf::from("out")));
        assert!(Args::try_parse_from(["robotrun-gui", "--robot", "r", "--python", "p"]).is_err());
        let defaults = Args::parse_from(["robotrun-gui"]);
        assert_eq!(defaults.path, PathBuf::from("."));
        assert!(!defaults.no_gitignore);
    }
}
