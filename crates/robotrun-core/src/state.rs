//! Per-project state: remembered choices and view state, not configuration
//! (ADR 0002 D3). `Session` holds it as plain data; the engine writes it.
use crate::dirs::Dirs;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// What robotrun remembers about one project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectState {
    pub version: u32,
    /// The remembered interpreter.
    pub environment: Option<PathBuf>,
    pub results_reset: bool,
    /// Collapsed tree keys (the default is "all expanded").
    pub collapsed: Vec<String>,
    /// One raw table per front-end (`tui`, `gui`).
    pub frontends: BTreeMap<String, toml::Table>,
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
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let name = root
            .file_name()
            .map(|name| sanitize(&name.to_string_lossy()))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "project".into());
        let hash = fnv1a64(root.as_os_str().as_encoded_bytes());
        Self::at(
            dirs.projects_dir()
                .join(format!("{name}-{:08x}.toml", hash >> 32)),
        )
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The stored state, or the default with a warning when the file is
    /// unreadable or corrupt. A missing file is not a warning.
    ///
    /// Skeleton: always the default (Phase 1a).
    pub fn load(&self) -> (ProjectState, Option<String>) {
        (ProjectState::default(), None)
    }

    /// Write atomically: a temporary file in the same directory, then rename.
    ///
    /// Skeleton: writes nothing (Phase 1a).
    pub fn save(path: &Path, state: &ProjectState) -> Result<()> {
        let _ = (path, state);
        Ok(())
    }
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
            frontends: BTreeMap::from([("tui".into(), tui)]),
        };
        let text = toml::to_string(&state).unwrap();
        assert_eq!(toml::from_str::<ProjectState>(&text).unwrap(), state);
    }
}
