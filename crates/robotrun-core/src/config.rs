//! The effective configuration: built-in defaults < configuration file < CLI flags.
use crate::{dirs::Dirs, environments::EnvSource};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    str::FromStr,
};

/// The commented default `config.toml` (`robotrun --init-config`).
///
/// Skeleton: empty until Phase 1a writes it.
pub const DEFAULT_FILE: &str = "";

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
    /// `[environments]`.
    #[serde(skip)]
    pub environments: EnvironmentsConfig,
    /// `history.keep`: runs kept when a run starts; 0 keeps every run.
    #[serde(skip)]
    pub history_keep: usize,
    /// `--robot` or `--python` was given.
    #[serde(skip)]
    pub executable_override: bool,
    /// Raw front-end sections (`[tui]`, `[gui]`), deserialized by their owners.
    #[serde(skip)]
    pub frontends: BTreeMap<String, toml::Table>,
    /// The file that was loaded, so front-ends can report errors with line numbers.
    #[serde(skip)]
    pub file: Option<ConfigFile>,
}

/// A configuration file as it was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigFile {
    pub path: PathBuf,
    pub text: String,
}

/// `[environments]`: where to look for Python environments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvironmentsConfig {
    pub auto_detect: bool,
    /// Extra environments or directories of environments; `~` expands.
    pub search_paths: Vec<PathBuf>,
    pub include: Vec<EnvSource>,
    /// A name or path used when a project has no remembered choice; empty = none.
    pub default: String,
}
impl Default for EnvironmentsConfig {
    fn default() -> Self {
        Self {
            auto_detect: true,
            search_paths: vec![],
            include: vec![
                EnvSource::Project,
                EnvSource::Active,
                EnvSource::Virtualenvwrapper,
                EnvSource::Pyenv,
                EnvSource::Poetry,
                EnvSource::Pipenv,
                EnvSource::Conda,
                EnvSource::Hatch,
            ],
            default: String::new(),
        }
    }
}

/// `unicode` works in any modern terminal font; `nerd` needs a Nerd Font.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum IconStyle {
    #[default]
    Unicode,
    Nerd,
}
/// One of the terminal palette's own slots, so the accent follows the user's
/// theme. `default` draws focus in the terminal's foreground color and
/// leaves every hue to mean a test status.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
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
impl IconStyle {
    /// Accepted spellings (TOML and `--icons`), in declaration order.
    pub const VARIANTS: &'static [&'static str] = &["unicode", "nerd"];
    const ALL: [Self; 2] = [Self::Unicode, Self::Nerd];
}
impl Accent {
    /// Accepted spellings (TOML and `--accent`), in declaration order.
    pub const VARIANTS: &'static [&'static str] = &[
        "default", "red", "green", "yellow", "blue", "magenta", "cyan",
    ];
    const ALL: [Self; 7] = [
        Self::Default,
        Self::Red,
        Self::Green,
        Self::Yellow,
        Self::Blue,
        Self::Magenta,
        Self::Cyan,
    ];
}
/// Exact, case-sensitive match, like the TOML spelling.
fn variant<T: Copy>(value: &str, names: &[&str], all: &[T], kind: &str) -> anyhow::Result<T> {
    names
        .iter()
        .position(|name| *name == value)
        .map(|index| all[index])
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Invalid {kind} '{value}'; expected one of: {}",
                names.join(", ")
            )
        })
}
impl FromStr for IconStyle {
    type Err = anyhow::Error;
    fn from_str(value: &str) -> anyhow::Result<Self> {
        variant(value, Self::VARIANTS, &Self::ALL, "icon style")
    }
}
impl FromStr for Accent {
    type Err = anyhow::Error;
    fn from_str(value: &str) -> anyhow::Result<Self> {
        variant(value, Self::VARIANTS, &Self::ALL, "accent")
    }
}
/// Front-end settings applied over `robotrun.toml`: scalars replace, lists extend.
#[derive(Clone, Debug, Default)]
pub struct ConfigOverrides {
    /// Also clears a configured `python`.
    pub robot: Option<String>,
    pub python: Option<String>,
    pub working_dir: Option<PathBuf>,
    pub output_dir: Option<PathBuf>,
    pub python_paths: Vec<PathBuf>,
    pub variables: Vec<String>,
    pub extra_args: Vec<String>,
    pub icons: Option<IconStyle>,
    pub accent: Option<Accent>,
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
            environments: EnvironmentsConfig::default(),
            history_keep: 100,
            executable_override: false,
            frontends: BTreeMap::new(),
            file: None,
        }
    }
}

impl Config {
    /// `input` is the opened project path; `config_path` is an explicit --config.
    pub fn load(
        input: &Path,
        config_path: Option<&Path>,
        overrides: &ConfigOverrides,
    ) -> anyhow::Result<Self> {
        Self::load_with(input, config_path, &Dirs::from_env(), overrides)
    }

    /// `load` with explicit per-user directories (tests).
    ///
    /// Skeleton: still reads `<project>/robotrun.toml` and ignores `dirs` (Phase 1a).
    pub fn load_with(
        input: &Path,
        config_path: Option<&Path>,
        dirs: &Dirs,
        overrides: &ConfigOverrides,
    ) -> anyhow::Result<Self> {
        use anyhow::Context;
        let _ = dirs;
        let explicit = config_path;
        let input = input
            .canonicalize()
            .with_context(|| format!("Cannot open {}", input.display()))?;
        let project_dir = if input.is_dir() {
            input.clone()
        } else {
            input.parent().unwrap().to_path_buf()
        };
        let config_path = explicit
            .map(Path::to_path_buf)
            .unwrap_or_else(|| project_dir.join("robotrun.toml"));
        let mut config: Self = if config_path.exists() {
            let text = std::fs::read_to_string(&config_path)
                .with_context(|| format!("Cannot read {}", config_path.display()))?;
            let mut config: Self = toml::from_str(&text)
                .with_context(|| format!("Invalid configuration {}", config_path.display()))?;
            config.file = Some(ConfigFile {
                path: config_path.clone(),
                text,
            });
            config
        } else if explicit.is_some() {
            anyhow::bail!("Configuration {} does not exist", config_path.display());
        } else {
            Self::default()
        };
        config.executable_override = overrides.robot.is_some() || overrides.python.is_some();
        if let Some(robot) = &overrides.robot {
            config.robot = robot.clone();
            config.python = None;
        }
        if let Some(python) = &overrides.python {
            config.python = Some(python.clone());
        }
        if let Some(cwd) = &overrides.working_dir {
            config.working_dir = Some(cwd.clone());
        }
        if let Some(icons) = overrides.icons {
            config.icons = icons;
        }
        if let Some(accent) = overrides.accent {
            config.accent = accent;
        }
        if let Some(output) = &overrides.output_dir {
            config.output_dir = output.clone();
        }
        config.python_paths.extend(overrides.python_paths.clone());
        config.variables.extend(overrides.variables.clone());
        config.extra_args.extend(overrides.extra_args.clone());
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

    /// The configuration file to read: `config_path` (`--config`), else
    /// `<config_home>/robotrun/config.toml`.
    pub fn resolve_path(config_path: Option<&Path>, dirs: &Dirs) -> PathBuf {
        config_path
            .map(Path::to_path_buf)
            .unwrap_or_else(|| dirs.config_file())
    }

    /// TOML of the effective core sections and the raw front-end sections
    /// (`robotrun --print-config`).
    ///
    /// Skeleton: empty (Phase 1a).
    pub fn print_effective(&self) -> String {
        String::new()
    }
}
