//! The browser's preferences (themes, custom themes, pane layout…), kept in
//! `<config_home>/robotrun/web-settings.json`.
//!
//! The server stores them rather than the browser's `localStorage` because
//! the desktop app serves on a new port each launch, and `localStorage`
//! belongs to an origin (port included): it would forget everything. The
//! document is the UI's own; the server only checks it is a JSON object of a
//! sane size and writes it atomically.
use anyhow::{Context as _, Result, bail};
use robotrun_core::dirs::Dirs;
use serde_json::Value;
use std::path::PathBuf;

/// Custom themes are a few KiB each; this leaves room for hundreds.
pub const MAX_BYTES: usize = 512 * 1024;

fn path(dirs: &Dirs) -> Result<PathBuf> {
    let path = dirs.config_home.join("robotrun").join("web-settings.json");
    if !Dirs::known(&path) {
        bail!("No home directory is known: settings cannot be saved");
    }
    Ok(path)
}

/// A missing file is no settings (`null`); an unreadable one is an error and
/// is left as it is.
pub fn load(dirs: &Dirs) -> Result<Value> {
    let path = path(dirs)?;
    match std::fs::read(&path) {
        Ok(bytes) => {
            if bytes.len() > MAX_BYTES {
                bail!("{} is larger than {} KiB", path.display(), MAX_BYTES / 1024);
            }
            let value: Value = serde_json::from_slice(&bytes)
                .with_context(|| format!("Cannot read {}", path.display()))?;
            if !value.is_object() {
                bail!("{} does not hold a JSON object", path.display());
            }
            Ok(value)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
        Err(error) => Err(error).with_context(|| format!("Cannot read {}", path.display())),
    }
}

/// Write through a temporary file, so a crash never leaves half a file.
pub fn save(dirs: &Dirs, settings: &Value) -> Result<()> {
    if !settings.is_object() {
        bail!("Settings must be a JSON object");
    }
    let text = serde_json::to_string_pretty(settings).context("Cannot encode the settings")?;
    if text.len() > MAX_BYTES {
        bail!("Settings are larger than {} KiB", MAX_BYTES / 1024);
    }
    let path = path(dirs)?;
    let dir = path.parent().context("settings path has no directory")?;
    std::fs::create_dir_all(dir).with_context(|| format!("Cannot create {}", dir.display()))?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, text).with_context(|| format!("Cannot write {}", temp.display()))?;
    std::fs::rename(&temp, &path).with_context(|| format!("Cannot write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn dirs(root: &std::path::Path) -> Dirs {
        Dirs {
            home: root.to_path_buf(),
            config_home: root.join("config"),
            state_home: root.join("state"),
        }
    }

    #[test]
    fn settings_round_trip_and_start_empty() {
        let temp = tempfile::tempdir().unwrap();
        let dirs = dirs(temp.path());
        assert_eq!(load(&dirs).unwrap(), Value::Null);
        let settings =
            json!({ "themes": { "dark": "gruvbox-dark" }, "layout": { "failures": "left" } });
        save(&dirs, &settings).unwrap();
        assert_eq!(load(&dirs).unwrap(), settings);
    }

    #[test]
    fn only_objects_of_a_sane_size_are_saved() {
        let temp = tempfile::tempdir().unwrap();
        let dirs = dirs(temp.path());
        assert!(save(&dirs, &json!([1, 2])).is_err());
        let huge = json!({ "x": "a".repeat(MAX_BYTES) });
        assert!(save(&dirs, &huge).is_err());
        assert_eq!(load(&dirs).unwrap(), Value::Null);
    }
}
