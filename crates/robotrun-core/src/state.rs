//! Per-project state: remembered choices and view state, not configuration
//! (ADR 0002 D3). `Session` holds it as plain data; the engine writes it.
use crate::dirs::Dirs;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// What robotrun remembers about one project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectState {
    pub version: u32,
    /// The remembered interpreter, or `ROBOT_COMMAND` for `robot.command`
    /// on `PATH` picked explicitly.
    pub environment: Option<PathBuf>,
    pub results_reset: bool,
    /// Collapsed tree keys (the default is "all expanded").
    pub collapsed: Vec<String>,
    /// How many times a run's failures are rerun automatically when it
    /// finishes (0: never). Shared by every front-end.
    #[serde(skip_serializing_if = "is_zero")]
    pub rerun_failed: u32,
    /// Where the project's runs are kept, as typed; `None`: `history.dir`.
    /// Shared by every front-end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub results_dir: Option<String>,
    /// Persistent execution overrides (ADR 0003 D2): applied to every run of
    /// the project, by every front-end, until changed or reset.
    #[serde(skip_serializing_if = "crate::overrides::Overrides::is_empty")]
    pub overrides: crate::overrides::Overrides,
    /// One raw table per front-end (`tui`, `gui`).
    pub frontends: BTreeMap<String, toml::Table>,
}

/// `ProjectState::environment` when the picker's `PATH` row was chosen.
///
/// Context: `None` means "nothing remembered", so without a marker an
/// explicit choice of `robot.command` was forgotten and the first-run picker
/// prompted again on every launch of a project with two environments with
/// Robot. Decision: a sentinel in the same field rather than a new key, so
/// format 1 stays as it is; it is a relative path no discovered interpreter
/// (always absolute) can equal, and an older robotrun reading it finds no
/// such environment and falls through to its default resolution.
/// `--python`/`--robot` still win over it.
pub const ROBOT_COMMAND: &str = "robot.command";

impl ProjectState {
    /// The `PATH` row was picked: runs use `robot.command`.
    pub fn robot_command_picked(&self) -> bool {
        self.environment.as_deref() == Some(Path::new(ROBOT_COMMAND))
    }
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// A front-end's own state table, carried by `Command::SetFrontendState`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrontendState(pub toml::Table);
/// TOML tables are not `Eq` (floats); front-end state never holds NaN, and
/// `Command` must stay `Eq`.
impl Eq for FrontendState {}

/// The state file of one project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateStore {
    path: PathBuf,
}

impl StateStore {
    /// `<projects_dir>/<sanitized-name>-<8 hex>.toml`: the hex digits are the upper
    /// 32 bits of the FNV-1a 64 hash of the canonical root's bytes.
    pub fn for_project(dirs: &Dirs, root: &Path) -> Self {
        Self::at(
            dirs.projects_dir()
                .join(format!("{}.toml", project_key(root))),
        )
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The stored state, or the default with a warning when the file is
    /// unreadable or corrupt. A missing file is not a warning. Unknown keys are
    /// ignored, so a newer file is read best-effort.
    pub fn load(&self) -> (ProjectState, Option<String>) {
        let warning = |error: &dyn std::fmt::Display| {
            let warning = format!("{}: {error}", self.path.display());
            (ProjectState::default(), Some(warning))
        };
        match std::fs::read_to_string(&self.path) {
            Ok(text) => match toml::from_str(&text) {
                Ok(state) => (state, None),
                Err(error) => warning(&error.message()),
            },
            Err(error) if error.kind() == ErrorKind::NotFound => (ProjectState::default(), None),
            Err(error) => warning(&error),
        }
    }

    /// Write atomically: a new temporary file in the same directory (parent
    /// directories are created), synced, then renamed over `path`.
    pub fn save(path: &Path, state: &ProjectState) -> Result<()> {
        let state = ProjectState {
            version: state.version.max(STATE_VERSION),
            ..state.clone()
        };
        let text = toml::to_string(&state).context("Cannot encode the project state")?;
        write_atomic(path, text.as_bytes())
            .with_context(|| format!("Cannot write {}", path.display()))
    }
}

/// The state file format `save` writes.
const STATE_VERSION: u32 = 1;

/// A temporary file next to `path` (`create_new`, so never another writer's),
/// written, synced, then renamed over `path`; removed again when a step fails.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    std::fs::create_dir_all(parent)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut attempt = 0u32;
    let (temp, mut file) = loop {
        let temp = parent.join(format!(".{name}.{}-{attempt}.tmp", std::process::id()));
        // Owner-only: overrides can hold secrets (an API token for the tests).
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)
        {
            Ok(file) => break (temp, file),
            Err(error) if error.kind() == ErrorKind::AlreadyExists && attempt < 1000 => {
                attempt += 1;
            }
            Err(error) => return Err(error),
        }
    };
    let result = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| {
            drop(file);
            std::fs::rename(&temp, path)
        });
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// The sanitized directory name of `root`, or `project` when it has none.
/// `<sanitized-name>-<8 hex>` of the project at `root`: the hex digits are the
/// upper 32 bits of the FNV-1a 64 hash of the canonical root's bytes, so two
/// projects with the same directory name get different keys.
pub(crate) fn project_key(root: &Path) -> String {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let hash = fnv1a64(root.as_os_str().as_encoded_bytes());
    format!("{}-{:08x}", project_name(&root), hash >> 32)
}

fn project_name(root: &Path) -> String {
    root.file_name()
        .map(|name| sanitize(&name.to_string_lossy()))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "project".into())
}

/// ASCII alphanumerics, `-`, `_` and `.` are kept; everything else becomes `_`.
fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// 64-bit FNV-1a.
fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs(state_home: &Path) -> Dirs {
        Dirs {
            home: PathBuf::from("/home/me"),
            config_home: PathBuf::from("/home/me/.config"),
            state_home: state_home.to_path_buf(),
        }
    }

    #[test]
    fn fnv1a_matches_the_reference_vectors() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn names_keep_only_portable_characters() {
        assert_eq!(sanitize("my-project_1.0"), "my-project_1.0");
        assert_eq!(sanitize("my project/ü"), "my_project__");
    }

    #[test]
    fn project_state_files_are_named_after_the_canonical_root() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("My Project");
        std::fs::create_dir(&root).unwrap();
        let canonical = root.canonicalize().unwrap();
        let store = StateStore::for_project(&dirs(Path::new("/state")), &root);
        let expected = format!(
            "My_Project-{:08x}.toml",
            fnv1a64(canonical.as_os_str().as_encoded_bytes()) >> 32
        );
        assert_eq!(
            store.path(),
            Path::new("/state")
                .join("robotrun")
                .join("projects")
                .join(expected)
        );
        let name = store.path().file_name().unwrap().to_str().unwrap();
        let hex = &name["My_Project-".len()..name.len() - ".toml".len()];
        assert_eq!(hex.len(), 8);
        assert!(
            hex.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        // The same root through another spelling maps to the same file.
        let again = StateStore::for_project(
            &dirs(Path::new("/state")),
            &root.join("..").join("My Project"),
        );
        assert_eq!(again, store);
        assert_eq!(
            StateStore::at(PathBuf::from("x.toml")).path(),
            Path::new("x.toml")
        );
    }

    #[test]
    fn project_state_reads_partial_files_and_round_trips() {
        let state: ProjectState = toml::from_str("collapsed = [\"dir:tests\"]").unwrap();
        assert_eq!(state.collapsed, ["dir:tests"]);
        assert_eq!(state.version, 0);
        let mut tui = toml::Table::new();
        tui.insert("layout".into(), "split".into());
        let state = ProjectState {
            version: 1,
            environment: Some(PathBuf::from("/p/.venv/bin/python")),
            results_reset: true,
            collapsed: vec!["dir:tests/api".into()],
            rerun_failed: 2,
            results_dir: Some("results/{project}".into()),
            overrides: crate::overrides::Overrides {
                env: BTreeMap::from([("API_TOKEN".into(), "s3cret".into())]),
                unset_env: ["HTTP_PROXY".to_string()].into(),
                variables: BTreeMap::from([("ENV".into(), "staging".into())]),
                loglevel: Some("DEBUG".into()),
                split_log: Some(false),
                include: vec!["smoke".into()],
                listeners: vec!["Listener.py:arg".into()],
                options: BTreeMap::from([("dryrun".into(), vec!["on".into()])]),
                ..Default::default()
            },
            frontends: BTreeMap::from([("tui".into(), tui)]),
        };
        let text = toml::to_string(&state).unwrap();
        assert!(text.contains("[overrides.env]"), "{text}");
        assert_eq!(toml::from_str::<ProjectState>(&text).unwrap(), state);
    }
}
