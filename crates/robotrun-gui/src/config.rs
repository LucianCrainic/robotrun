//! The GUI's own `[gui]` section of the configuration file (ADR 0002 D2):
//! `theme` and `accent`. Every key has a default; unknown keys are errors.
use crate::theme::ThemePreference;
use anyhow::{Result, anyhow};
use robotrun_core::config::{Accent, Config};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields, expecting = "a table")]
pub struct GuiConfig {
    pub theme: ThemePreference,
    pub accent: Accent,
}

impl GuiConfig {
    /// `[gui]` from the file's original text (so errors carry lines), else
    /// from the raw table, else the defaults.
    pub fn from_config(config: &Config) -> Result<Self> {
        #[derive(Deserialize)]
        struct File {
            #[serde(default)]
            gui: GuiConfig,
        }
        if let Some(file) = &config.file {
            return toml::from_str::<File>(&file.text)
                .map(|parsed| parsed.gui)
                .map_err(|error| file.error(&error));
        }
        match config.frontends.get("gui") {
            Some(table) => Self::deserialize(table.clone())
                .map_err(|error| anyhow!("Invalid configuration [gui]: {}", error.message())),
            None => Ok(Self::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_table(text: &str) -> Config {
        let mut config = Config::default();
        config
            .frontends
            .insert("gui".into(), toml::from_str(text).unwrap());
        config
    }

    #[test]
    fn gui_section_reads_theme_and_accent_with_defaults() {
        assert_eq!(
            GuiConfig::from_config(&Config::default()).unwrap(),
            GuiConfig::default()
        );
        let gui =
            GuiConfig::from_config(&with_table("theme = \"dark\"\naccent = \"cyan\"")).unwrap();
        assert_eq!(gui.theme, ThemePreference::Dark);
        assert_eq!(gui.accent, Accent::Cyan);
        assert!(GuiConfig::from_config(&with_table("theme = \"sepia\"")).is_err());
        assert!(GuiConfig::from_config(&with_table("colour = 1")).is_err());
    }
}
