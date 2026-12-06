//! Run history: one directory per run with a TOML sidecar (ADR 0002 D5, D6, §5).
use crate::{
    config::Config,
    environments::{Environment, Probe},
    execution::{ExecutionPlan, PlanKind, Scope, results::RunResults},
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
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

/// The environment a run used (the sidecar's `[environment]`; absent when
/// the run used the configured `robot.command` found on `PATH`).
///
/// Besides discovered environments it records what `--python`/`--robot`
/// (or `robot.python`) ran, in the same format-1 fields:
/// - an interpreter: `name` is the discovered environment it belongs to, else
///   the interpreter path as given; `path` its root or the interpreter;
///   `python`/`robot` the probed versions when known;
/// - a command (`--robot`): `name` and `path` are the command as given, with
///   no versions.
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
/// as broken rather than failing the scan. A subdirectory with neither a
/// sidecar nor an `output.xml` is not a run and is skipped; a missing `dir`
/// has no runs.
pub fn scan(dir: &Path) -> Result<Vec<HistoryEntry>> {
    let listing = match std::fs::read_dir(dir) {
        Ok(listing) => listing,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(error) => {
            return Err(error).with_context(|| format!("Cannot read history {}", dir.display()));
        }
    };
    let mut entries: Vec<_> = listing
        .filter_map(|entry| {
            let entry = entry.ok()?;
            entry
                .file_type()
                .ok()?
                .is_dir()
                .then(|| read_entry(&entry.path()))?
        })
        .collect();
    sort_newest_first(&mut entries);
    fill_missing_sources(&mut entries);
    Ok(entries)
}

/// Newest first (the reverse of `age`).
pub(crate) fn sort_newest_first(entries: &mut [HistoryEntry]) {
    entries.sort_by(|a, b| age(b).cmp(&age(a)));
}

/// Orders runs oldest first: by `started`, ties by id. An unknown start is
/// newest: only a run that finished in this session and is not recorded yet
/// has none (a scanned run falls back to file times).
fn age(entry: &HistoryEntry) -> (bool, Option<SystemTime>, &str) {
    (entry.started.is_none(), entry.started, &entry.id)
}

/// Recompute every merged entry's `missing_sources` against the listed ids.
pub(crate) fn fill_missing_sources(entries: &mut [HistoryEntry]) {
    let ids: HashSet<String> = entries.iter().map(|entry| entry.id.clone()).collect();
    for entry in entries {
        entry.missing_sources = entry
            .merged_from()
            .iter()
            .filter(|source| !ids.contains(*source))
            .cloned()
            .collect();
    }
}

/// One run directory as `scan` lists it; `None` when it has neither a sidecar
/// nor an `output.xml`.
pub(crate) fn read_entry(dir: &Path) -> Option<HistoryEntry> {
    let id = dir.file_name()?.to_string_lossy().into_owned();
    let output = dir.join("output.xml");
    let has_sidecar = dir.join(SIDECAR).is_file();
    let has_output = output.is_file();
    if !has_sidecar && !has_output {
        return None;
    }
    let (meta, mut broken) = match read_meta(dir) {
        Ok(meta) => (meta, None),
        Err(error) => (None, Some(format!("{error:#}"))),
    };
    let modified = |path: &Path| std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let started = meta
        .as_ref()
        .filter(|meta| meta.start_unix_ms > 0)
        .map(|meta| UNIX_EPOCH + Duration::from_millis(meta.start_unix_ms))
        .or_else(|| modified(&output))
        .or_else(|| modified(dir));
    let mut results = Loaded::NotLoaded;
    if !has_output && broken.is_none() {
        if meta
            .as_ref()
            .is_some_and(|meta| meta.verdict == "cancelled")
        {
            results = Loaded::Failed("The run was cancelled before Robot wrote output.xml".into());
        } else {
            broken = Some(format!("{} is missing", output.display()));
        }
    }
    Some(HistoryEntry {
        id,
        dir: dir.to_owned(),
        counts: meta.as_ref().and_then(|meta| meta.counts),
        meta,
        started,
        results,
        broken,
        missing_sources: vec![],
    })
}

/// The sidecar of the run in `dir`, `None` when it has none. Unknown keys are
/// ignored and missing ones default, so a newer `format` reads best-effort.
pub fn read_meta(dir: &Path) -> Result<Option<RunMeta>> {
    let path = dir.join(SIDECAR);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("Cannot read {}", path.display())),
    };
    toml::from_str(&text)
        .map(Some)
        .with_context(|| format!("Unreadable run record {}", path.display()))
}

/// Write the sidecar atomically: a temporary file in `dir`, then a rename.
pub fn write_meta(dir: &Path, meta: &RunMeta) -> Result<()> {
    static TEMPORARY: AtomicU32 = AtomicU32::new(0);
    let text = toml::to_string(meta).context("Cannot encode the run record")?;
    let path = dir.join(SIDECAR);
    let temporary = dir.join(format!(
        ".{SIDECAR}.{}-{}.tmp",
        std::process::id(),
        TEMPORARY.fetch_add(1, Ordering::Relaxed)
    ));
    let written = std::fs::write(&temporary, text)
        .with_context(|| format!("Cannot write {}", temporary.display()))
        .and_then(|()| {
            std::fs::rename(&temporary, &path)
                .with_context(|| format!("Cannot replace {}", path.display()))
        });
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

/// The directory name of a run started at `now`: `run-YYYYMMDD-HHMMSS-NNNN`
/// in local time (UTC where local time is not available), so names sort by start.
pub fn run_dir_name(now: SystemTime, counter: u32) -> String {
    let seconds = match now.duration_since(UNIX_EPOCH) {
        Ok(since) => i64::try_from(since.as_secs()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_secs()).unwrap_or(i64::MAX),
    };
    let (year, month, day, hour, minute, second) = local_time(seconds);
    format!("run-{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}-{counter:04}")
}

#[cfg(unix)]
// `time_t` is 64-bit on most targets but 32-bit on some.
#[allow(irrefutable_let_patterns, clippy::unnecessary_fallible_conversions)]
fn local_time(seconds: i64) -> (i64, u32, u32, u32, u32, u32) {
    let Ok(time) = libc::time_t::try_from(seconds) else {
        return utc_time(seconds);
    };
    // SAFETY: `localtime_r` only writes the `tm` it is given; a zeroed `tm` is valid.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&time, &mut tm) }.is_null() {
        return utc_time(seconds);
    }
    let field = |value: libc::c_int| u32::try_from(value).unwrap_or_default();
    (
        i64::from(tm.tm_year) + 1900,
        field(tm.tm_mon + 1),
        field(tm.tm_mday),
        field(tm.tm_hour),
        field(tm.tm_min),
        field(tm.tm_sec),
    )
}

#[cfg(not(unix))]
fn local_time(seconds: i64) -> (i64, u32, u32, u32, u32, u32) {
    utc_time(seconds)
}

/// Civil UTC time of Unix `seconds` (H. Hinnant's `civil_from_days`).
fn utc_time(seconds: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = seconds.div_euclid(86_400);
    let of_day = seconds.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (
        year,
        month as u32,
        day as u32,
        (of_day / 3_600) as u32,
        (of_day % 3_600 / 60) as u32,
        (of_day % 60) as u32,
    )
}

/// `time` as UTC RFC 3339 with second precision (`2026-12-06T18:48:03Z`).
pub(crate) fn utc_rfc3339(time: SystemTime) -> String {
    let seconds = time.duration_since(UNIX_EPOCH).map_or(0, |since| {
        i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
    });
    let (year, month, day, hour, minute, second) = utc_time(seconds);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// The first free run directory under `parent`; it is not created. A name is
/// free when nothing exists at that path and this process has not handed it
/// out before (plans are made before their directory is created).
pub fn new_run_dir(parent: &Path) -> Result<PathBuf> {
    static HANDED_OUT: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    let now = SystemTime::now();
    let mut handed_out = HANDED_OUT
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    for counter in 1..=u32::MAX {
        let path = parent.join(run_dir_name(now, counter));
        if std::fs::symlink_metadata(&path).is_err() && !handed_out.contains(&path) {
            handed_out.insert(path.clone());
            return Ok(path);
        }
    }
    bail!("No free run directory name in {}", parent.display())
}

/// A `rebot --merge` plan of `sources` into `output_dir`. Sources are passed
/// oldest first by start (ties by id), whatever order they come in. The program
/// is the environment's `python -m robot.rebot`, else `--python`'s, else the
/// `rebot` beside `robot.command`.
pub fn merge_plan(
    config: &Config,
    environment: Option<&Environment>,
    sources: &[&HistoryEntry],
    output_dir: PathBuf,
) -> Result<ExecutionPlan> {
    let mut sources = sources.to_vec();
    sources.sort_by(|a, b| age(a).cmp(&age(b)));
    sources.dedup_by(|a, b| a.id == b.id);
    if sources.len() < 2 {
        bail!("A merge needs at least two runs");
    }
    if let Some(broken) = sources.iter().find(|source| source.broken.is_some()) {
        bail!("Run {} cannot be read and cannot be merged", broken.id);
    }
    let (program, mut args, virtual_env) = match (environment, &config.python) {
        (Some(environment), _) => (
            argument(&environment.interpreter)?,
            vec!["-m".to_owned(), "robot.rebot".to_owned()],
            Some(environment.root.clone()),
        ),
        (None, Some(python)) => (
            python.clone(),
            vec!["-m".to_owned(), "robot.rebot".to_owned()],
            None,
        ),
        (None, None) => (rebot_beside(&config.robot)?, vec![], None),
    };
    if program.trim().is_empty() {
        bail!("Rebot/Python executable must not be empty");
    }
    let cwd = match &config.working_dir {
        Some(directory) if directory.is_absolute() => directory.clone(),
        _ => output_dir
            .parent()
            .context("The merge output directory has no parent")?
            .to_owned(),
    };
    args.extend([
        "--merge".to_owned(),
        "--outputdir".to_owned(),
        argument(&output_dir)?,
        "--output".to_owned(),
        "output.xml".to_owned(),
        "--log".to_owned(),
        "log.html".to_owned(),
        "--report".to_owned(),
        "report.html".to_owned(),
    ]);
    for source in &sources {
        args.push(argument(&source.output())?);
    }
    if program.contains('\0') || args.iter().any(|arg| arg.contains('\0')) {
        bail!("Executable and arguments cannot contain NUL bytes");
    }
    Ok(ExecutionPlan {
        root: cwd.clone(),
        program,
        args,
        cwd,
        output_dir,
        test_ids: vec![],
        scope: Scope::default(),
        selected_suites: vec![],
        filter_expression: String::new(),
        expected_tests: vec![],
        source_stamps: vec![],
        selection_file: None,
        kind: PlanKind::Merge {
            sources: sources.iter().map(|source| source.id.clone()).collect(),
        },
        virtual_env,
    })
}

/// `rebot` in place of `robot` in a robot command: `/x/bin/robot` →
/// `/x/bin/rebot`, `robot` → `rebot`, `robot.exe` → `rebot.exe`.
fn rebot_beside(robot: &str) -> Result<String> {
    let path = Path::new(robot);
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let rebot = match name.split_once('.') {
        Some((stem, extension)) if stem.eq_ignore_ascii_case("robot") => {
            format!("rebot.{extension}")
        }
        None if name.eq_ignore_ascii_case("robot") => "rebot".to_owned(),
        _ => bail!(
            "Cannot find rebot for robot command {robot:?}. Select an environment or use --python to merge runs"
        ),
    };
    Ok(robot[..robot.len() - name.len()].to_owned() + &rebot)
}

fn argument(path: &Path) -> Result<String> {
    let text = path
        .to_str()
        .with_context(|| format!("Rebot paths must be valid UTF-8: {}", path.display()))?;
    if text.contains(['\r', '\n']) {
        bail!("Rebot paths cannot contain CR or LF: {}", path.display());
    }
    Ok(text.to_owned())
}

/// Ids to delete, oldest first, so that with a new run at most `keep` runs
/// remain. Pinned runs, merged runs and the sources of merged runs are never
/// candidates and do not count; `keep == 0` keeps everything.
pub fn prune_candidates(entries: &[HistoryEntry], keep: usize) -> Vec<String> {
    prune_candidates_for(entries, keep, &[], true)
}

/// `prune_candidates` with `protected` ids kept as well; `counts_new` is
/// whether the run about to start counts (a merge does not).
pub(crate) fn prune_candidates_for(
    entries: &[HistoryEntry],
    keep: usize,
    protected: &[String],
    counts_new: bool,
) -> Vec<String> {
    if keep == 0 {
        return vec![];
    }
    let sources: HashSet<&str> = entries
        .iter()
        .flat_map(|entry| entry.merged_from())
        .chain(protected)
        .map(String::as_str)
        .collect();
    let mut eligible: Vec<_> = entries
        .iter()
        .filter(|entry| {
            !entry.pinned()
                && entry.merged_from().is_empty()
                && !sources.contains(entry.id.as_str())
        })
        .collect();
    let total = eligible.len() + usize::from(counts_new);
    let excess = total.saturating_sub(keep);
    eligible.sort_by(|a, b| age(a).cmp(&age(b)));
    eligible
        .into_iter()
        .take(excess)
        .map(|entry| entry.id.clone())
        .collect()
}

/// The environment record of a sidecar.
pub(crate) fn env_record(environment: &Environment) -> EnvRecord {
    let (python, robot) = match &environment.probe {
        Probe::Ready { python, robot } => (Some(python.clone()), robot.clone()),
        _ => (None, None),
    };
    EnvRecord {
        name: environment.name.clone(),
        path: environment.root.clone(),
        python,
        robot,
    }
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

    #[test]
    fn utc_civil_time_and_rfc3339_match_known_instants() {
        assert_eq!(utc_time(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(utc_time(951_782_400), (2000, 2, 29, 0, 0, 0));
        assert_eq!(utc_time(1_765_046_883), (2025, 12, 6, 18, 48, 3));
        assert_eq!(utc_time(-1), (1969, 12, 31, 23, 59, 59));
        let at = UNIX_EPOCH + Duration::from_millis(1_765_046_883_999);
        assert_eq!(utc_rfc3339(at), "2025-12-06T18:48:03Z");
    }

    #[test]
    fn rebot_is_found_beside_the_robot_command() {
        assert_eq!(rebot_beside("/x/bin/robot").unwrap(), "/x/bin/rebot");
        assert_eq!(rebot_beside("robot").unwrap(), "rebot");
        assert_eq!(rebot_beside("robot.exe").unwrap(), "rebot.exe");
        #[cfg(windows)]
        assert_eq!(
            rebot_beside(r"C:\venv\Scripts\robot.exe").unwrap(),
            r"C:\venv\Scripts\rebot.exe"
        );
        assert!(rebot_beside("/x/bin/pybot").is_err());
        assert!(rebot_beside("").is_err());
    }

    #[test]
    fn env_records_carry_the_probed_versions() {
        let mut environment = Environment {
            name: ".venv".into(),
            source: crate::environments::EnvSource::Project,
            root: PathBuf::from("/p/.venv"),
            interpreter: PathBuf::from("/p/.venv/bin/python"),
            probe: Probe::Ready {
                python: "3.12.3".into(),
                robot: Some("7.1.1".into()),
            },
        };
        let record = env_record(&environment);
        assert_eq!(record.path, Path::new("/p/.venv"));
        assert_eq!(
            (record.python.as_deref(), record.robot.as_deref()),
            (Some("3.12.3"), Some("7.1.1"))
        );
        environment.probe = Probe::Pending;
        assert_eq!(env_record(&environment).python, None);
    }
}
