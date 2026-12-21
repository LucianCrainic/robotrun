//! The TUI's own `[tui]` section (ADR 0002 D2, §4) and the configuration
//! commands `--init-config` and `--print-config`.
use anyhow::{Context, Result, anyhow};
use robotrun_core::{
    config::{Accent, Config, DEFAULT_FILE, IconStyle},
    tree::{SortBy, TreeSort},
};
use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use std::{ops::RangeInclusive, path::Path};

/// How the explorer and the detail pane share the screen.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    /// Side by side.
    #[default]
    Split,
    /// One above the other.
    Stacked,
    /// The explorer alone.
    Explorer,
    /// The detail pane alone.
    Detail,
}

/// What the TUI does when a run finishes (`tui.notify`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Notify {
    /// Nothing.
    #[default]
    Off,
    /// The terminal bell (`BEL`).
    Bell,
    /// A desktop notification through OSC 9 (`ESC ] 9 ; text BEL`).
    Osc,
}

/// `[tui]`: every key has a default; unknown keys are errors.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields, expecting = "a table")]
pub struct TuiConfig {
    pub icons: IconStyle,
    pub accent: Accent,
    /// The layout when a project has none saved yet.
    pub layout: Layout,
    /// Explorer width (split) or height (stacked) in percent, within `SPLIT_RANGE`.
    #[serde(deserialize_with = "split_percent")]
    pub split: u16,
    pub show_durations: bool,
    /// Durations at or above it use the normal foreground.
    #[serde(deserialize_with = "seconds")]
    pub slow_test_secs: f64,
    pub syntax_highlighting: bool,
    /// The cursor follows the running test until the user moves it.
    pub follow_running: bool,
    /// Clicks and the wheel (mouse capture; terminal text selection then
    /// needs Shift, or Option in iTerm2).
    pub mouse: bool,
    pub notify: Notify,
    /// The explorer's order of directories and suite files (tests keep their
    /// source order): `natural`, `lexical` or `modified`.
    pub sort: SortBy,
    pub sort_descending: bool,
    /// Directories before suite files, whatever the sort.
    pub directories_first: bool,
    /// The palette to draw with; empty, the terminal's own.
    #[serde(skip_serializing_if = "Colors::is_empty")]
    pub colors: Colors,
}

/// `[tui.colors]`, laid out as Alacritty's `[colors]`: RobotRun draws with the
/// terminal's palette, and a color set here replaces that slot of it. A color
/// left out stays the terminal's own.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields, expecting = "a table")]
pub struct Colors {
    #[serde(skip_serializing_if = "Primary::is_empty")]
    pub primary: Primary,
    /// ANSI colors 0 to 7.
    #[serde(skip_serializing_if = "Ansi::is_empty")]
    pub normal: Ansi,
    /// ANSI colors 8 to 15: `bright.black` is the muted text and borders.
    #[serde(skip_serializing_if = "Ansi::is_empty")]
    pub bright: Ansi,
}

/// `[tui.colors.primary]`: the default text and background.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields, expecting = "a table")]
pub struct Primary {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreground: Option<Rgb>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<Rgb>,
}

/// Eight ANSI colors, `[tui.colors.normal]` or `[tui.colors.bright]`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields, expecting = "a table")]
pub struct Ansi {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub black: Option<Rgb>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub red: Option<Rgb>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub green: Option<Rgb>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub yellow: Option<Rgb>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blue: Option<Rgb>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub magenta: Option<Rgb>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cyan: Option<Rgb>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub white: Option<Rgb>,
}

impl Colors {
    pub fn is_empty(&self) -> bool {
        self.primary.is_empty() && self.normal.is_empty() && self.bright.is_empty()
    }
}
impl Primary {
    pub fn is_empty(&self) -> bool {
        self.foreground.is_none() && self.background.is_none()
    }
}
impl Ansi {
    /// In ANSI order: black, red, green, yellow, blue, magenta, cyan, white.
    pub fn slots(&self) -> [Option<Rgb>; 8] {
        [
            self.black,
            self.red,
            self.green,
            self.yellow,
            self.blue,
            self.magenta,
            self.cyan,
            self.white,
        ]
    }
    pub fn is_empty(&self) -> bool {
        self.slots().iter().all(Option::is_none)
    }
}

/// A 24-bit color, written `"#rrggbb"` or `"0xrrggbb"` as in Alacritty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl std::str::FromStr for Rgb {
    type Err = String;
    fn from_str(text: &str) -> Result<Self, String> {
        let hex = (text.strip_prefix('#'))
            .or_else(|| text.strip_prefix("0x"))
            .filter(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| {
                format!("expected a color as \"#rrggbb\" or \"0xrrggbb\", not {text:?}")
            })?;
        let byte = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).expect("hex digits");
        Ok(Self(byte(0), byte(2), byte(4)))
    }
}
impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(D::Error::custom)
    }
}
impl Serialize for Rgb {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let Self(r, g, b) = self;
        serializer.serialize_str(&format!("#{r:02x}{g:02x}{b:02x}"))
    }
}

impl Default for TuiConfig {
    fn default() -> Self {
        Self {
            icons: IconStyle::default(),
            accent: Accent::default(),
            layout: Layout::default(),
            split: 42,
            show_durations: true,
            slow_test_secs: 1.0,
            syntax_highlighting: true,
            follow_running: true,
            mouse: false,
            notify: Notify::Off,
            sort: TreeSort::default().by,
            sort_descending: TreeSort::default().descending,
            directories_first: TreeSort::default().directories_first,
            colors: Colors::default(),
        }
    }
}

fn split_percent<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
    let value = i64::deserialize(deserializer)?;
    u16::try_from(value)
        .ok()
        .filter(|split| TuiConfig::SPLIT_RANGE.contains(split))
        .ok_or_else(|| {
            let (low, high) = TuiConfig::SPLIT_RANGE.into_inner();
            D::Error::custom(format!(
                "split must be {low} to {high} (percent), not {value}"
            ))
        })
}

fn seconds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let value = f64::deserialize(deserializer)?;
    if value.is_finite() && value >= 0.0 {
        Ok(value)
    } else {
        Err(D::Error::custom(format!(
            "expected a number of seconds of 0 or more, not {value}"
        )))
    }
}

impl TuiConfig {
    /// The accepted `split` percentages.
    pub const SPLIT_RANGE: RangeInclusive<u16> = 25..=75;

    /// `[tui]` of `config`, then the `--icons`/`--accent` overrides. Errors name
    /// the file, line and key, like core's.
    pub fn load(config: &Config, icons: Option<IconStyle>, accent: Option<Accent>) -> Result<Self> {
        let mut tui = Self::from_config(config)?;
        if let Some(icons) = icons {
            tui.icons = icons;
        }
        if let Some(accent) = accent {
            tui.accent = accent;
        }
        Ok(tui)
    }

    /// `[tui]` deserialized from the file's original text (so errors carry
    /// lines), else from the raw table, else the defaults.
    pub fn from_config(config: &Config) -> Result<Self> {
        // Other sections belong to core, which has validated them.
        #[derive(Deserialize)]
        struct File {
            #[serde(default)]
            tui: TuiConfig,
        }
        if let Some(file) = &config.file {
            return toml::from_str::<File>(&file.text)
                .map(|parsed| parsed.tui)
                .map_err(|error| file.error(&error));
        }
        match config.frontends.get("tui") {
            Some(table) => Self::deserialize(table.clone())
                .map_err(|error| anyhow!("Invalid configuration [tui]: {}", error.message())),
            None => Ok(Self::default()),
        }
    }

    /// The explorer's order.
    pub fn tree_sort(&self) -> TreeSort {
        TreeSort {
            by: self.sort,
            descending: self.sort_descending,
            directories_first: self.directories_first,
        }
    }

    /// The effective section as a TOML table (`--print-config`).
    pub fn table(&self) -> toml::Table {
        toml::Table::try_from(self).unwrap_or_default()
    }
}

/// `--init-config [--force]`: write `DEFAULT_FILE` to `path`, creating its
/// directories; an existing file is kept unless `force`.
pub fn init_config(path: &Path, force: bool) -> Result<()> {
    if !force && (path.exists() || path.is_symlink()) {
        anyhow::bail!(
            "{} already exists; pass --force to overwrite it",
            path.display()
        );
    }
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("Cannot create {}", parent.display()))?;
    }
    std::fs::write(path, DEFAULT_FILE).with_context(|| format!("Cannot write {}", path.display()))
}

/// `--print-config`: `# <file>` (or `# built-in defaults`), then the effective
/// core sections and front-end sections, `[tui]` with the CLI overrides.
pub fn print_config(config: &Config, tui: &TuiConfig, path: &Path) -> String {
    let source = match &config.file {
        Some(file) => file.path.display().to_string(),
        None => format!("built-in defaults ({} does not exist)", path.display()),
    };
    let mut effective = config.clone();
    effective.frontends.insert("tui".into(), tui.table());
    format!("# {source}\n{}", effective.print_effective())
}
