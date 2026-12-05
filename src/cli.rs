use clap::Parser;
use std::path::PathBuf;

/// Robot Framework test explorer and interactive runner.
#[derive(Debug, Parser)]
#[command(version, about)]
pub struct Cli {
    /// Project directory or suite; defaults to the current directory.
    #[arg(default_value = ".")]
    pub path: PathBuf,
    /// TOML configuration (default: robotrun.toml in the opened project).
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// Robot Framework executable (default: robot).
    #[arg(long, conflicts_with = "python")]
    pub robot: Option<String>,
    /// Invoke this Python executable with -m robot instead.
    #[arg(long)]
    pub python: Option<String>,
    #[arg(long)]
    pub working_dir: Option<PathBuf>,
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
    #[arg(long, value_enum)]
    pub icons: Option<crate::config::IconStyle>,
    /// Focus/cursor color from the terminal palette (default: terminal foreground).
    #[arg(long, value_enum)]
    pub accent: Option<crate::config::Accent>,
    /// Substring search across test names.
    #[arg(long, default_value = "")]
    pub search: String,
}
