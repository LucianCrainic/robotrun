//! Run history: one directory per run with a TOML sidecar (ADR 0002 D5, D6, §5).
use crate::{
    config::Config,
    environments::Environment,
    execution::{ExecutionPlan, results::RunResults},
};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

/// The sidecar's file name inside a run directory.
pub const SIDECAR: &str = "robotrun-run.toml";
/// The sidecar format this version writes.
pub const SIDECAR_FORMAT: u32 = 1;

/// Test counts of a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Counts {
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
}

/// The environment a run used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvRecord {
    pub name: String,
    pub path: PathBuf,
    pub python: Option<String>,
    pub robot: Option<String>,
}

/// The sidecar `robotrun-run.toml` (§5). Unknown keys are ignored and missing
/// ones default, so newer and older files both read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunMeta {
    pub format: u32,
    /// UTC, informative.
    pub start: String,
    /// Authoritative for ordering.
    pub start_unix_ms: u64,
    pub elapsed_ms: Option<u64>,
    pub exit_code: Option<i32>,
    /// `passed | failed | cancelled | error`.
    pub verdict: String,
    /// The run's target label or scope.
    pub scope: String,
    /// Planned test ids.
    pub planned: Vec<String>,
    pub command: String,
    /// Source run ids in the order passed to rebot.
    pub merged_from: Vec<String>,
    pub pinned: bool,
    pub counts: Option<Counts>,
    /// Absent when `robot.command` on `PATH` was used.
    pub environment: Option<EnvRecord>,
}

/// Whether a run's `output.xml` has been parsed.
#[derive(Clone, Debug)]
pub enum Loaded {
    NotLoaded,
    Loading,
    Ready(Arc<RunResults>),
    Failed(String),
}

/// One run directory.
#[derive(Clone, Debug)]
pub struct HistoryEntry {
    /// The directory name.
    pub id: String,
    pub dir: PathBuf,
    pub meta: Option<RunMeta>,
    /// Sidecar start, else `output.xml` mtime, else the directory's mtime.
    pub started: Option<SystemTime>,
    /// Sidecar counts, else from loaded results.
    pub counts: Option<Counts>,
    pub results: Loaded,
    /// Why the run cannot be read.
    pub broken: Option<String>,
    /// Merged entries only: sources that no longer exist.
    pub missing_sources: Vec<String>,
}

impl HistoryEntry {
    pub fn output(&self) -> PathBuf {
        self.dir.join("output.xml")
    }
    pub fn log(&self) -> PathBuf {
        self.dir.join("log.html")
    }
    pub fn report(&self) -> PathBuf {
        self.dir.join("report.html")
    }
    pub fn pinned(&self) -> bool {
        self.meta.as_ref().is_some_and(|meta| meta.pinned)
    }
    /// Source run ids of a merged run; empty otherwise.
    pub fn merged_from(&self) -> &[String] {
        self.meta
            .as_ref()
            .map_or(&[], |meta| meta.merged_from.as_slice())
    }
}

/// Every run directory under `dir`, newest first; an unreadable run is listed
/// as broken rather than failing the scan.
///
/// Skeleton: finds nothing (Phase 1c).
pub fn scan(dir: &Path) -> Result<Vec<HistoryEntry>> {
    let _ = dir;
    Ok(vec![])
}

/// The sidecar of the run in `dir`, `None` when it has none.
///
/// Skeleton: never finds one (Phase 1c).
pub fn read_meta(dir: &Path) -> Result<Option<RunMeta>> {
    let _ = dir;
    Ok(None)
}

/// Write the sidecar atomically.
///
/// Skeleton: writes nothing (Phase 1c).
pub fn write_meta(dir: &Path, meta: &RunMeta) -> Result<()> {
    let _ = (dir, meta);
    Ok(())
}

/// The directory name of a run started at `now`.
///
/// Skeleton: the pre-history `run-<nanos>-<counter>` name; Phase 1c makes it
/// `run-YYYYMMDD-HHMMSS-NNNN` in local time.
pub fn run_dir_name(now: SystemTime, counter: u32) -> String {
    let nanos = now
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_nanos())
        .unwrap_or_default();
    format!("run-{nanos}-{counter}")
}

/// The first free run directory under `parent`; it is not created.
///
/// Skeleton: a process-wide counter instead of probing for a free name (Phase 1c).
pub fn new_run_dir(parent: &Path) -> Result<PathBuf> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    Ok(parent.join(run_dir_name(
        SystemTime::now(),
        COUNTER.fetch_add(1, Ordering::Relaxed),
    )))
}

/// A `rebot --merge` plan of `sources` (oldest first) into `output_dir`.
///
/// Skeleton: always fails (Phase 1c).
pub fn merge_plan(
    config: &Config,
    environment: Option<&Environment>,
    sources: &[&HistoryEntry],
    output_dir: PathBuf,
) -> Result<ExecutionPlan> {
    let _ = (config, environment, sources, output_dir);
    bail!("not implemented")
}

/// Ids to delete, oldest first, so that with a new run at most `keep` runs
/// remain (pinned, merged and merge sources are never candidates; 0 keeps all).
///
/// Skeleton: nothing (Phase 1c).
pub fn prune_candidates(entries: &[HistoryEntry], keep: usize) -> Vec<String> {
    let _ = (entries, keep);
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(meta: Option<RunMeta>) -> HistoryEntry {
        HistoryEntry {
            id: "run-1".into(),
            dir: PathBuf::from("/results/run-1"),
            meta,
            started: None,
            counts: None,
            results: Loaded::NotLoaded,
            broken: None,
            missing_sources: vec![],
        }
    }

    #[test]
    fn entries_name_their_artifacts_and_read_pin_and_sources_from_the_sidecar() {
        let plain = entry(None);
        assert_eq!(plain.output(), Path::new("/results/run-1/output.xml"));
        assert_eq!(plain.log(), Path::new("/results/run-1/log.html"));
        assert_eq!(plain.report(), Path::new("/results/run-1/report.html"));
        assert!(!plain.pinned());
        assert!(plain.merged_from().is_empty());
        let merged = entry(Some(RunMeta {
            pinned: true,
            merged_from: vec!["a".into(), "b".into()],
            ..RunMeta::default()
        }));
        assert!(merged.pinned());
        assert_eq!(merged.merged_from(), ["a", "b"]);
    }

    #[test]
    fn sidecars_read_with_unknown_and_missing_keys() {
        let text = r#"
format = 1
start = "2026-12-06T18:48:03Z"
start_unix_ms = 1765046883000
elapsed_ms = 12345
exit_code = 1
verdict = "failed"
scope = "Selected matching tests"
planned = ["t1", "t2"]
command = "python -m robot --outputdir x"
merged_from = []
pinned = false
future_key = "ignored"
[counts]
passed = 8
failed = 2
skipped = 1
[environment]
name = ".venv"
path = "/home/me/project/.venv"
python = "3.12.3"
robot = "7.1.1"
"#;
        let meta: RunMeta = toml::from_str(text).unwrap();
        assert_eq!(meta.format, 1);
        assert_eq!(meta.start_unix_ms, 1_765_046_883_000);
        assert_eq!(meta.elapsed_ms, Some(12_345));
        assert_eq!(meta.exit_code, Some(1));
        assert_eq!(meta.planned, ["t1", "t2"]);
        assert_eq!(
            meta.counts,
            Some(Counts {
                passed: 8,
                failed: 2,
                skipped: 1
            })
        );
        assert_eq!(meta.environment.unwrap().robot.as_deref(), Some("7.1.1"));
        let sparse: RunMeta = toml::from_str("pinned = true").unwrap();
        assert!(sparse.pinned);
        assert_eq!(sparse.counts, None);
        assert_eq!(sparse.environment, None);
    }

    #[test]
    fn run_directory_names_are_unique_within_a_parent() {
        let parent = Path::new("/results");
        let first = new_run_dir(parent).unwrap();
        let second = new_run_dir(parent).unwrap();
        assert_ne!(first, second);
        assert_eq!(first.parent(), Some(parent));
        assert!(run_dir_name(SystemTime::now(), 3).starts_with("run-"));
    }
}
