//! A run's state on disk while it is live (ADR 0003 D3–D5), so a run outlives
//! the front-end that started it and a later one finds, adopts and finishes
//! it. Every file is in the run directory:
//!
//! | File | What |
//! |---|---|
//! | `robotrun-live.toml` | the manifest: the plan (secrets masked), label, start, leader |
//! | `robotrun-live.lock` | an `flock` lease: its holder owns the run |
//! | `console-stdout.txt`, `console-stderr.txt` | Robot's console, as written |
//! | `robotrun-exit` | `code=<n>` and `cancelled=<0|1>`, written atomically at the end |
//!
//! Once the run is recorded (its sidecar written) the manifest, the lease and
//! the exit record go; the console files stay as artifacts.
use crate::{
    execution::{
        ExecutionPlan, PlanKind, Scope,
        results::{self, RunResults},
    },
    history::{self, Counts, EnvRecord, RunMeta, SIDECAR_FORMAT},
    overrides,
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const MANIFEST: &str = "robotrun-live.toml";
pub const LOCK: &str = "robotrun-live.lock";
pub const EXIT: &str = "robotrun-exit";
pub const STDOUT: &str = "console-stdout.txt";
pub const STDERR: &str = "console-stderr.txt";
/// The manifest format this version writes and reads.
pub const MANIFEST_FORMAT: u32 = 1;
/// A larger manifest is not read (it lists every planned test).
const MANIFEST_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// What a run directory says about its run, beyond the plan.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunInfo {
    /// The run's target label or scope (the sidecar's `scope`).
    pub label: String,
    /// The environment the run uses (the sidecar's `[environment]`).
    pub environment: Option<EnvRecord>,
    /// The plan was read back from a manifest: its sensitive values are
    /// masked, so it must not be started again as it is.
    pub restored: bool,
}

/// A process told apart from a later one with the same pid: its start time
/// (and on Linux the boot it started in), as an opaque token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub start: String,
}

impl ProcessIdentity {
    /// The identity of the living process `pid`, `None` when it is gone (or
    /// a zombie) or the system cannot tell.
    pub fn of(pid: u32) -> Option<Self> {
        Some(Self {
            pid,
            start: start_token(pid)?,
        })
    }
    /// The same process is still running.
    pub fn alive(&self) -> bool {
        start_token(self.pid).as_deref() == Some(self.start.as_str())
    }
    /// Its process group still has a member. A pid cannot be reused while
    /// it names a living group, so a group found with the leader gone is
    /// still the run's (Robot, or a process a library left behind).
    pub fn group_alive(&self) -> bool {
        group_alive(self.pid)
    }
}

/// Whether the process group `pgid` has a member.
pub fn group_alive(pgid: u32) -> bool {
    let Ok(pgid) = i32::try_from(pgid) else {
        return false;
    };
    if pgid <= 1 {
        return false;
    }
    // SAFETY: signal 0 only checks for existence and permission.
    let result = unsafe { libc::kill(-pgid, 0) };
    result == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(target_os = "linux")]
fn start_token(pid: u32) -> Option<String> {
    // Field 22 of /proc/<pid>/stat is the start in clock ticks since boot;
    // the command name (field 2) may hold spaces and parentheses, so fields
    // are counted after its closing parenthesis.
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = &stat[stat.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    // fields[0] is the state (field 3), so field 22 is fields[19].
    if fields.first() == Some(&"Z") || fields.first() == Some(&"X") {
        return None;
    }
    let start = fields.get(19)?;
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
    Some(format!("{}:{start}", boot.trim()))
}

#[cfg(target_os = "macos")]
fn start_token(pid: u32) -> Option<String> {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: `info` is a properly sized, writable `proc_bsdinfo`.
    let written = unsafe {
        libc::proc_pidinfo(
            i32::try_from(pid).ok()?,
            libc::PROC_PIDTBSDINFO,
            0,
            (&raw mut info).cast(),
            size,
        )
    };
    // SZOMB: a zombie has exited.
    const SZOMB: u32 = 5;
    if written != size || info.pbi_status == SZOMB {
        return None;
    }
    Some(format!(
        "{}.{:06}",
        info.pbi_start_tvsec, info.pbi_start_tvusec
    ))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn start_token(_pid: u32) -> Option<String> {
    None
}

/// The plan as the manifest keeps it: sensitive values masked, no source
/// stamps (they are checked once, at start).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoredPlan {
    pub root: PathBuf,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub output_dir: PathBuf,
    pub test_ids: Vec<String>,
    /// `selected | matching | selectedMatching | project`.
    pub scope: String,
    pub selected_suites: Vec<String>,
    pub filter_expression: String,
    /// `(long name, source)` pairs.
    pub expected_tests: Vec<(String, PathBuf)>,
    /// Set for a `rebot --merge`: the source run ids.
    pub merge_sources: Option<Vec<String>>,
    pub virtual_env: Option<PathBuf>,
    pub env: Vec<StoredEnv>,
}

/// One environment change; a removed variable has no value.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoredEnv {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

impl StoredPlan {
    pub fn of(plan: &ExecutionPlan) -> Self {
        let mut previous = "";
        let args = (plan.args.iter())
            .map(|arg| {
                let shown = if previous == "--variable" {
                    overrides::masked_variable(arg)
                } else {
                    arg.clone()
                };
                previous = arg;
                shown
            })
            .collect();
        Self {
            root: plan.root.clone(),
            program: plan.program.clone(),
            args,
            cwd: plan.cwd.clone(),
            output_dir: plan.output_dir.clone(),
            test_ids: plan.test_ids.clone(),
            scope: match plan.scope {
                Scope::Selected => "selected",
                Scope::Matching => "matching",
                Scope::SelectedMatching => "selectedMatching",
                Scope::Project => "project",
            }
            .into(),
            selected_suites: plan.selected_suites.clone(),
            filter_expression: plan.filter_expression.clone(),
            expected_tests: plan.expected_tests.clone(),
            merge_sources: match &plan.kind {
                PlanKind::Merge { sources } => Some(sources.clone()),
                PlanKind::Run => None,
            },
            virtual_env: plan.virtual_env.clone(),
            env: (plan.env.iter())
                .map(|(name, value)| {
                    let value = value.as_ref().map(|value| {
                        if overrides::is_sensitive(name) {
                            overrides::MASK.to_owned()
                        } else {
                            value.clone()
                        }
                    });
                    StoredEnv {
                        name: name.clone(),
                        value,
                    }
                })
                .collect(),
        }
    }

    /// The plan back, for showing and reconciling the run; `info.restored`
    /// says it must not be started as it is.
    pub fn plan(&self, info: RunInfo) -> ExecutionPlan {
        ExecutionPlan {
            root: self.root.clone(),
            program: self.program.clone(),
            args: self.args.clone(),
            cwd: self.cwd.clone(),
            output_dir: self.output_dir.clone(),
            test_ids: self.test_ids.clone(),
            scope: match self.scope.as_str() {
                "matching" => Scope::Matching,
                "selectedMatching" => Scope::SelectedMatching,
                "project" => Scope::Project,
                _ => Scope::Selected,
            },
            selected_suites: self.selected_suites.clone(),
            filter_expression: self.filter_expression.clone(),
            expected_tests: self.expected_tests.clone(),
            source_stamps: vec![],
            selection_file: None,
            kind: match &self.merge_sources {
                Some(sources) => PlanKind::Merge {
                    sources: sources.clone(),
                },
                None => PlanKind::Run,
            },
            virtual_env: self.virtual_env.clone(),
            env: (self.env.iter())
                .map(|change| (change.name.clone(), change.value.clone()))
                .collect(),
            info: RunInfo {
                restored: true,
                ..info
            },
        }
    }
}

/// `robotrun-live.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub format: u32,
    /// The run directory's name.
    pub id: String,
    /// The project the run belongs to (its canonical root).
    pub project: PathBuf,
    pub started_unix_ms: u64,
    pub label: String,
    pub environment: Option<EnvRecord>,
    /// The wrapper process; `None` until it started.
    pub leader: Option<ProcessIdentity>,
    pub plan: StoredPlan,
}

impl Manifest {
    pub fn new(plan: &ExecutionPlan, project: &Path, started: SystemTime) -> Self {
        Self {
            format: MANIFEST_FORMAT,
            id: dir_id(&plan.output_dir),
            project: project.to_owned(),
            started_unix_ms: unix_ms(started),
            label: plan.info.label.clone(),
            environment: plan.info.environment.clone(),
            leader: None,
            plan: StoredPlan::of(plan),
        }
    }
    pub fn read(dir: &Path) -> Result<Self> {
        use std::io::Read;
        let path = dir.join(MANIFEST);
        let file = File::open(&path).with_context(|| format!("Cannot open {}", path.display()))?;
        let mut text = String::new();
        file.take(MANIFEST_MAX_BYTES + 1)
            .read_to_string(&mut text)
            .with_context(|| format!("Cannot read {}", path.display()))?;
        if text.len() as u64 > MANIFEST_MAX_BYTES {
            bail!("{} is too large", path.display());
        }
        let manifest: Self = toml::from_str(&text)
            .map_err(|error| anyhow::anyhow!("{}: {}", path.display(), error.message()))?;
        if manifest.format > MANIFEST_FORMAT {
            bail!(
                "{} has format {}, newer than this RobotRun reads ({MANIFEST_FORMAT})",
                path.display(),
                manifest.format
            );
        }
        Ok(manifest)
    }
    /// Atomically, owner-only (it names the project and the command line).
    pub fn write(&self, dir: &Path) -> Result<()> {
        let text = toml::to_string(self).context("Cannot encode the run manifest")?;
        write_atomic(&dir.join(MANIFEST), text.as_bytes())
    }
    pub fn started(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_millis(self.started_unix_ms)
    }
    pub fn info(&self) -> RunInfo {
        RunInfo {
            label: self.label.clone(),
            environment: self.environment.clone(),
            restored: true,
        }
    }
}

/// `robotrun-exit`: how the wrapper (or whoever stopped the run) saw it end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExitRecord {
    /// `None` when the process was killed by a signal before it could exit.
    pub code: Option<i32>,
    pub cancelled: bool,
}

impl ExitRecord {
    pub fn parse(text: &str) -> Option<Self> {
        let mut record = Self::default();
        let mut has_code = false;
        for line in text.lines() {
            match line.split_once('=') {
                Some(("code", value)) => {
                    has_code = true;
                    record.code = value.trim().parse().ok();
                }
                Some(("cancelled", value)) => record.cancelled = value.trim() == "1",
                _ => {}
            }
        }
        has_code.then_some(record)
    }
    /// The record in `dir` and when it was written; `None` while the run has
    /// not ended (or the record is not complete: it is written atomically).
    pub fn read(dir: &Path) -> Option<(Self, Option<SystemTime>)> {
        let path = dir.join(EXIT);
        let text = std::fs::read_to_string(&path).ok()?;
        let written = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        Some((Self::parse(&text)?, written))
    }
    pub fn text(&self) -> String {
        let code = self.code.map(|code| code.to_string()).unwrap_or_default();
        format!("code={code}\ncancelled={}\n", u8::from(self.cancelled))
    }
    /// Write it unless the wrapper already did (create-new, then rename).
    pub fn write_if_missing(&self, dir: &Path) -> Result<()> {
        if dir.join(EXIT).exists() {
            return Ok(());
        }
        write_atomic(&dir.join(EXIT), self.text().as_bytes())
    }
}

/// An exclusive `flock` on `robotrun-live.lock`: the holder owns the run
/// (records it, cleans up). The kernel releases it when the holder exits.
#[derive(Debug)]
pub struct Lease {
    _file: File,
}

impl Lease {
    /// The lease, when nobody holds it; `Ok(None)` when someone does.
    pub fn try_take(dir: &Path) -> Result<Option<Self>> {
        use std::os::unix::{fs::OpenOptionsExt, io::AsRawFd};
        let path = dir.join(LOCK);
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&path)
            .with_context(|| format!("Cannot open {}", path.display()))?;
        // SAFETY: `file` is an open descriptor for the call's duration.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Ok(Some(Self { _file: file }));
        }
        let error = std::io::Error::last_os_error();
        if error.kind() == ErrorKind::WouldBlock {
            Ok(None)
        } else {
            Err(error).with_context(|| format!("Cannot lock {}", path.display()))
        }
    }
}

/// How a live run stands, as discovery finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveState {
    /// The wrapper or its process group is alive.
    Running,
    /// The exit record exists.
    Finished,
    /// Neither: the machine restarted, or the process tree was killed.
    Interrupted,
    /// The manifest cannot be read: listed, never adopted or deleted.
    Unreadable(String),
}

/// A run directory with a manifest.
#[derive(Clone, Debug)]
pub struct LiveRun {
    pub id: String,
    pub dir: PathBuf,
    pub manifest: Option<Box<Manifest>>,
    pub state: LiveState,
}

impl LiveRun {
    pub fn started(&self) -> Option<SystemTime> {
        self.manifest.as_ref().map(|manifest| manifest.started())
    }
}

/// How the run in `dir` stands now.
pub fn classify(dir: &Path, manifest: &Manifest) -> LiveState {
    if ExitRecord::read(dir).is_some() {
        return LiveState::Finished;
    }
    match &manifest.leader {
        Some(leader) if leader.alive() || leader.group_alive() => LiveState::Running,
        _ => LiveState::Interrupted,
    }
}

/// The manifest of the run in `dir` while it is in progress, of any project.
pub(crate) fn running(dir: &Path) -> Option<Manifest> {
    std::fs::symlink_metadata(dir.join(MANIFEST)).ok()?;
    let manifest = Manifest::read(dir).ok()?;
    (classify(dir, &manifest) == LiveState::Running).then_some(manifest)
}

/// Every live run of `project` under the history directory `dir`, newest
/// first. A manifest of another project is not listed.
pub fn scan(dir: &Path, project: &Path) -> Result<Vec<LiveRun>> {
    let listing = match std::fs::read_dir(dir) {
        Ok(listing) => listing,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(vec![]),
        Err(error) => {
            return Err(error).with_context(|| format!("Cannot read history {}", dir.display()));
        }
    };
    let mut runs = vec![];
    for entry in listing.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if !history::is_run_dir_name(&name)
            || !entry.file_type().is_ok_and(|kind| kind.is_dir())
            || std::fs::symlink_metadata(path.join(MANIFEST)).is_err()
        {
            continue;
        }
        let run = match Manifest::read(&path) {
            Ok(manifest) => {
                if manifest.project != project {
                    continue;
                }
                LiveRun {
                    id: name,
                    state: classify(&path, &manifest),
                    dir: path,
                    manifest: Some(Box::new(manifest)),
                }
            }
            Err(error) => LiveRun {
                id: name,
                dir: path,
                manifest: None,
                state: LiveState::Unreadable(format!("{error:#}")),
            },
        };
        runs.push(run);
    }
    // Newest first: by start, else by id (names sort by time).
    runs.sort_by(|a, b| (b.started(), &b.id).cmp(&(a.started(), &a.id)));
    Ok(runs)
}

/// Remove what only a live run has; the console stays as an artifact.
pub fn remove_live_files(dir: &Path) {
    for name in [MANIFEST, EXIT, LOCK] {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

/// The verdict and counts of a run that ended, as its sidecar records them.
pub fn outcome(
    exit: Option<ExitRecord>,
    results: &Result<RunResults>,
) -> (&'static str, Option<Counts>) {
    let counts = results.as_ref().ok().map(|results| Counts {
        passed: results.passed(),
        failed: results.failed(),
        skipped: results.skipped(),
    });
    let verdict = match (exit, results) {
        (
            Some(ExitRecord {
                cancelled: true, ..
            }),
            _,
        ) => "cancelled",
        (None, _) | (_, Err(_)) => "error",
        (Some(ExitRecord { code, .. }), Ok(results)) => {
            if code.is_none_or(|code| code > 250) {
                "error"
            } else if results.failed() > 0 {
                "failed"
            } else {
                "passed"
            }
        }
    };
    (verdict, counts)
}

/// Record a run that ended while nobody watched it (finished or interrupted)
/// like any other: write its sidecar from the manifest, the exit record and
/// `output.xml`, then remove its live files. Only the lease holder does it.
pub fn finalize(dir: &Path) -> Result<()> {
    let Some(_lease) = Lease::try_take(dir)? else {
        bail!("{} is being watched by another RobotRun", dir.display());
    };
    let manifest = Manifest::read(dir)?;
    if classify(dir, &manifest) == LiveState::Running {
        bail!("{} is still running", dir.display());
    }
    let exit = ExitRecord::read(dir);
    let results = results::parse_file(&dir.join("output.xml"));
    let (verdict, counts) = outcome(exit.map(|(record, _)| record), &results);
    let started = manifest.started();
    let ended = exit
        .and_then(|(_, written)| written)
        .or_else(|| last_write(dir))
        .unwrap_or(started);
    let plan = manifest.plan.plan(manifest.info());
    let meta = RunMeta {
        format: SIDECAR_FORMAT,
        start: history::utc_rfc3339(started),
        start_unix_ms: manifest.started_unix_ms,
        elapsed_ms: ended
            .duration_since(started)
            .ok()
            .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)),
        exit_code: exit.and_then(|(record, _)| record.code),
        verdict: verdict.into(),
        scope: manifest.label.clone(),
        planned: plan.test_ids.clone(),
        command: plan.command_display(),
        merged_from: match &plan.kind {
            PlanKind::Merge { sources } => sources.clone(),
            PlanKind::Run => vec![],
        },
        pinned: history::is_pinned(dir),
        counts,
        environment: manifest.environment.clone(),
    };
    history::write_meta(dir, &meta)?;
    remove_live_files(dir);
    Ok(())
}

/// When the run last wrote anything: its console or its output.
fn last_write(dir: &Path) -> Option<SystemTime> {
    [STDOUT, STDERR, "output.xml"]
        .iter()
        .filter_map(|name| {
            std::fs::metadata(dir.join(name))
                .and_then(|m| m.modified())
                .ok()
        })
        .max()
}

pub fn unix_ms(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map(|since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or_default()
}

fn dir_id(dir: &Path) -> String {
    dir.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A temporary owner-only file next to `path`, synced, renamed over it.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let parent = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temp = parent.join(format!(".{name}.{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result.with_context(|| format!("Cannot write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_records_round_trip_and_partial_ones_are_not_records() {
        for record in [
            ExitRecord {
                code: Some(3),
                cancelled: false,
            },
            ExitRecord {
                code: None,
                cancelled: true,
            },
        ] {
            assert_eq!(ExitRecord::parse(&record.text()), Some(record));
        }
        assert_eq!(ExitRecord::parse(""), None);
        assert_eq!(ExitRecord::parse("cancelled=1\n"), None);
    }

    #[test]
    fn this_process_has_an_identity_and_a_dead_one_has_none() {
        let me = ProcessIdentity::of(std::process::id()).expect("this process");
        assert!(me.alive());
        let other = ProcessIdentity {
            start: "not-the-start".into(),
            ..me.clone()
        };
        assert!(!other.alive(), "same pid, another start: not ours");
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert!(ProcessIdentity::of(pid).is_none_or(|identity| identity != me));
    }

    #[test]
    fn one_lease_per_run_until_it_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let lease = Lease::try_take(dir.path()).unwrap().expect("free");
        // flock locks belong to the open file description: a second open in
        // this process conflicts, as another process would.
        assert!(Lease::try_take(dir.path()).unwrap().is_none());
        drop(lease);
        // A child that another test forks at that moment holds a copy of the
        // lock file until it execs (the file is close-on-exec): give it a
        // moment rather than flake under a parallel run.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while Lease::try_take(dir.path()).unwrap().is_none() {
            assert!(
                std::time::Instant::now() < deadline,
                "the lease stayed taken"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn manifests_round_trip_with_secrets_masked() {
        let dir = tempfile::tempdir().unwrap();
        let plan = ExecutionPlan {
            root: "/p".into(),
            program: "robot".into(),
            args: vec![
                "--variable".into(),
                "API_TOKEN:s3cret".into(),
                "--variable".into(),
                "ENV:prod".into(),
            ],
            cwd: "/p".into(),
            output_dir: dir.path().join("run-20260101-000000-0001"),
            test_ids: vec!["a".into()],
            scope: Scope::Project,
            selected_suites: vec![],
            filter_expression: String::new(),
            expected_tests: vec![("P.T".into(), "/p/t.robot".into())],
            source_stamps: vec![],
            selection_file: None,
            kind: PlanKind::Run,
            virtual_env: None,
            env: vec![
                ("DB_PASSWORD".into(), Some("hunter2".into())),
                ("A".into(), None),
            ],
            info: RunInfo {
                label: "Whole project".into(),
                ..RunInfo::default()
            },
        };
        let manifest = Manifest::new(&plan, Path::new("/p"), UNIX_EPOCH + Duration::from_secs(5));
        manifest.write(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(MANIFEST)).unwrap();
        assert!(
            !text.contains("s3cret") && !text.contains("hunter2"),
            "{text}"
        );
        let read = Manifest::read(dir.path()).unwrap();
        assert_eq!(read, manifest);
        let back = read.plan.plan(read.info());
        assert!(back.info.restored);
        assert_eq!(back.info.label, "Whole project");
        assert_eq!(back.args[3], "ENV:prod");
        assert_eq!(back.scope, Scope::Project);
        assert_eq!(back.env[1], ("A".to_string(), None));
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.path().join(MANIFEST))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn discovery_classifies_and_skips_other_projects() {
        let history = tempfile::tempdir().unwrap();
        let make = |name: &str, project: &str, leader: Option<ProcessIdentity>, exit: bool| {
            let dir = history.path().join(name);
            std::fs::create_dir(&dir).unwrap();
            let manifest = Manifest {
                format: MANIFEST_FORMAT,
                id: name.into(),
                project: project.into(),
                started_unix_ms: 1_000 + name.len() as u64,
                leader,
                ..Manifest::default()
            };
            manifest.write(&dir).unwrap();
            if exit {
                ExitRecord::default().write_if_missing(&dir).unwrap();
            }
        };
        make(
            "run-20260101-000000-0001",
            "/p",
            ProcessIdentity::of(std::process::id()),
            false,
        );
        make("run-20260101-000000-0002", "/p", None, true);
        make("run-20260101-000000-0003", "/p", None, false);
        make("run-20260101-000000-0004", "/other", None, false);
        let broken = history.path().join("run-20260101-000000-0005");
        std::fs::create_dir(&broken).unwrap();
        std::fs::write(broken.join(MANIFEST), "format = \"x\"").unwrap();
        let runs = scan(history.path(), Path::new("/p")).unwrap();
        let states: Vec<_> = runs
            .iter()
            .map(|run| (run.id.as_str(), run.state.clone()))
            .collect();
        assert_eq!(states.len(), 4, "{states:?}");
        let state = |id: &str| {
            states
                .iter()
                .find(|(name, _)| name.ends_with(id))
                .unwrap()
                .1
                .clone()
        };
        assert_eq!(state("0001"), LiveState::Running);
        assert_eq!(state("0002"), LiveState::Finished);
        assert_eq!(state("0003"), LiveState::Interrupted);
        assert!(matches!(state("0005"), LiveState::Unreadable(_)));
    }

    #[test]
    fn a_run_that_ended_unwatched_is_finalized_into_history() {
        let history = tempfile::tempdir().unwrap();
        let dir = history.path().join("run-20260101-000000-0001");
        std::fs::create_dir(&dir).unwrap();
        let manifest = Manifest {
            format: MANIFEST_FORMAT,
            id: "run-20260101-000000-0001".into(),
            project: "/p".into(),
            started_unix_ms: 1_700_000_000_000,
            label: "Whole project".into(),
            ..Manifest::default()
        };
        manifest.write(&dir).unwrap();
        ExitRecord {
            code: None,
            cancelled: true,
        }
        .write_if_missing(&dir)
        .unwrap();
        std::fs::write(dir.join(STDOUT), "console\n").unwrap();
        finalize(&dir).unwrap();
        let meta = history::read_meta(&dir).unwrap().unwrap();
        assert_eq!(meta.verdict, "cancelled");
        assert_eq!(meta.scope, "Whole project");
        assert_eq!(meta.start_unix_ms, 1_700_000_000_000);
        assert!(!dir.join(MANIFEST).exists() && !dir.join(EXIT).exists());
        assert!(dir.join(STDOUT).exists(), "the console stays");
    }

    #[test]
    fn finalizing_keeps_a_pin_set_while_the_run_was_live() {
        let history = tempfile::tempdir().unwrap();
        let dir = history.path().join("run-20260101-000000-0001");
        std::fs::create_dir(&dir).unwrap();
        let manifest = Manifest {
            format: MANIFEST_FORMAT,
            label: "Whole project".into(),
            ..Manifest::default()
        };
        manifest.write(&dir).unwrap();
        ExitRecord {
            code: Some(0),
            cancelled: false,
        }
        .write_if_missing(&dir)
        .unwrap();
        let pin = RunMeta {
            pinned: true,
            ..RunMeta::default()
        };
        history::write_meta(&dir, &pin).unwrap();
        finalize(&dir).unwrap();
        let meta = history::read_meta(&dir).unwrap().unwrap();
        assert!(meta.pinned);
        assert_eq!(meta.scope, "Whole project", "and the run is recorded");
    }
}
