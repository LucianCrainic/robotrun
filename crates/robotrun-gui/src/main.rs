//! `robotrun-gui [PATH]`: open a Robot Framework project in a desktop window.
//! Without PATH it opens the test suite profile used last (else the current
//! directory); the window switches between saved profiles.
use anyhow::Result;
use clap::Parser;
use gpui::{App, Application, Bounds, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_component::{Root, TitleBar};
use robotrun_core::{config::ConfigOverrides, dirs::Dirs};
use robotrun_gui::{
    app::{ProfileSetup, RobotRunApp},
    assets::Assets,
    config::GuiConfig,
    input,
    profiles::{Profile, Profiles},
    project::Launch,
    theme::ThemePreference,
};
use std::path::PathBuf;

/// Robot Framework test explorer and runner (experimental desktop UI).
#[derive(Debug, Parser)]
#[command(version, about)]
struct Args {
    /// Project directory or suite; defaults to the test suite opened last,
    /// else the current directory.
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

/// What to open first: PATH (with the venv of a profile for it), else the
/// profile opened last, else the current directory. `--python`/`--robot`
/// win over a profile's interpreter.
fn first_project(args: &Args, profiles: &Profiles) -> (PathBuf, Option<Profile>) {
    let cli_executable = args.python.is_some() || args.robot.is_some();
    let profile = match &args.path {
        Some(path) => profiles.for_root(path),
        None => profiles
            .last
            .as_deref()
            .and_then(|name| profiles.get(name))
            .filter(|profile| profile.problem().is_none()),
    };
    let path = match (&args.path, profile) {
        (Some(path), _) => path.clone(),
        (None, Some(profile)) => profile.root.clone(),
        (None, None) => PathBuf::from("."),
    };
    let profile = profile.cloned().map(|mut profile| {
        if cli_executable {
            profile.python = None;
        }
        profile
    });
    (path, profile)
}

fn main() -> Result<()> {
    let args = Args::parse();
    let launch = Launch {
        dirs: Dirs::from_env(),
        config: args.config.clone(),
        respect_gitignore: !args.no_gitignore,
        overrides: args.overrides(),
    };
    let profiles_path = Profiles::path(&launch.dirs);
    let (profiles, profiles_warning) = profiles_path
        .as_deref()
        .map(Profiles::load)
        .unwrap_or_default();
    let (path, profile) = first_project(&args, &profiles);
    let python = profile.as_ref().and_then(|profile| profile.python.clone());
    let opened = match launch.open(&path, python.as_deref()) {
        Ok(opened) => opened,
        // The suite opened last moved or broke: fall back to the current directory.
        Err(error) if args.path.is_none() && profile.is_some() => {
            eprintln!("Cannot open {}: {error:#}", path.display());
            launch.open(std::path::Path::new("."), None)?
        }
        Err(error) => return Err(error),
    };
    let gui = GuiConfig::from_config(opened.session.config())?;
    let theme = args.theme.unwrap_or(gui.theme);
    let active = profile
        .filter(|profile| profile.opens(&opened.session.project().root))
        .map(|profile| profile.name);
    let setup = ProfileSetup {
        launch,
        path: profiles_path,
        profiles,
        active,
        warning: profiles_warning,
    };
    let robotrun_gui::project::Opened {
        session,
        restore,
        mut bridge,
    } = opened;
    let events = bridge.take_events();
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
                        view.set_profiles(setup, window, cx);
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
        assert_eq!(defaults.theme, None);
        assert!(Args::try_parse_from(["robotrun-gui", "--theme", "sepia"]).is_err());
    }

    #[test]
    fn the_first_project_is_the_path_else_the_last_profile() {
        let dir = tempfile::tempdir().unwrap();
        let python = dir.path().join("python");
        std::fs::write(&python, "").unwrap();
        let profiles = Profiles {
            last: Some("Suite".into()),
            profiles: vec![Profile {
                name: "Suite".into(),
                root: dir.path().to_path_buf(),
                python: Some(python.clone()),
            }],
        };
        let none = Profiles::default();
        let bare = Args::parse_from(["robotrun-gui"]);
        assert_eq!(first_project(&bare, &none), (PathBuf::from("."), None));
        let (path, profile) = first_project(&bare, &profiles);
        assert_eq!(path, dir.path());
        assert_eq!(profile.unwrap().python, Some(python.clone()));
        // A PATH with a profile uses its venv, unless --python says otherwise.
        let root = dir.path().display().to_string();
        let named = Args::parse_from(["robotrun-gui", root.as_str()]);
        assert_eq!(
            first_project(&named, &profiles).1.unwrap().python,
            Some(python)
        );
        let cli = Args::parse_from(["robotrun-gui", root.as_str(), "--python", "py"]);
        assert_eq!(first_project(&cli, &profiles).1.unwrap().python, None);
        let other = Args::parse_from(["robotrun-gui", "elsewhere"]);
        assert_eq!(
            first_project(&other, &profiles),
            (PathBuf::from("elsewhere"), None)
        );
    }
}
