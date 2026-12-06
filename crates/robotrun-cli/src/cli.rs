use clap::{Parser, builder::PossibleValuesParser, builder::TypedValueParser};
use robotrun_core::config::{Accent, ConfigOverrides, IconStyle};
use std::path::PathBuf;

/// Robot Framework test explorer and interactive runner.
#[derive(Debug, Parser)]
#[command(version, about)]
pub struct Cli {
    /// Project directory or suite; defaults to the current directory.
    #[arg(default_value = ".")]
    pub path: PathBuf,
    /// Configuration file (default: $XDG_CONFIG_HOME/robotrun/config.toml, else ~/.config/robotrun/config.toml).
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// Write the commented default configuration to the configuration file, then exit.
    #[arg(long, conflicts_with_all = ["print_config", "list"])]
    pub init_config: bool,
    /// With --init-config: overwrite an existing configuration file.
    #[arg(long, requires = "init_config")]
    pub force: bool,
    /// Print the configuration file's path and the effective configuration, then exit.
    #[arg(long, conflicts_with = "list")]
    pub print_config: bool,
    /// Robot Framework executable (default: robot).
    #[arg(long, conflicts_with = "python")]
    pub robot: Option<String>,
    /// Invoke this Python executable with -m robot instead.
    #[arg(long)]
    pub python: Option<String>,
    #[arg(long)]
    pub working_dir: Option<PathBuf>,
    /// Where runs are kept (replaces history.dir).
    #[arg(long)]
    pub output_dir: Option<PathBuf>,
    #[arg(long = "pythonpath")]
    pub python_paths: Vec<PathBuf>,
    #[arg(long = "variable", short = 'v')]
    pub variables: Vec<String>,
    /// Additional safe Robot option; repeat for each argument, e.g. --robot-arg=--splitlog.
    #[arg(long = "robot-arg", allow_hyphen_values = true)]
    pub extra_args: Vec<String>,
    /// Include paths excluded by .gitignore (built-in artifact/environment exclusions remain).
    #[arg(long)]
    pub no_gitignore: bool,
    /// Print discovered test identities, source locations and warnings without opening a TUI.
    #[arg(long)]
    pub list: bool,
    /// Boolean tag expression (AND, OR, NOT and parentheses).
    #[arg(long, default_value = "")]
    pub tags: String,
    /// Explorer glyphs: unicode (default) or nerd (requires a Nerd Font).
    #[arg(long, value_parser = PossibleValuesParser::new(IconStyle::VARIANTS)
        .map(|value| value.parse::<IconStyle>().unwrap()))]
    pub icons: Option<IconStyle>,
    /// Focus/cursor color from the terminal palette (default: terminal foreground).
    #[arg(long, value_parser = PossibleValuesParser::new(Accent::VARIANTS)
        .map(|value| value.parse::<Accent>().unwrap()))]
    pub accent: Option<Accent>,
    /// Substring search across test names.
    #[arg(long, default_value = "")]
    pub search: String,
}
impl Cli {
    /// The flags that override the core sections of the configuration file;
    /// `--icons`/`--accent` override `[tui]` (`TuiConfig::load`).
    pub fn overrides(&self) -> ConfigOverrides {
        ConfigOverrides {
            robot: self.robot.clone(),
            python: self.python.clone(),
            working_dir: self.working_dir.clone(),
            output_dir: self.output_dir.clone(),
            python_paths: self.python_paths.clone(),
            variables: self.variables.clone(),
            extra_args: self.extra_args.clone(),
        }
    }
}
