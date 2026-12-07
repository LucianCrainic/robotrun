//! Test-suite profiles: a named suite folder and the Python environment that
//! runs it, so the window can switch between projects. They live in
//! `<config_home>/robotrun/gui-profiles.toml`, written only by the GUI:
//!
//! ```toml
//! last = "API"
//!
//! [[profile]]
//! name = "API"
//! root = "/work/api-tests"
//! python = "/work/api-tests/.venv/bin/python"   # omitted: auto-detect
//! ```
use anyhow::{Context as _, Result};
use robotrun_core::{dirs::Dirs, environments};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One test suite the window can open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    /// The suite folder (or a single suite file) discovery starts from.
    pub root: PathBuf,
    /// The interpreter runs use (`python -m robot`); `None` lets
    /// `[environments]` discovery pick one, as without a profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub python: Option<PathBuf>,
}

impl Profile {
    /// Why this profile cannot be opened, if it cannot.
    pub fn problem(&self) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("Give the test suite a name".into());
        }
        if !self.root.exists() {
            return Some(format!("{} does not exist", self.root.display()));
        }
        match &self.python {
            Some(python) if !python.is_file() => {
                Some(format!("No Python interpreter at {}", python.display()))
            }
            _ => None,
        }
    }

    /// Whether this profile names `root` (both canonicalized when possible).
    pub fn opens(&self, root: &Path) -> bool {
        let canonical = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        canonical(&self.root) == canonical(root)
    }
}

/// Every saved profile and the one opened last.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profiles {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
    #[serde(default, rename = "profile")]
    pub profiles: Vec<Profile>,
}

impl Profiles {
    /// `<config_home>/robotrun/gui-profiles.toml`; `None` without a known home.
    pub fn path(dirs: &Dirs) -> Option<PathBuf> {
        let path = dirs.config_home.join("robotrun").join("gui-profiles.toml");
        Dirs::known(&path).then_some(path)
    }

    /// The saved profiles; a missing file is no profiles, an unreadable one
    /// is no profiles plus the reason (the file is left as it is).
    pub fn load(path: &Path) -> (Self, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => match toml::from_str(&text) {
                Ok(profiles) => (profiles, None),
                Err(error) => (
                    Self::default(),
                    Some(format!("Ignoring {}: {}", path.display(), error.message())),
                ),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (Self::default(), None),
            Err(error) => (
                Self::default(),
                Some(format!("Cannot read {}: {error}", path.display())),
            ),
        }
    }

    /// Write through a temporary file, so a crash never leaves half a file.
    pub fn save(&self, path: &Path) -> Result<()> {
        let dir = path.parent().context("profiles path has no directory")?;
        std::fs::create_dir_all(dir).with_context(|| format!("Cannot create {}", dir.display()))?;
        let text = toml::to_string_pretty(self).context("Cannot encode the profiles")?;
        let temp = path.with_extension("toml.tmp");
        std::fs::write(&temp, text).with_context(|| format!("Cannot write {}", temp.display()))?;
        std::fs::rename(&temp, path).with_context(|| format!("Cannot write {}", path.display()))
    }

    pub fn get(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|profile| profile.name == name)
    }

    /// The profile that opens `root`, preferring the one opened last.
    pub fn for_root(&self, root: &Path) -> Option<&Profile> {
        let last = self.last.as_deref().and_then(|name| self.get(name));
        last.filter(|profile| profile.opens(root))
            .or_else(|| self.profiles.iter().find(|profile| profile.opens(root)))
    }

    /// Add `profile`, or replace the one called `editing`. Names are unique
    /// (ignoring case and surrounding spaces); `last` follows a rename.
    pub fn upsert(&mut self, editing: Option<&str>, mut profile: Profile) -> Result<(), String> {
        profile.name = profile.name.trim().to_string();
        let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
        let clash = self.profiles.iter().any(|existing| {
            same(&existing.name, &profile.name) && editing.is_none_or(|e| !same(&existing.name, e))
        });
        if clash {
            return Err(format!("A test suite called {:?} exists", profile.name));
        }
        match editing.and_then(|name| self.profiles.iter().position(|p| p.name == name)) {
            Some(at) => {
                if self.last.as_deref() == Some(self.profiles[at].name.as_str()) {
                    self.last = Some(profile.name.clone());
                }
                self.profiles[at] = profile;
            }
            None => self.profiles.push(profile),
        }
        Ok(())
    }

    pub fn remove(&mut self, name: &str) {
        self.profiles.retain(|profile| profile.name != name);
        if self.last.as_deref() == Some(name) {
            self.last = None;
        }
    }
}

/// The interpreter for what the user picked: a Python executable as it is,
/// a virtual environment's folder as its `bin/python` (`Scripts\python.exe`).
pub fn interpreter_for(picked: &Path) -> PathBuf {
    if picked.is_dir() {
        environments::interpreter(picked)
    } else {
        picked.to_path_buf()
    }
}

/// A short label for an interpreter: its environment's folder name
/// (`.venv/bin/python` → `.venv`), else the file name (`/usr/bin/python3`).
pub fn interpreter_label(python: &Path) -> String {
    let env_root = python
        .parent()
        .filter(|bin| {
            matches!(
                bin.file_name().and_then(|n| n.to_str()),
                Some("bin" | "Scripts")
            )
        })
        .and_then(Path::parent)
        .filter(|root| root.join("pyvenv.cfg").is_file() || root.join("conda-meta").is_dir());
    env_root
        .or(Some(python))
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| python.display().to_string())
}

/// A name for a new profile of `root`: its folder name.
pub fn default_name(root: &Path) -> String {
    root.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| root.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str, root: &Path) -> Profile {
        Profile {
            name: name.into(),
            root: root.to_path_buf(),
            python: None,
        }
    }

    #[test]
    fn profiles_round_trip_and_tolerate_a_missing_or_broken_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("robotrun").join("gui-profiles.toml");
        assert_eq!(Profiles::load(&path), (Profiles::default(), None));

        let mut profiles = Profiles::default();
        profiles.upsert(None, profile("API", dir.path())).unwrap();
        profiles.profiles[0].python = Some(dir.path().join(".venv/bin/python"));
        profiles.last = Some("API".into());
        profiles.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[[profile]]"), "{text}");
        assert_eq!(Profiles::load(&path), (profiles, None));

        std::fs::write(&path, "profile = 3").unwrap();
        let (loaded, warning) = Profiles::load(&path);
        assert_eq!(loaded, Profiles::default());
        assert!(warning.unwrap().starts_with("Ignoring"));
    }

    #[test]
    fn names_are_unique_and_renames_carry_last() {
        let dir = tempfile::tempdir().unwrap();
        let mut profiles = Profiles::default();
        profiles.upsert(None, profile(" API ", dir.path())).unwrap();
        assert_eq!(profiles.profiles[0].name, "API");
        assert!(profiles.upsert(None, profile("api", dir.path())).is_err());
        // Editing a profile may keep its own name.
        profiles
            .upsert(Some("API"), profile("API", dir.path()))
            .unwrap();
        profiles.last = Some("API".into());
        profiles
            .upsert(Some("API"), profile("Web", dir.path()))
            .unwrap();
        assert_eq!(profiles.last.as_deref(), Some("Web"));
        assert_eq!(profiles.profiles.len(), 1);
        assert_eq!(profiles.for_root(dir.path()).unwrap().name, "Web");
        profiles.remove("Web");
        assert!(profiles.profiles.is_empty() && profiles.last.is_none());
    }

    #[test]
    fn problems_and_interpreters() {
        let dir = tempfile::tempdir().unwrap();
        assert!(profile(" ", dir.path()).problem().is_some());
        assert!(
            profile("x", &dir.path().join("missing"))
                .problem()
                .is_some()
        );
        let mut ok = profile("x", dir.path());
        assert_eq!(ok.problem(), None);
        ok.python = Some(dir.path().join("python"));
        assert!(ok.problem().unwrap().contains("No Python"));

        let venv = dir.path().join(".venv");
        std::fs::create_dir(&venv).unwrap();
        std::fs::write(venv.join("pyvenv.cfg"), "").unwrap();
        assert_eq!(interpreter_for(&venv), environments::interpreter(&venv));
        let file = dir.path().join("python3");
        std::fs::write(&file, "").unwrap();
        assert_eq!(interpreter_for(&file), file);
        assert_eq!(
            interpreter_label(&environments::interpreter(&venv)),
            ".venv"
        );
        assert_eq!(interpreter_label(Path::new("/usr/bin/python3")), "python3");
        assert_eq!(default_name(&venv), ".venv");
    }
}
