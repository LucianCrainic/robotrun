//! Python environments: pure discovery, probing for Robot Framework, and the
//! environment a run uses (ADR 0002 D4).
use crate::{
    config::EnvironmentsConfig,
    dirs::{Dirs, expand_tilde},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};

/// Where an environment was found, in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EnvSource {
    Project,
    Active,
    Virtualenvwrapper,
    Pyenv,
    Poetry,
    Pipenv,
    Conda,
    Hatch,
    /// `environments.search_paths`.
    Configured,
}

/// What probing an interpreter found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Probe {
    Pending,
    /// `robot` is `None` when `import robot` failed.
    Ready {
        python: String,
        robot: Option<String>,
    },
    Failed(String),
}

/// A discovered Python environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Environment {
    pub name: String,
    pub source: EnvSource,
    pub root: PathBuf,
    pub interpreter: PathBuf,
    pub probe: Probe,
}

/// Everything discovery reads besides the filesystem, so tests can fake it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveryInput {
    pub project: PathBuf,
    pub home: PathBuf,
    /// `VIRTUAL_ENV`, `CONDA_PREFIX`, `WORKON_HOME`, `PYENV_ROOT` when set.
    pub vars: BTreeMap<String, String>,
    /// Tilde-expanded `environments.search_paths`.
    pub search_paths: Vec<PathBuf>,
    pub include: Vec<EnvSource>,
}

/// Why the active environment was chosen (ADR 0002 D4, highest precedence first).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvReason {
    Cli,
    Remembered,
    Default,
    Project,
    Active,
    Path,
    Picked,
}

/// What a run uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActiveEnvironment {
    /// Waiting for project-local probes; a run uses the next fallback.
    Resolving,
    /// Looked up in `Session::environments()`.
    Environment {
        interpreter: PathBuf,
        reason: EnvReason,
    },
    /// `--robot`/`--python` or `robot.command` on `PATH`; `python` runs `program -m robot`.
    Command {
        program: String,
        python: bool,
        reason: EnvReason,
    },
}

/// The environment variables discovery reads.
const VARS: [&str; 4] = ["VIRTUAL_ENV", "CONDA_PREFIX", "WORKON_HOME", "PYENV_ROOT"];

impl DiscoveryInput {
    /// Read the process environment. Without `auto_detect` only `search_paths`
    /// are searched; non-empty `search_paths` imply the `configured` source.
    pub fn from_env(project: &Path, config: &EnvironmentsConfig, dirs: &Dirs) -> Self {
        let vars = VARS
            .iter()
            .filter_map(|name| {
                let value = std::env::var(name).ok().filter(|value| !value.is_empty())?;
                Some((name.to_string(), value))
            })
            .collect();
        let search_paths: Vec<_> = config
            .search_paths
            .iter()
            .map(|path| expand_tilde(path, &dirs.home))
            .collect();
        let mut include = if config.auto_detect {
            config.include.clone()
        } else {
            vec![]
        };
        if !search_paths.is_empty() && !include.contains(&EnvSource::Configured) {
            include.push(EnvSource::Configured);
        }
        Self {
            project: project.to_path_buf(),
            home: dirs.home.clone(),
            vars,
            search_paths,
            include,
        }
    }
}

/// Probes running at once.
pub const PROBE_PARALLELISM: usize = 8;
/// How long one probe may take.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// Every environment the included sources find, deduplicated by canonical
/// interpreter (the first source wins). Probes are `Pending`.
///
/// Skeleton: finds nothing yet (Phase 1b).
pub fn discover(input: &DiscoveryInput) -> Vec<Environment> {
    let _ = input;
    vec![]
}

/// The interpreter of an environment rooted at `root`.
pub fn interpreter(root: &Path) -> PathBuf {
    if cfg!(windows) {
        root.join("Scripts").join("python.exe")
    } else {
        root.join("bin").join("python")
    }
}

/// Ask `interpreter` for its Python and Robot Framework versions.
///
/// Skeleton: always fails (Phase 1b).
pub async fn probe(interpreter: &Path, timeout: Duration) -> Probe {
    let _ = (interpreter, timeout);
    Probe::Failed("not implemented".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpreters_live_in_the_platform_scripts_directory() {
        let root = Path::new("venv");
        let expected = if cfg!(windows) {
            root.join("Scripts").join("python.exe")
        } else {
            root.join("bin").join("python")
        };
        assert_eq!(interpreter(root), expected);
    }

    #[test]
    fn discovery_input_expands_search_paths_and_implies_configured() {
        let dirs = Dirs {
            home: PathBuf::from("/home/me"),
            config_home: PathBuf::from("/home/me/.config"),
            state_home: PathBuf::from("/home/me/.local/state"),
        };
        let config = EnvironmentsConfig {
            search_paths: vec![PathBuf::from("~/venvs")],
            ..EnvironmentsConfig::default()
        };
        let input = DiscoveryInput::from_env(Path::new("/project"), &config, &dirs);
        assert_eq!(input.project, Path::new("/project"));
        assert_eq!(input.home, dirs.home);
        assert_eq!(input.search_paths, [dirs.home.join("venvs")]);
        assert_eq!(input.include.last(), Some(&EnvSource::Configured));
        assert_eq!(
            input.include[..8],
            EnvironmentsConfig::default().include[..]
        );
        assert!(input.vars.keys().all(|name| VARS.contains(&name.as_str())));

        let manual = EnvironmentsConfig {
            auto_detect: false,
            ..EnvironmentsConfig::default()
        };
        let input = DiscoveryInput::from_env(Path::new("/project"), &manual, &dirs);
        assert!(input.include.is_empty());
    }

    #[test]
    fn sources_serialize_in_lowercase() {
        #[derive(Serialize, Deserialize)]
        struct Wrapper {
            source: EnvSource,
        }
        let text = toml::to_string(&Wrapper {
            source: EnvSource::Virtualenvwrapper,
        })
        .unwrap();
        assert_eq!(text.trim(), r#"source = "virtualenvwrapper""#);
        let back: Wrapper = toml::from_str(r#"source = "configured""#).unwrap();
        assert_eq!(back.source, EnvSource::Configured);
    }
}
