//! The effective configuration: built-in defaults < the global configuration
//! file < CLI flags (ADR 0002 D1, D2).
//!
//! Core reads `[robot]`, `[environments]` and `[history]`; `[tui]` and `[gui]`
//! are kept raw for their front-ends, which deserialize them from the original
//! text (`Config::file`) so their errors carry line numbers too.
use crate::{
    dirs::{Dirs, expand_tilde},
    environments::EnvSource,
    state::project_key,
    sys,
};
use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    str::FromStr,
};

/// The commented default `config.toml` (`robotrun --init-config`): every key
/// set to its built-in default.
pub const DEFAULT_FILE: &str = r##"# robotrun configuration, shared by every project.
#
# Location: $XDG_CONFIG_HOME/robotrun/config.toml, else ~/.config/robotrun/config.toml.
# `robotrun --config <file>` reads another file instead. Command-line flags win over
# this file: single values replace, lists extend. `robotrun --print-config` shows the
# effective result. Every key below is set to its built-in default.

[robot]
# Robot Framework command; used only when no Python environment is selected.
command = "robot"
# Variables passed with --variable, e.g. ["ENV:local"].
variables = []
# Directories passed with --pythonpath; relative paths are inside the project.
pythonpath = []
# Extra Robot options, one argument per item, e.g. ["--loglevel", "DEBUG"].
extra_args = []
# Directory Robot runs in; empty = the project root, relative = inside the project.
working_dir = ""

[environments]
# Look for the project's and the machine's Python environments.
auto_detect = true
# Extra environments, or directories of environments, to list; ~ expands.
search_paths = []
# Which sources to search (always listed in a fixed order); "configured" (search_paths) is implied when set.
include = ["project", "active", "virtualenvwrapper", "pyenv", "poetry", "pipenv", "conda", "hatch"]
# Environment name or path used when a project has no remembered choice; empty = none.
default = ""

[history]
# Where runs are kept: one ~/.robotrun for every project by default, a directory per
# project in it ("{project}" = project name and path hash). Relative = inside the project.
dir = "~/.robotrun/{project}"
# Runs kept when a run starts (pinned and merged runs do not count); 0 = keep every run.
keep = 100

[tui]
# Glyphs: "unicode" works with any font, "nerd" needs a Nerd Font.
icons = "unicode"
# Focus color from the terminal palette: default (blue), red, green, yellow, blue, magenta, cyan, mono (terminal foreground).
accent = "default"
# Layout when a project has none saved yet: split, stacked, explorer or detail.
layout = "split"
# Explorer width (split) or height (stacked), in percent of the screen: 25 to 75.
split = 42
# Show test and run durations.
show_durations = true
# Durations at or above this many seconds are drawn in the normal foreground.
slow_test_secs = 1.0
# Highlight .robot syntax in the Source tab.
syntax_highlighting = true
# The cursor follows the running test until you move it.
follow_running = true
# Mouse clicks and wheel; hold Shift (Option in iTerm2) to select text while it is on.
mouse = false
# When a run finishes: "off", "bell" (terminal bell) or "osc" (desktop notification, OSC 9).
notify = "off"
# Explorer order of directories and suite files: "lexical" (by character code, T10 before T2),
# "natural" (T2 before T10) or "modified" (by modification time). Tests keep their source order.
sort = "lexical"
# Reverse the order (with "modified": newest first).
sort_descending = false
# Directories before suite files, whatever the sort.
directories_first = true

# Colors, laid out as Alacritty's [colors]. RobotRun draws with your
# terminal's palette; a color set here ("#rrggbb" or "0xrrggbb") replaces that
# slot, and one left out stays the terminal's own. Example (gruvbox dark):
# [tui.colors.primary]
# foreground = "#ebdbb2"
# background = "#282828"
# [tui.colors.normal]
# black = "#282828"
# red = "#cc241d"
# green = "#98971a"
# yellow = "#d79921"
# blue = "#458588"
# magenta = "#b16286"
# cyan = "#689d6a"
# white = "#a89984"
# [tui.colors.bright]
# black = "#928374"
# red = "#fb4934"
# green = "#b8bb26"
# yellow = "#fabd2f"
# blue = "#83a598"
# magenta = "#d3869b"
# cyan = "#8ec07c"
# white = "#ebdbb2"
"##;

/// The effective, resolved configuration.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// `robot.command`, or `--robot`.
    pub robot: String,
    /// `--python` (command line only): run `<python> -m robot`.
    pub python: Option<String>,
    /// `robot.working_dir`, resolved; `Some` after `load`.
    pub working_dir: Option<PathBuf>,
    /// `history.dir`, resolved; the project's own results folder once
    /// `Session` knows it (`ProjectState::results_dir`).
    pub output_dir: PathBuf,
    /// `--output-dir` was given: it wins over the remembered results folder.
    pub output_dir_override: bool,
    /// `robot.pythonpath`, resolved.
    pub python_paths: Vec<PathBuf>,
    pub variables: Vec<String>,
    pub extra_args: Vec<String>,
    /// `--listener` values (from execution overrides).
    pub listeners: Vec<String>,
    /// Robot tag patterns the planner applies itself (from execution overrides).
    pub include_tags: Vec<String>,
    pub exclude_tags: Vec<String>,
    /// Environment changes for the child only, by name: `None` removes it
    /// (from execution overrides, see `overrides::env_changes`).
    pub env: Vec<(String, Option<String>)>,
    /// `[environments]`.
    pub environments: EnvironmentsConfig,
    /// `history.keep`: runs kept when a run starts; 0 keeps every run.
    pub history_keep: usize,
    /// `--robot` or `--python` was given.
    pub executable_override: bool,
    /// Raw front-end sections (`[tui]`, `[gui]`), deserialized by their owners.
    pub frontends: BTreeMap<String, toml::Table>,
    /// The file that was loaded, so front-ends can report errors with line numbers.
    pub file: Option<ConfigFile>,
}

/// A configuration file as it was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigFile {
    pub path: PathBuf,
    pub text: String,
}

impl ConfigFile {
    /// `error` (from deserializing `text`) as
    /// `Invalid configuration <file>:<line>: <key>: <message>`. The line and the
    /// key come from the error's span; each is left out when unknown.
    pub fn error(&self, error: &toml::de::Error) -> anyhow::Error {
        let mut location = self.path.display().to_string();
        if let Some(span) = error.span() {
            let start = span.start.min(self.text.len());
            let line = self.text.as_bytes()[..start]
                .iter()
                .filter(|&&byte| byte == b'\n')
                .count()
                + 1;
            location.push_str(&format!(":{line}"));
            if let Some(key) = key_at(&self.text, start) {
                location.push_str(&format!(": {key}"));
            }
        }
        anyhow!("Invalid configuration {location}: {}", error.message())
    }

    /// `message` about the value of `[section].key` as
    /// `Invalid configuration <file>:<line>: [section].key: <message>`; the
    /// line is left out when the key is not found.
    pub(crate) fn value_error(
        &self,
        section: &str,
        key: &str,
        message: impl std::fmt::Display,
    ) -> anyhow::Error {
        let mut location = self.path.display().to_string();
        if let Some(start) = value_offset(&self.text, section, key) {
            let line = self.text.as_bytes()[..start]
                .iter()
                .filter(|&&byte| byte == b'\n')
                .count()
                + 1;
            location.push_str(&format!(":{line}"));
        }
        anyhow!("Invalid configuration {location}: [{section}].{key}: {message}")
    }
}

/// Where the value of `[section].key` starts in `text`.
fn value_offset(text: &str, section: &str, key: &str) -> Option<usize> {
    use toml::de::{DeTable, DeValue};
    let root = DeTable::parse(text).ok()?;
    let (_, section) = (root.get_ref().iter()).find(|(name, _)| name.get_ref() == section)?;
    let DeValue::Table(entries) = section.get_ref() else {
        return None;
    };
    let (_, value) = entries.iter().find(|(name, _)| name.get_ref() == key)?;
    Some(value.span().start)
}

/// The path of the innermost key or value containing `offset`, e.g.
/// `[history].keep`, `[environments].include[2]` or `bogus`.
fn key_at(text: &str, offset: usize) -> Option<String> {
    use toml::de::{DeTable, DeValue};
    enum Part {
        Key(String),
        Index(usize),
    }
    fn table(table: &DeTable<'_>, offset: usize, path: &mut Vec<Part>) -> bool {
        for (key, value) in table.iter() {
            path.push(Part::Key(key.get_ref().to_string()));
            if key.span().contains(&offset) || item(value, offset, path) {
                return true;
            }
            path.pop();
        }
        false
    }
    fn item(value: &toml::Spanned<DeValue<'_>>, offset: usize, path: &mut Vec<Part>) -> bool {
        let inner = match value.get_ref() {
            DeValue::Table(entries) => table(entries, offset, path),
            DeValue::Array(items) => items.iter().enumerate().any(|(index, value)| {
                path.push(Part::Index(index));
                let found = item(value, offset, path);
                if !found {
                    path.pop();
                }
                found
            }),
            _ => false,
        };
        inner || value.span().contains(&offset)
    }
    let root = DeTable::parse(text).ok()?;
    let mut path = vec![];
    if !table(root.get_ref(), offset, &mut path) {
        return None;
    }
    let mut parts = path.iter();
    let mut out = match parts.next()? {
        Part::Key(key) if path.len() > 1 => format!("[{key}]"),
        Part::Key(key) => key.clone(),
        Part::Index(_) => return None,
    };
    for part in parts {
        match part {
            Part::Key(key) => {
                out.push('.');
                out.push_str(key);
            }
            Part::Index(index) => out.push_str(&format!("[{index}]")),
        }
    }
    Some(out)
}

/// Where runs are kept for `dir`, as `history.dir`, `--output-dir` or a
/// project's results folder gives it: `{project}` and `~` are replaced, and a
/// relative path is inside the project.
pub fn resolve_history_dir(
    dir: &Path,
    project_dir: &Path,
    working_dir: &Path,
    dirs: &Dirs,
) -> Result<PathBuf> {
    let dir = match dir.to_str() {
        Some(text) if text.contains("{project}") => {
            PathBuf::from(text.replace("{project}", &project_key(project_dir)))
        }
        _ => dir.to_path_buf(),
    };
    let resolved = project_dir.join(expand_tilde(&dir, &dirs.home));
    check_history_dir(&dir, &resolved, project_dir, working_dir)?;
    Ok(resolved)
}

/// `history.dir` (`raw`, resolved to `resolved`) must be a directory of its
/// own: not empty, and not the project, the working directory or the current
/// directory, which hold the user's own files.
fn check_history_dir(
    raw: &Path,
    resolved: &Path,
    project: &Path,
    working_dir: &Path,
) -> Result<()> {
    if raw.as_os_str().is_empty() {
        anyhow::bail!("The history directory must not be empty");
    }
    let resolved = normalize(resolved);
    let resolved = sys::canonicalize(&resolved).unwrap_or(resolved);
    let current = std::env::current_dir()
        .and_then(|dir| sys::canonicalize(&dir))
        .ok();
    for (directory, what) in [
        (Some(project.to_path_buf()), "the project directory"),
        (Some(working_dir.to_path_buf()), "the working directory"),
        (current, "the current directory"),
    ] {
        if directory.is_some_and(|directory| directory == resolved) {
            anyhow::bail!(
                "The history directory {} is {what}; use a directory of its own, such as {DEFAULT_HISTORY_DIR:?}",
                resolved.display()
            );
        }
    }
    Ok(())
}

/// `path` without `.` components and with `..` applied to what precedes it.
fn normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir
                if matches!(out.components().next_back(), Some(Component::Normal(_))) =>
            {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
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

// The file's sections (ADR 0002 §4); every key has a default.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, expecting = "a table")]
struct FileSections {
    robot: RobotSection,
    environments: EnvironmentsSection,
    history: HistorySection,
    tui: Option<toml::Table>,
    gui: Option<toml::Table>,
}
#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields, expecting = "a table")]
struct RobotSection {
    command: String,
    variables: Vec<String>,
    pythonpath: Vec<PathBuf>,
    extra_args: Vec<String>,
    /// Empty = the project root.
    working_dir: PathBuf,
}
impl Default for RobotSection {
    fn default() -> Self {
        Self {
            command: "robot".into(),
            variables: vec![],
            pythonpath: vec![],
            extra_args: vec![],
            working_dir: PathBuf::new(),
        }
    }
}
#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields, expecting = "a table")]
struct EnvironmentsSection {
    auto_detect: bool,
    search_paths: Vec<PathBuf>,
    include: Vec<EnvSource>,
    default: String,
}
impl Default for EnvironmentsSection {
    fn default() -> Self {
        let EnvironmentsConfig {
            auto_detect,
            search_paths,
            include,
            default,
        } = EnvironmentsConfig::default();
        Self {
            auto_detect,
            search_paths,
            include,
            default,
        }
    }
}
#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields, expecting = "a table")]
struct HistorySection {
    dir: String,
    keep: usize,
}
impl Default for HistorySection {
    fn default() -> Self {
        Self {
            dir: DEFAULT_HISTORY_DIR.into(),
            keep: 100,
        }
    }
}
/// One `.robotrun` for the whole machine, a directory per project in it:
/// runs never land in the repository.
const DEFAULT_HISTORY_DIR: &str = "~/.robotrun/{project}";

/// `unicode` works in any modern terminal font; `nerd` needs a Nerd Font.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum IconStyle {
    #[default]
    Unicode,
    Nerd,
}
/// One of the terminal palette's own slots, so the accent follows the user's
/// theme. `default` is the palette's blue; `mono` draws focus in the
/// terminal's foreground color.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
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
    Mono,
}
impl IconStyle {
    /// Accepted spellings (TOML and `--icons`), in declaration order.
    pub const VARIANTS: &'static [&'static str] = &["unicode", "nerd"];
    const ALL: [Self; 2] = [Self::Unicode, Self::Nerd];
}
impl Accent {
    /// Accepted spellings (TOML and `--accent`), in declaration order.
    pub const VARIANTS: &'static [&'static str] = &[
        "default", "red", "green", "yellow", "blue", "magenta", "cyan", "mono",
    ];
    const ALL: [Self; 8] = [
        Self::Default,
        Self::Red,
        Self::Green,
        Self::Yellow,
        Self::Blue,
        Self::Magenta,
        Self::Cyan,
        Self::Mono,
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

/// Front-end settings applied over the configuration file: scalars replace,
/// lists extend.
#[derive(Clone, Debug, Default)]
pub struct ConfigOverrides {
    pub robot: Option<String>,
    pub python: Option<String>,
    pub working_dir: Option<PathBuf>,
    /// Replaces `history.dir`.
    pub output_dir: Option<PathBuf>,
    pub python_paths: Vec<PathBuf>,
    pub variables: Vec<String>,
    pub extra_args: Vec<String>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            robot: "robot".into(),
            python: None,
            working_dir: None,
            // Unresolved, for embedders and tests: `load` gives the real
            // default, under the home directory.
            output_dir: PathBuf::from(".robotrun/results"),
            output_dir_override: false,
            python_paths: vec![],
            variables: vec![],
            extra_args: vec![],
            listeners: vec![],
            include_tags: vec![],
            exclude_tags: vec![],
            env: vec![],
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
    ) -> Result<Self> {
        Self::load_with(input, config_path, &Dirs::from_env(), overrides)
    }

    /// `load` with explicit per-user directories. The file is `--config`, else
    /// `dirs.config_file()`; a missing default file means built-in defaults, a
    /// missing explicit one is an error. Relative paths are inside the project
    /// (the opened directory, or the directory of an opened file).
    pub fn load_with(
        input: &Path,
        config_path: Option<&Path>,
        dirs: &Dirs,
        overrides: &ConfigOverrides,
    ) -> Result<Self> {
        let input =
            sys::canonicalize(input).with_context(|| format!("Cannot open {}", input.display()))?;
        let project_dir = if input.is_dir() {
            input
        } else {
            input
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| input.clone())
        };
        let path = Self::resolve_path(config_path, dirs);
        // Without a known home the default file would be looked up below the
        // current directory: it is not read.
        let readable = config_path.is_some() || Dirs::known(&path);
        let (sections, file) = if readable && path.exists() {
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("Cannot read {}", path.display()))?;
            let file = ConfigFile { path, text };
            let sections: FileSections =
                toml::from_str(&file.text).map_err(|error| file.error(&error))?;
            (sections, Some(file))
        } else if config_path.is_some() {
            anyhow::bail!("Configuration {} does not exist", path.display());
        } else {
            (FileSections::default(), None)
        };
        Self::resolve(sections, file, &project_dir, dirs, overrides)
    }

    fn resolve(
        sections: FileSections,
        file: Option<ConfigFile>,
        project_dir: &Path,
        dirs: &Dirs,
        overrides: &ConfigOverrides,
    ) -> Result<Self> {
        let FileSections {
            robot,
            environments,
            history,
            tui,
            gui,
        } = sections;
        let anchor = |path: &Path| {
            let path = expand_tilde(path, &dirs.home);
            if path.is_absolute() {
                path
            } else {
                project_dir.join(path)
            }
        };
        // A value from the file names the file, the line and the key.
        let in_file = |section: &str, key: &str, error: anyhow::Error| match &file {
            Some(file) => file.value_error(section, key, format!("{error:#}")),
            None => error,
        };
        let working_dir = (overrides.working_dir.clone()).unwrap_or(robot.working_dir);
        let resolved = (|| {
            let working_dir = if working_dir.as_os_str().is_empty() {
                project_dir.to_path_buf()
            } else {
                anchor(&working_dir)
            };
            let working_dir =
                sys::canonicalize(&working_dir).context("Invalid working directory")?;
            if !working_dir.is_dir() {
                anyhow::bail!("Working directory must be a directory");
            }
            Ok(working_dir)
        })();
        let working_dir = match resolved {
            Err(error) if overrides.working_dir.is_none() => {
                return Err(in_file("robot", "working_dir", error));
            }
            resolved => resolved?,
        };
        let history_dir = match &overrides.output_dir {
            Some(dir) => dir.clone(),
            None => PathBuf::from(history.dir),
        };
        let output_dir = resolve_history_dir(&history_dir, project_dir, &working_dir, dirs)
            .map_err(|error| match &overrides.output_dir {
                Some(dir) => anyhow!("Invalid --output-dir {}: {error:#}", dir.display()),
                None => in_file("history", "dir", error),
            })?;
        let python_paths = (robot.pythonpath.iter())
            .chain(&overrides.python_paths)
            .map(|path| anchor(path))
            .collect();
        let executable_override = overrides.robot.is_some() || overrides.python.is_some();
        let mut command = overrides.robot.clone().unwrap_or(robot.command);
        let mut python = overrides.python.clone();
        // Explicit executable paths are anchored to the project, bare commands use PATH.
        for executable in std::iter::once(&mut command).chain(python.iter_mut()) {
            let path = Path::new(executable.as_str());
            if path.components().count() > 1 && !path.is_absolute() {
                *executable = project_dir.join(path).to_string_lossy().into_owned();
            }
        }
        let frontends = [("tui", tui), ("gui", gui)]
            .into_iter()
            .filter_map(|(name, table)| Some((name.to_owned(), table?)))
            .collect();
        let mut variables = robot.variables;
        variables.extend(overrides.variables.iter().cloned());
        let mut extra_args = robot.extra_args;
        extra_args.extend(overrides.extra_args.iter().cloned());
        Ok(Self {
            robot: command,
            python,
            working_dir: Some(working_dir),
            output_dir,
            output_dir_override: overrides.output_dir.is_some(),
            python_paths,
            variables,
            extra_args,
            listeners: vec![],
            include_tags: vec![],
            exclude_tags: vec![],
            env: vec![],
            environments: EnvironmentsConfig {
                auto_detect: environments.auto_detect,
                search_paths: environments.search_paths,
                include: environments.include,
                default: environments.default,
            },
            history_keep: history.keep,
            executable_override,
            frontends,
            file,
        })
    }

    /// The configuration file to read: `config_path` (`--config`), else
    /// `<config_home>/robotrun/config.toml`.
    pub fn resolve_path(config_path: Option<&Path>, dirs: &Dirs) -> PathBuf {
        config_path
            .map(Path::to_path_buf)
            .unwrap_or_else(|| dirs.config_file())
    }

    /// TOML of the effective core sections and the raw front-end sections
    /// (`robotrun --print-config`). Loading the output as the configuration
    /// file of the same project gives the same settings. `--python` is not a
    /// file setting; it is shown as a comment.
    pub fn print_effective(&self) -> String {
        // Field order is the order of `DEFAULT_FILE`.
        #[derive(Serialize)]
        struct Effective<'a> {
            robot: Robot<'a>,
            environments: Environments<'a>,
            history: History,
        }
        #[derive(Serialize)]
        struct Robot<'a> {
            command: &'a str,
            variables: &'a [String],
            pythonpath: Vec<String>,
            extra_args: &'a [String],
            working_dir: String,
        }
        #[derive(Serialize)]
        struct Environments<'a> {
            auto_detect: bool,
            search_paths: Vec<String>,
            include: &'a [EnvSource],
            default: &'a str,
        }
        #[derive(Serialize)]
        struct History {
            dir: String,
            keep: usize,
        }
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let texts = |paths: &[PathBuf]| paths.iter().map(|path| text(path)).collect();
        let effective = Effective {
            robot: Robot {
                command: &self.robot,
                variables: &self.variables,
                pythonpath: texts(&self.python_paths),
                extra_args: &self.extra_args,
                working_dir: self.working_dir.as_deref().map(text).unwrap_or_default(),
            },
            environments: Environments {
                auto_detect: self.environments.auto_detect,
                search_paths: texts(&self.environments.search_paths),
                include: &self.environments.include,
                default: &self.environments.default,
            },
            history: History {
                dir: text(&self.output_dir),
                keep: self.history_keep,
            },
        };
        let mut out = String::new();
        if let Some(python) = &self.python {
            out.push_str(&format!(
                "# --python {python:?} runs `-m robot` with this interpreter (command line only)\n"
            ));
        }
        out.push_str(&toml::to_string(&effective).unwrap_or_default());
        for (name, section) in &self.frontends {
            let section = toml::Table::from_iter([(name.clone(), section.clone().into())]);
            out.push('\n');
            out.push_str(&toml::to_string(&section).unwrap_or_default());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::DEFAULT_FILE;

    #[test]
    fn the_include_comment_says_the_order_is_fixed() {
        // `environments::discover` searches the sources in one fixed order,
        // whatever order `include` lists them in.
        let lines: Vec<&str> = DEFAULT_FILE.lines().collect();
        let include = lines
            .iter()
            .position(|line| line.starts_with("include ="))
            .unwrap();
        let comment = lines[include - 1];
        assert!(comment.contains("fixed order"), "{comment}");
        assert!(!comment.contains("display order"), "{comment}");
    }
}
