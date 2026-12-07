//! `robotrun-gui [PATH]`: open a Robot Framework project in a desktop window.
use anyhow::Result;
use clap::Parser;
use gpui::{App, Application, Bounds, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_component::{Root, TitleBar};
use robotrun_core::{
    config::{Config, ConfigOverrides},
    dirs::Dirs,
    session::Session,
    startup,
};
use robotrun_gui::{
    app::RobotRunApp, assets::Assets, bridge::Bridge, config::GuiConfig, input,
    theme::ThemePreference,
};
use std::path::PathBuf;

/// Robot Framework test explorer and runner (experimental desktop UI).
#[derive(Debug, Parser)]
#[command(version, about)]
struct Args {
    /// Project directory or suite; defaults to the current directory.
    #[arg(default_value = ".")]
    path: PathBuf,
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
    /// Appearance: system (follow the OS), light or dark; overrides [gui] theme.
    #[arg(long, value_parser = parse_theme)]
    theme: Option<ThemePreference>,
}

fn parse_theme(value: &str) -> Result<ThemePreference, String> {
    ThemePreference::parse(value).ok_or_else(|| {
        format!(
            "unknown theme {value:?}; expected one of: {}",
            ThemePreference::NAMES.join(", ")
        )
    })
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
    let dirs = Dirs::from_env();
    let config = Config::load_with(&args.path, args.config.as_deref(), &dirs, &args.overrides())?;
    let gui = GuiConfig::from_config(&config)?;
    let respect_gitignore = !args.no_gitignore;
    let mut bridge = Bridge::start()?;
    let project = bridge.block_on(async {
        let mut project = startup::discover(&args.path, respect_gitignore).await?;
        // With discovery, `robot.command` is a fallback checked by the session.
        if !startup::discovery_picks_environment(&config) {
            startup::check_environment(&config, &mut project).await;
        }
        anyhow::Ok(project)
    })?;
    // Project state and the run history (ADR 0002): read before the window opens.
    let mut restore = startup::restore(&project, &config, &dirs);
    if startup::discovery_picks_environment(&config) {
        restore.command_warning = bridge.block_on(startup::command_warning(&config));
    }
    let session = Session::new(project, config, respect_gitignore);
    let events = bridge.take_events();
    let theme = args.theme.unwrap_or(gui.theme);
    Application::new()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            robotrun_gui::app::init(cx);
            input::bind_keys(cx);
            robotrun_gui::app::bind_keys(cx);
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1480.), px(920.)), cx);
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitleBar::title_bar_options()),
                    window_min_size: Some(size(px(1040.), px(640.))),
                    app_id: Some("robotrun".into()),
                    ..Default::default()
                },
                |window, cx| {
                    let view = cx
                        .new(|cx| RobotRunApp::new(session, Box::new(bridge), events, window, cx));
                    view.update(cx, |view, cx| {
                        view.set_theme(theme, window, cx);
                        view.restore(restore, cx);
                    });
                    cx.new(|cx| Root::new(view, window, cx))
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
            "--theme",
            "dark",
        ]);
        assert_eq!(args.theme, Some(ThemePreference::Dark));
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
        assert_eq!(defaults.theme, None);
        assert!(Args::try_parse_from(["robotrun-gui", "--theme", "sepia"]).is_err());
    }
}
