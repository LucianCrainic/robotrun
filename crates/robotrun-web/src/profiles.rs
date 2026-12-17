//! Test-suite profiles: a named suite folder and the Python that runs it.
//!
//! Same file and format as the GPUI front-end
//! (`<config_home>/robotrun/gui-profiles.toml`), so both list the same suites:
//!
//! ```toml
//! last = "API"
//!
//! [[profile]]
//! name = "API"
//! root = "/work/api-tests"
//! python = "/work/api-tests/.venv/bin/python"   # omitted: auto-detect
//! ```
use anyhow::{Context as _, Result, bail};
use robotrun_core::{
    config::EnvironmentsConfig,
    dirs::Dirs,
    environments::{self, DiscoveryInput, EnvSource},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    pub root: PathBuf,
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

    pub fn opens(&self, root: &Path) -> bool {
        let canonical = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        canonical(&self.root) == canonical(root)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profiles {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
    #[serde(default, rename = "profile")]
    pub profiles: Vec<Profile>,
}

impl Profiles {
    fn path(dirs: &Dirs) -> Result<PathBuf> {
        let path = dirs.config_home.join("robotrun").join("gui-profiles.toml");
        if !Dirs::known(&path) {
            bail!("No home directory is known: test suites cannot be saved");
        }
        Ok(path)
    }

    /// A missing file is no profiles; an unreadable one is an error (and is
    /// left as it is).
    pub fn load(dirs: &Dirs) -> Result<Self> {
        let path = Self::path(dirs)?;
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                toml::from_str(&text).with_context(|| format!("Cannot read {}", path.display()))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).with_context(|| format!("Cannot read {}", path.display())),
        }
    }

    /// Write through a temporary file, so a crash never leaves half a file.
    pub fn save(&self, dirs: &Dirs) -> Result<()> {
        let path = Self::path(dirs)?;
        let dir = path.parent().context("profiles path has no directory")?;
        std::fs::create_dir_all(dir).with_context(|| format!("Cannot create {}", dir.display()))?;
        let text = toml::to_string_pretty(self).context("Cannot encode the profiles")?;
        let temp = path.with_extension("toml.tmp");
        std::fs::write(&temp, text).with_context(|| format!("Cannot write {}", temp.display()))?;
        std::fs::rename(&temp, &path).with_context(|| format!("Cannot write {}", path.display()))
    }

    /// Add `profile`, or replace the one called `editing`. Names are unique
    /// (ignoring case and surrounding spaces); `last` follows a rename.
    pub fn upsert(&mut self, editing: Option<&str>, mut profile: Profile) -> Result<()> {
        profile.name = profile.name.trim().to_string();
        if let Some(problem) = profile.problem() {
            bail!(problem);
        }
        let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
        let clash = self.profiles.iter().any(|existing| {
            same(&existing.name, &profile.name) && editing.is_none_or(|e| !same(&existing.name, e))
        });
        if clash {
            bail!("A test suite called {:?} exists", profile.name);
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

    /// Remember the profile that opens `root` as the last one opened.
    pub fn touch(&mut self, root: &Path) {
        if let Some(profile) = self.profiles.iter().find(|p| p.opens(root)) {
            self.last = Some(profile.name.clone());
        }
    }

    pub fn view(&self, open_root: &Path) -> Value {
        json!({
            "last": self.last,
            "list": self.profiles.iter().map(|profile| json!({
                "name": profile.name,
                "root": profile.root.display().to_string(),
                "python": profile.python.as_ref().map(|p| p.display().to_string()),
                "pythonLabel": profile.python.as_deref().map(interpreter_label),
                "problem": profile.problem(),
                "open": profile.opens(open_root),
            })).collect::<Vec<_>>(),
        })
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

/// A short label: the environment's folder (`.venv/bin/python` → `.venv`),
/// else the file name.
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

fn source_label(source: EnvSource) -> &'static str {
    match source {
        EnvSource::Project => "in the project",
        EnvSource::Active => "active shell",
        EnvSource::Virtualenvwrapper => "virtualenvwrapper",
        EnvSource::Pyenv => "pyenv",
        EnvSource::Poetry => "Poetry",
        EnvSource::Pipenv => "Pipenv",
        EnvSource::Conda => "conda",
        EnvSource::Hatch => "Hatch",
        EnvSource::Configured => "search path",
    }
}

/// Environments found for a suite folder (blocking: walks the filesystem),
/// for the profile editor's Python choices. Not probed.
pub fn environments_for(root: &Path, config: &EnvironmentsConfig) -> Vec<Value> {
    let mut config = config.clone();
    config.auto_detect = true;
    let project = if root.is_file() {
        root.parent().unwrap_or(root)
    } else {
        root
    };
    let input = DiscoveryInput::from_env(project, &config, &Dirs::from_env());
    environments::discover(&input)
        .into_iter()
        .map(|env| {
            json!({
                "name": env.name,
                "source": source_label(env.source),
                "interpreter": env.interpreter.display().to_string(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_last_follows_a_rename() {
        let dir = tempfile::tempdir().unwrap();
        let profile = |name: &str| Profile {
            name: name.into(),
            root: dir.path().to_path_buf(),
            python: None,
        };
        let mut all = Profiles::default();
        all.upsert(None, profile("API")).unwrap();
        assert!(all.upsert(None, profile(" api ")).is_err());
        all.touch(dir.path());
        assert_eq!(all.last.as_deref(), Some("API"));
        all.upsert(Some("API"), profile("Web")).unwrap();
        assert_eq!(all.last.as_deref(), Some("Web"));
        all.remove("Web");
        assert!(all.profiles.is_empty() && all.last.is_none());
    }

    #[test]
    fn the_file_format_matches_the_gpui_front_end() {
        let text = "last = \"API\"\n\n[[profile]]\nname = \"API\"\nroot = \"/work/api\"\npython = \"/work/api/.venv/bin/python\"\n";
        let all: Profiles = toml::from_str(text).unwrap();
        assert_eq!(
            all.profiles[0].python.as_deref(),
            Some(Path::new("/work/api/.venv/bin/python"))
        );
        assert_eq!(toml::to_string_pretty(&all).unwrap(), text);
    }
}
