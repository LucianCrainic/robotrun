use serde::Deserialize;
use std::path::PathBuf;

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub robot: String,
    pub python: Option<String>,
    pub working_dir: Option<PathBuf>,
    pub output_dir: PathBuf,
    pub python_paths: Vec<PathBuf>,
    pub variables: Vec<String>,
    pub extra_args: Vec<String>,
    /// Glyph set for the explorer and status markers.
    pub icons: IconStyle,
    /// Color for focus, cursor and keys; `default` is the terminal foreground.
    pub accent: Accent,
}

/// `unicode` works in any modern terminal font; `nerd` needs a Nerd Font.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum IconStyle {
    #[default]
    Unicode,
    Nerd,
}
/// One of the terminal palette's own slots, so the accent follows the user's
/// theme. `default` draws focus in the terminal's foreground color and
/// leaves every hue to mean a test status.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Accent {
    #[default]
    Default,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            robot: "robot".into(),
            python: None,
            working_dir: None,
            output_dir: PathBuf::from(".robotrun/results"),
            python_paths: vec![],
            variables: vec![],
            extra_args: vec![],
            icons: IconStyle::default(),
            accent: Accent::default(),
        }
    }
}

impl Config {
    pub fn load(cli: &crate::cli::Cli) -> anyhow::Result<Self> {
        use anyhow::Context;
        let input = cli
            .path
            .canonicalize()
            .with_context(|| format!("Cannot open {}", cli.path.display()))?;
        let project_dir = if input.is_dir() {
            input.clone()
        } else {
            input.parent().unwrap().to_path_buf()
        };
        let config_path = cli
            .config
            .clone()
            .unwrap_or_else(|| project_dir.join("robotrun.toml"));
        let mut config: Self = if config_path.exists() {
            toml::from_str(
                &std::fs::read_to_string(&config_path)
                    .with_context(|| format!("Cannot read {}", config_path.display()))?,
            )
            .with_context(|| format!("Invalid configuration {}", config_path.display()))?
        } else if cli.config.is_some() {
            anyhow::bail!("Configuration {} does not exist", config_path.display());
        } else {
            Self::default()
        };
        if let Some(robot) = &cli.robot {
            config.robot = robot.clone();
            config.python = None;
        }
        if let Some(python) = &cli.python {
            config.python = Some(python.clone());
        }
        if let Some(cwd) = &cli.working_dir {
            config.working_dir = Some(cwd.clone());
        }
        if let Some(icons) = cli.icons {
            config.icons = icons;
        }
        if let Some(accent) = cli.accent {
            config.accent = accent;
        }
        if let Some(output) = &cli.output_dir {
            config.output_dir = output.clone();
        }
        config.python_paths.extend(cli.python_paths.clone());
        config.variables.extend(cli.variables.clone());
        config.extra_args.extend(cli.extra_args.clone());
        let resolve = |path: PathBuf| {
            if path.is_absolute() {
                path
            } else {
                project_dir.join(path)
            }
        };
        config.working_dir = Some(
            resolve(config.working_dir.unwrap_or(project_dir.clone()))
                .canonicalize()
                .context("Invalid working directory")?,
        );
        if !config.working_dir.as_ref().unwrap().is_dir() {
            anyhow::bail!("Working directory must be a directory");
        }
        config.output_dir = resolve(config.output_dir);
        config.python_paths = config.python_paths.into_iter().map(resolve).collect();
        // Explicit executable paths are anchored to the project, bare commands use PATH.
        for executable in std::iter::once(&mut config.robot).chain(config.python.iter_mut()) {
            if std::path::Path::new(executable.as_str())
                .components()
                .count()
                > 1
                && !std::path::Path::new(executable.as_str()).is_absolute()
            {
                *executable = project_dir
                    .join(&*executable)
                    .to_string_lossy()
                    .into_owned();
            }
        }
        Ok(config)
    }
}
