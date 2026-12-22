//! Runs, detached from the front-end (ADR 0003 D3): starting one, adopting
//! one, following its console and liveness, stopping it. Also the version
//! probes and console sanitizing.
use super::{
    live,
    planner::{ExecutionPlan, PlanKind},
    results::{self, RunResults, TestResult},
};
use anyhow::{Context, Result, bail};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant, SystemTime},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
    sync::{mpsc, oneshot},
};

#[derive(Debug)]
pub enum RunEvent {
    Output {
        stderr: bool,
        line: String,
    },
    /// The stream's unfinished last line, as it stands. Robot prints a test's
    /// name when the test starts and its `| PASS |` only when it ends, so this
    /// is what says which test is running now. The next `Output` of the
    /// same stream completes (and replaces) it.
    Partial {
        stderr: bool,
        line: String,
    },
    /// The watcher became the run's owner when its owner went away.
    Ownership {
        owner: bool,
    },
    Finished {
        code: Option<i32>,
        cancelled: bool,
        elapsed: Duration,
        results: std::result::Result<RunResults, String>,
    },
}
/// A watched run. Dropping it stops watching and leaves the run running
/// (ADR 0003 D6); `request_cancel` stops the run.
pub struct RunHandle {
    pub events: mpsc::Receiver<RunEvent>,
    cancel: Option<oneshot::Sender<()>>,
    /// The task watching the run; it holds the run's lease while it watches.
    watcher: Option<tokio::task::JoinHandle<()>>,
}
impl RunHandle {
    /// A handle around existing channels, for engine tests with injected launchers.
    #[cfg(test)]
    #[doc(hidden)]
    pub(crate) fn from_parts(
        events: mpsc::Receiver<RunEvent>,
        cancel: oneshot::Sender<()>,
    ) -> RunHandle {
        RunHandle {
            events,
            cancel: Some(cancel),
            watcher: None,
        }
    }
    pub fn request_cancel(&mut self) -> Result<()> {
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
        Ok(())
    }
    /// Stop watching and leave the run going. Returns once the watcher has
    /// let go of the run's lease (at most `DETACH_GRACE`), so a RobotRun that
    /// adopts the run right after owns it, instead of only watching it.
    pub async fn detach(self) {
        let Self {
            events,
            cancel,
            watcher,
        } = self;
        // A closed channel wakes the watcher and ends it without a stop.
        drop(events);
        drop(cancel);
        if let Some(watcher) = watcher {
            let _ = tokio::time::timeout(DETACH_GRACE, watcher).await;
        }
    }
}

/// The run's lease, if nobody owns the run. A lease just let go of can stay
/// taken for a moment: a process another thread forks at that instant holds a
/// copy of the lock file until it execs. So a held lease is tried again for
/// up to 50 ms before the run is only watched (its owner then still records it).
fn take_released_lease(dir: &Path) -> Result<Option<live::Lease>> {
    for _ in 0..10 {
        if let Some(lease) = live::Lease::try_take(dir)? {
            return Ok(Some(lease));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    live::Lease::try_take(dir)
}

/// How long detaching waits for the watcher to let go of the run.
const DETACH_GRACE: Duration = Duration::from_secs(2);
/// Probe only the installed executable; never installs or imports project libraries.
pub async fn check_environment(config: &crate::config::Config) -> Result<String> {
    let (program, prefix) = if let Some(python) = &config.python {
        (python.as_str(), vec!["-m", "robot"])
    } else {
        (config.robot.as_str(), vec![])
    };
    probe_version(program, prefix, "Robot Framework").await
}
/// A merge's program: `python -m robot.rebot` is probed as `python -m robot`
/// (Robot Framework 7), a `rebot` command as itself (Rebot 7, ADR 0002 D6).
async fn check_rebot(plan: &ExecutionPlan) -> Result<String> {
    if plan.args.starts_with(&["-m".into(), "robot.rebot".into()]) {
        probe_version(&plan.program, vec!["-m", "robot"], "Robot Framework").await
    } else {
        probe_version(&plan.program, vec![], "Rebot").await
    }
}
/// Run `<program> <prefix> --version` and accept `<product> 7.x`.
async fn probe_version(program: &str, prefix: Vec<&str>, product: &str) -> Result<String> {
    let mut cmd = Command::new(program);
    cmd.args(prefix)
        .arg("--version")
        .env_remove("ROBOT_OPTIONS")
        .env_remove("REBOT_OPTIONS")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    cmd.process_group(0);
    crate::child_env::apply(cmd.as_std_mut());
    // Python cannot start in a deleted directory (os.getcwd() fails): the
    // desktop app's, inside its install, is gone once a package upgrade
    // replaced it. A relative program keeps the directory it is relative to.
    if std::env::current_dir().is_err() {
        cmd.current_dir(std::env::temp_dir());
    }
    let mut child = cmd.spawn().with_context(||format!("Cannot launch {program:?}. Activate your virtual environment or configure --robot / --python; RobotRun never installs Robot Framework."))?;
    let mut guard = ProcessGroupGuard(child.id());
    let stdout = child
        .stdout
        .take()
        .context("Missing version probe stdout")?;
    let stderr = child
        .stderr
        .take()
        .context("Missing version probe stderr")?;
    let probe = tokio::time::timeout(Duration::from_secs(8), async {
        tokio::try_join!(
            async {
                let status = child
                    .wait()
                    .await
                    .with_context(|| format!("Cannot wait for {product} version probe"));
                guard.cleanup();
                status
            },
            bounded_probe_output(stdout),
            bounded_probe_output(stderr),
        )
    })
    .await
    .with_context(|| format!("{product} version check timed out"))
    .and_then(|result| result);
    guard.cleanup();
    let (status, stdout, stderr) = match probe {
        Ok(output) => output,
        Err(error) => {
            let _ = child.start_kill();
            let _ = child.wait().await;
            return Err(error);
        }
    };
    // Robot --version returns 251 by design.
    let version = format!(
        "{}{}",
        String::from_utf8_lossy(&stdout),
        String::from_utf8_lossy(&stderr)
    );
    if !matches!(status.code(), Some(0 | 251)) {
        bail!(
            "{product} version check failed ({}): {}",
            exit_label(status.code()),
            version.trim()
        );
    }
    if !version.contains(product) {
        bail!("{program:?} did not report {product}: {}", version.trim());
    }
    let major = version
        .split(&format!("{product} "))
        .nth(1)
        .and_then(|s| s.split('.').next())
        .and_then(|s| s.parse::<u32>().ok());
    if major != Some(7) {
        bail!(
            "Supported execution engine is {product} 7.x; found {}",
            version.trim()
        );
    }
    Ok(version.trim().to_owned())
}
/// The wrapper every run executes in (ADR 0003 D3): `sh -c` with
/// `$1` the exit record and the rest Robot's command line, passed as `"$@"`
/// and never interpolated. It waits for Robot (a signal interrupts `wait`,
/// so it waits again until Robot exits), then writes `code=` and
/// `cancelled=` atomically. Stop requests (`TERM` to the process group)
/// reach Robot directly; the wrapper only notes them.
const WRAPPER: &str = r#"exit_file=$1
shift
cancelled=0
trap 'cancelled=1' TERM INT HUP
"$@" &
child=$!
while :; do
  wait "$child"
  code=$?
  kill -0 "$child" 2>/dev/null || break
done
printf 'code=%s\ncancelled=%s\n' "$code" "$cancelled" > "$exit_file.tmp" && mv -f "$exit_file.tmp" "$exit_file"
exit "$code"
"#;

/// How often a watched run's console files and liveness are polled.
const POLL: Duration = Duration::from_millis(50);
/// How long a stop request waits before the process group is killed.
const STOP_GRACE: Duration = Duration::from_secs(2);
/// How long the owner keeps its lease after `Finished` while the session
/// records the run (which removes the manifest).
const RECORD_GRACE: Duration = Duration::from_secs(30);

/// Start a run detached from this process (ADR 0003 D3): Robot runs under
/// the wrapper in its own session, its console goes to files in the run
/// directory, and the run directory's manifest and lease make it findable
/// and ownable by a later RobotRun. Dropping the handle leaves it running;
/// `request_cancel` stops it.
pub async fn start(plan: ExecutionPlan) -> Result<RunHandle> {
    let probe = crate::config::Config {
        robot: plan.program.clone(),
        python: if plan.args.starts_with(&["-m".into(), "robot".into()]) {
            Some(plan.program.clone())
        } else {
            None
        },
        ..Default::default()
    };
    // A merge's tests are the union of its inputs: no sources to revalidate.
    if plan.kind == PlanKind::Run {
        check_environment(&probe).await?;
        super::planner::validate_plan(&plan)?;
    } else {
        check_rebot(&plan).await?;
    }
    if plan.info.restored {
        bail!("A plan read back from a run directory cannot be started again; review the run anew");
    }
    if let Some(parent) = plan.output_dir.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("Cannot create output parent {}", parent.display()))?;
    }
    std::fs::create_dir(&plan.output_dir)
        .with_context(|| format!("Cannot create a fresh run directory {}. Existing artifacts are never overwritten; create a fresh execution plan to rerun", plan.output_dir.display()))?;
    if let Some((path, content)) = &plan.selection_file {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .with_context(|| format!("Cannot create selection manifest {}", path.display()))?;
        file.write_all(content.as_bytes())?;
    }
    let dir = plan.output_dir.clone();
    let lease = live::Lease::try_take(&dir)?
        .context("A fresh run directory is already leased by another RobotRun")?;
    let started_at = SystemTime::now();
    let mut manifest = live::Manifest::new(&plan, &plan.root, started_at);
    manifest.write(&dir)?;
    let console = |name: &str| {
        std::fs::OpenOptions::new()
            .append(true)
            .create_new(true)
            .open(dir.join(name))
            .with_context(|| format!("Cannot create {}", dir.join(name).display()))
    };
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg(WRAPPER)
        .arg("robotrun-run")
        .arg(dir.join(live::EXIT))
        .arg(&plan.program)
        .args(&plan.args)
        .current_dir(&plan.cwd)
        .stdin(Stdio::null())
        .stdout(console(live::STDOUT)?)
        .stderr(console(live::STDERR)?)
        .kill_on_drop(false);
    // A session of its own: no terminal's hangup or Ctrl-C reaches the run,
    // and its process group is the wrapper's pid.
    // SAFETY: `setsid` is async-signal-safe.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    child_environment(command.as_std_mut(), &plan)?;
    let child = command.spawn().with_context(|| {
        format!(
            "Cannot launch {:?}; activate your Robot Framework environment or configure its executable",
            plan.program
        )
    })?;
    let pid = child.id().context("The run's process has no pid")?;
    manifest.leader = Some(
        live::ProcessIdentity::of(pid).unwrap_or(live::ProcessIdentity {
            pid,
            start: String::new(),
        }),
    );
    // Without the leader recorded a later RobotRun would think it interrupted.
    if let Err(error) = manifest.write(&dir) {
        kill_group(Some(pid));
        return Err(error);
    }
    Ok(watch(Watched {
        dir,
        plan,
        pgid: pid,
        leader: manifest.leader,
        child: Some(child),
        lease: Some(lease),
        started: Instant::now(),
        started_at,
        ended_at: None,
    }))
}

/// What adopting a run found (ADR 0003 D5).
#[derive(Clone, Debug)]
pub struct Adopted {
    /// Read back from the manifest (`info.restored`).
    pub plan: ExecutionPlan,
    pub started_unix_ms: u64,
    /// How long the run has been going (or went, when it ended).
    pub elapsed: Duration,
    /// This RobotRun holds the lease: it records the run.
    pub owner: bool,
    /// The run had ended before it was adopted.
    pub ended: bool,
}

/// Watch the run in `dir` that another RobotRun (or this one, before it was
/// restarted) started: the console is replayed from its start, then followed,
/// exactly as for a run this process started.
pub fn adopt(dir: &Path) -> Result<(RunHandle, Adopted)> {
    let manifest = live::Manifest::read(dir)?;
    let state = live::classify(dir, &manifest);
    let lease = take_released_lease(dir)?;
    let leader = manifest.leader.clone();
    let started_at = manifest.started();
    let ended_at = (state != live::LiveState::Running).then(|| {
        live::ExitRecord::read(dir)
            .and_then(|(_, written)| written)
            .unwrap_or_else(SystemTime::now)
    });
    let elapsed = ended_at
        .unwrap_or_else(SystemTime::now)
        .duration_since(started_at)
        .unwrap_or_default();
    let plan = manifest.plan.plan(manifest.info());
    let adopted = Adopted {
        plan: plan.clone(),
        started_unix_ms: manifest.started_unix_ms,
        elapsed,
        owner: lease.is_some(),
        ended: ended_at.is_some(),
    };
    let handle = watch(Watched {
        dir: dir.to_owned(),
        plan,
        pgid: leader.as_ref().map_or(0, |leader| leader.pid),
        leader,
        child: None,
        lease,
        // `elapsed` back from now, so the clock goes on from the manifest's start.
        started: Instant::now()
            .checked_sub(elapsed)
            .unwrap_or_else(Instant::now),
        started_at,
        ended_at,
    });
    Ok((handle, adopted))
}

struct Watched {
    dir: PathBuf,
    plan: ExecutionPlan,
    /// The wrapper's pid, which is its process group's (0: unknown).
    pgid: u32,
    leader: Option<live::ProcessIdentity>,
    /// Set for a run this process started: its exit is `wait`ed for.
    child: Option<tokio::process::Child>,
    lease: Option<live::Lease>,
    started: Instant,
    started_at: SystemTime,
    /// When an adopted run had already ended.
    ended_at: Option<SystemTime>,
}

fn watch(watched: Watched) -> RunHandle {
    let (tx, rx) = mpsc::channel(256);
    let (cancel_tx, cancel_rx) = oneshot::channel();
    let watcher = tokio::spawn(watch_run(watched, tx, cancel_rx));
    RunHandle {
        events: rx,
        cancel: Some(cancel_tx),
        watcher: Some(watcher),
    }
}

/// Follow the console files until the run ends, then report `Finished`. A
/// closed channel (the handle was dropped: the front-end detached) ends the
/// watch and leaves the run alone.
async fn watch_run(mut run: Watched, tx: mpsc::Sender<RunEvent>, cancel: oneshot::Receiver<()>) {
    let mut out = Tail::new(run.dir.join(live::STDOUT), false);
    let mut err = Tail::new(run.dir.join(live::STDERR), true);
    let mut cancel = Some(cancel);
    let mut stopping: Option<Instant> = None;
    let mut killed = false;
    let mut status = None;
    let pgid = (run.pgid > 1).then_some(run.pgid);
    loop {
        if !out.follow(&tx).await || !err.follow(&tx).await || tx.is_closed() {
            return;
        }
        let ended = match &mut run.child {
            Some(child) => match child.try_wait() {
                Ok(Some(exit)) => {
                    status = Some(exit);
                    true
                }
                Ok(None) => false,
                Err(_) => true,
            },
            None => {
                run.dir.join(live::EXIT).exists()
                    || !run
                        .leader
                        .as_ref()
                        .is_some_and(|leader| leader.alive() || leader.group_alive())
            }
        };
        if ended {
            break;
        }
        if let Some(since) = stopping
            && !killed
            && since.elapsed() >= STOP_GRACE
        {
            kill_group(pgid);
            killed = true;
        }
        tokio::select! {
            _ = tokio::time::sleep(POLL) => {}
            requested = async { cancel.as_mut().expect("guarded").await }, if cancel.is_some() => {
                cancel = None;
                // A dropped handle closes the channel: that is a detach, not a stop.
                if requested.is_ok() && stopping.is_none() {
                    terminate_group(pgid);
                    stopping = Some(Instant::now());
                }
            }
        }
    }
    // Everything Robot wrote before it exited, then what a library left behind goes.
    let _ = out.follow(&tx).await && err.follow(&tx).await;
    for tail in [&mut out, &mut err] {
        if let Some(line) = tail.splitter.finish() {
            let _ = tx
                .send(RunEvent::Output {
                    stderr: tail.stderr,
                    line,
                })
                .await;
        }
    }
    if pgid.is_some_and(live::group_alive) {
        kill_group(pgid);
    }
    let record = match live::ExitRecord::read(&run.dir) {
        Some((record, _)) => record,
        None => {
            // The wrapper was killed before it could write (or the machine
            // stopped): record what is known, so the run reads as ended.
            let record = live::ExitRecord {
                code: status.and_then(|status: std::process::ExitStatus| status.code()),
                cancelled: stopping.is_some(),
            };
            let _ = record.write_if_missing(&run.dir);
            record
        }
    };
    let cancelled = record.cancelled || stopping.is_some();
    let elapsed = match run.ended_at {
        Some(ended) => ended.duration_since(run.started_at).unwrap_or_default(),
        None => run.started.elapsed(),
    };
    let output = run.dir.join("output.xml");
    let parsed = match tokio::task::spawn_blocking(move || results::parse_file(&output)).await {
        Ok(results) => results.map_err(|error| error.to_string()),
        Err(error) => Err(format!("Result parsing task failed: {error}")),
    };
    let parsed = reconcile(&run.plan, cancelled, parsed);
    // A watcher that did not own the run owns it now if its owner is gone
    // and nobody recorded it yet.
    if run.lease.is_none()
        && let Ok(Some(lease)) = live::Lease::try_take(&run.dir)
        && run.dir.join(live::MANIFEST).exists()
    {
        run.lease = Some(lease);
        let _ = tx.send(RunEvent::Ownership { owner: true }).await;
    }
    let _ = tx
        .send(RunEvent::Finished {
            code: record.code,
            cancelled,
            elapsed,
            results: parsed,
        })
        .await;
    // The owner keeps the lease while the session records the run (that
    // removes the manifest), so no other watcher records it too.
    if run.lease.is_some() {
        let held = Instant::now();
        while run.dir.join(live::MANIFEST).exists() && held.elapsed() < RECORD_GRACE {
            tokio::time::sleep(POLL * 2).await;
        }
    }
}

/// Results that do not match the plan are an error, not a mapping. A test
/// whose name Robot resolves has a name the plan cannot know: such tests are
/// checked by how many their file reported.
fn reconcile(
    plan: &ExecutionPlan,
    cancelled: bool,
    parsed: std::result::Result<RunResults, String>,
) -> std::result::Result<RunResults, String> {
    if cancelled || plan.kind != PlanKind::Run {
        return parsed;
    }
    let Ok(results) = &parsed else {
        return parsed;
    };
    fn source(test: &TestResult) -> &Path {
        test.source.as_deref().unwrap_or(Path::new(""))
    }
    let (resolved, literal): (Vec<_>, Vec<_>) =
        (plan.expected_tests.iter()).partition(|(name, _)| crate::model::resolved_by_robot(name));
    let expected: HashSet<_> = (literal.iter())
        .map(|(name, source)| (crate::model::normalize(name), source.as_path()))
        .collect();
    let resolved: HashSet<_> = (resolved.iter())
        .map(|(_, source)| source.as_path())
        .collect();
    let actual: HashSet<_> = (results.tests.iter())
        .map(|test| (crate::model::normalize(&test.long_name), source(test)))
        .collect();
    let names_match = expected.is_subset(&actual)
        && (actual.difference(&expected)).all(|(_, source)| resolved.contains(source));
    let mut per_file: HashMap<&Path, isize> = HashMap::new();
    for (_, source) in &plan.expected_tests {
        *per_file.entry(source).or_default() += 1;
    }
    for test in &results.tests {
        *per_file.entry(source(test)).or_default() -= 1;
    }
    let counts_match = per_file.values().all(|&left| left == 0);
    if !names_match || !counts_match || results.total() != plan.test_ids.len() {
        return Err(format!(
            "Execution results differ from the confirmed plan (planned {}, reported {}). Inspect {} before trusting the result mapping",
            plan.test_ids.len(),
            results.tests.len(),
            plan.output_dir.join("output.xml").display()
        ));
    }
    parsed
}

/// One console file, followed from where it was last read.
struct Tail {
    path: PathBuf,
    // Regular-file reads do not block for long: read in place.
    file: Option<std::fs::File>,
    splitter: LineSplitter,
    stderr: bool,
}

impl Tail {
    fn new(path: PathBuf, stderr: bool) -> Self {
        Self {
            path,
            file: None,
            splitter: LineSplitter::default(),
            stderr,
        }
    }
    /// Send what was written since the last call; `false` once the
    /// receiver is gone.
    async fn follow(&mut self, tx: &mpsc::Sender<RunEvent>) -> bool {
        if self.file.is_none() {
            match std::fs::File::open(&self.path) {
                Ok(file) => self.file = Some(file),
                Err(_) => return !tx.is_closed(),
            }
        }
        let file = self.file.as_mut().expect("opened above");
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            let read = match std::io::Read::read(file, &mut chunk) {
                Ok(0) | Err(_) => return true,
                Ok(read) => read,
            };
            let (lines, partial) = self.splitter.feed(&chunk[..read]);
            for line in lines {
                let stderr = self.stderr;
                if tx.send(RunEvent::Output { stderr, line }).await.is_err() {
                    return false;
                }
            }
            if let Some(line) = partial {
                let stderr = self.stderr;
                if tx.send(RunEvent::Partial { stderr, line }).await.is_err() {
                    return false;
                }
            }
            if read < chunk.len() {
                return true;
            }
        }
    }
}

/// Splits console bytes into lines as a terminal shows them.
#[derive(Debug, Default)]
pub(crate) struct LineSplitter {
    line: Vec<u8>,
    carriage: bool,
}

impl LineSplitter {
    /// The lines `bytes` complete, and the unfinished last line as it stands.
    pub(crate) fn feed(&mut self, bytes: &[u8]) -> (Vec<String>, Option<String>) {
        let mut lines = vec![];
        for byte in bytes {
            // A carriage return not followed by a newline returns to the start
            // of the line: what follows replaces it, as on a terminal. Robot
            // clears its keyword markers this way before writing a status.
            if std::mem::take(&mut self.carriage) && *byte != b'\n' {
                self.line.clear();
            }
            if *byte == b'\r' {
                self.carriage = true;
                continue;
            }
            if *byte == 0x08 {
                // Backspace: the last character goes (markers are ASCII).
                if self.line.last().is_some_and(u8::is_ascii) {
                    self.line.pop();
                }
                continue;
            }
            if *byte == b'\n' || self.line.len() >= 8192 {
                lines.push(sanitize_output(
                    String::from_utf8_lossy(&self.line).trim_end_matches('\r'),
                ));
                self.line.clear();
            }
            if *byte != b'\n' {
                self.line.push(*byte);
            }
        }
        // A read that ends mid-line: show what is there now rather than
        // waiting for the newline (a running test's name).
        let partial = (!self.line.is_empty())
            .then(|| sanitize_output(String::from_utf8_lossy(&self.line).trim_end_matches('\r')));
        (lines, partial)
    }
    /// The unfinished last line, once nothing more comes.
    pub(crate) fn finish(&mut self) -> Option<String> {
        let line = std::mem::take(&mut self.line);
        (!line.is_empty()).then(|| sanitize_output(&String::from_utf8_lossy(&line)))
    }
}
/// The child's environment, in precedence order: RobotRun's own environment
/// without the app directory's launcher variables, then the plan's overrides,
/// then what RobotRun manages (`ROBOT_OPTIONS`/`REBOT_OPTIONS` removed, the
/// selected environment's `VIRTUAL_ENV` and `bin` first on the resulting `PATH`).
pub(crate) fn child_environment(
    command: &mut std::process::Command,
    plan: &ExecutionPlan,
) -> Result<()> {
    crate::child_env::apply(command);
    let mut path = crate::child_env::var("PATH");
    for (name, value) in &plan.env {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
        if name == "PATH" {
            path = value.as_ref().map(std::ffi::OsString::from);
        }
    }
    command
        .env_remove("ROBOT_OPTIONS")
        .env_remove("REBOT_OPTIONS");
    if let Some(root) = &plan.virtual_env {
        command
            .env("VIRTUAL_ENV", root)
            .env("PATH", venv_path(root, path)?);
    }
    Ok(())
}

/// `PATH` for a child run in the environment at `root`: its `bin` directory
/// first, then `path`.
pub(crate) fn venv_path(
    root: &Path,
    path: Option<std::ffi::OsString>,
) -> Result<std::ffi::OsString> {
    let scripts = root.join("bin");
    let rest = path
        .as_deref()
        .map(std::env::split_paths)
        .into_iter()
        .flatten();
    std::env::join_paths(std::iter::once(scripts).chain(rest))
        .with_context(|| format!("Cannot put {} on PATH", root.display()))
}
/// `LineSplitter` over a stream: the console of a test, of a probe.
#[cfg(test)]
async fn pump(mut input: impl AsyncRead + Unpin, stderr: bool, tx: mpsc::Sender<RunEvent>) {
    let mut chunk = [0u8; 4096];
    let mut splitter = LineSplitter::default();
    loop {
        match input.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let (lines, partial) = splitter.feed(&chunk[..n]);
                for line in lines {
                    if tx.send(RunEvent::Output { stderr, line }).await.is_err() {
                        return;
                    }
                }
                if let Some(line) = partial
                    && tx.send(RunEvent::Partial { stderr, line }).await.is_err()
                {
                    return;
                }
            }
        }
    }
    if let Some(line) = splitter.finish() {
        let _ = tx.send(RunEvent::Output { stderr, line }).await;
    }
}
// Console colors and hyperlinks may be forced on even when Robot writes to a
// pipe. Keep their visible text, without exposing terminal control sequences.
fn sanitize_output(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        let sequence = if c == '\u{1b}' {
            chars.next()
        } else {
            match c {
                '\u{9b}' => Some('['),
                '\u{9d}' => Some(']'),
                '\u{90}' | '\u{98}' | '\u{9e}' | '\u{9f}' => Some('P'),
                _ => None,
            }
        };
        match sequence {
            Some('[') => {
                for code in chars.by_ref() {
                    if ('@'..='~').contains(&code) {
                        break;
                    }
                }
            }
            Some(']' | 'P' | 'X' | '^' | '_') => {
                let mut escaped = false;
                for code in chars.by_ref() {
                    if code == '\u{7}' || code == '\u{9c}' || (escaped && code == '\\') {
                        break;
                    }
                    escaped = code == '\u{1b}';
                }
            }
            Some(intermediate) if (' '..='/').contains(&intermediate) => {
                for code in chars.by_ref() {
                    if ('0'..='~').contains(&code) {
                        break;
                    }
                }
            }
            Some(_) => {}
            None if c != '\u{1b}' && (!c.is_control() || c == '\t') => output.push(c),
            None => {}
        }
    }
    output
}

fn terminate_group(pid: Option<u32>) {
    if let Some(pid) = pid {
        unsafe {
            libc::kill(-(pid as i32), libc::SIGTERM);
        }
    }
}
/// SIGKILL a process group, then once more shortly after: on macOS a process
/// the group forks at that instant can miss the first signal (Linux restarts
/// such a fork), as a version probe's `sleep` did in CI. The group's id is not
/// handed to another process that soon: pids are given out in order.
pub(crate) fn kill_group(pid: Option<u32>) {
    let Some(pid) = pid else {
        return;
    };
    let group = -(pid as i32);
    // SAFETY: plain syscalls; the negative pid addresses the group.
    unsafe {
        libc::kill(group, libc::SIGKILL);
    }
    let _ = std::thread::Builder::new()
        .name("robotrun-kill-group".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            unsafe {
                libc::kill(group, libc::SIGKILL);
            }
        });
}

// Killing on task drop covers panic/runtime shutdown as well as requested cancellation.
struct ProcessGroupGuard(Option<u32>);
impl ProcessGroupGuard {
    fn cleanup(&mut self) {
        kill_group(self.0.take());
    }
}
impl Drop for ProcessGroupGuard {
    fn drop(&mut self) {
        self.cleanup();
    }
}

pub fn artifact_paths(output_dir: &Path) -> [std::path::PathBuf; 3] {
    [
        output_dir.join("output.xml"),
        output_dir.join("log.html"),
        output_dir.join("report.html"),
    ]
}

// Version probes have the same bounded-memory requirement as live output. A
// broken wrapper must not allocate without limit before the timeout expires.
async fn bounded_probe_output(input: impl AsyncRead + Unpin) -> Result<Vec<u8>> {
    const MAX_BYTES: usize = 32 * 1024;
    let mut output = Vec::new();
    input
        .take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut output)
        .await?;
    if output.len() > MAX_BYTES {
        bail!("Robot Framework version output exceeded {MAX_BYTES} bytes");
    }
    Ok(output)
}

/// How a process ended, for messages: `exit 127`, or `killed by signal`
/// when it has no exit code.
fn exit_label(code: Option<i32>) -> String {
    match code {
        Some(code) => format!("exit {code}"),
        None => "killed by signal".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_carriage_return_rewrites_the_line_as_a_terminal_would() {
        // Robot's keyword markers, then the line cleared and rewritten.
        let input: &[u8] =
            b"One    \x1b[32m.\x1b[0m\x1b[32m.\x1b[0m\r       \rOne    | PASS |\r\nab\x08c\n";
        let (tx, mut rx) = mpsc::channel(64);
        pump(input, false, tx).await;
        let mut events = vec![];
        while let Some(event) = rx.recv().await {
            events.push(match event {
                RunEvent::Output { line, .. } => format!("line {line}"),
                RunEvent::Partial { line, .. } => format!("partial {line}"),
                RunEvent::Finished { .. } | RunEvent::Ownership { .. } => unreachable!(),
            });
        }
        assert_eq!(
            events,
            ["line One    | PASS |", "line ac"],
            "one read: no partial line in between"
        );
    }

    #[tokio::test]
    async fn markers_show_as_they_arrive() {
        let (reader, mut writer) = tokio::io::duplex(64);
        let (tx, mut rx) = mpsc::channel(64);
        let task = tokio::spawn(pump(reader, false, tx));
        use tokio::io::AsyncWriteExt;
        for chunk in [&b"Two    "[..], b"\x1b[32m.\x1b[0m", b"\x1b[31mF\x1b[0m"] {
            writer.write_all(chunk).await.unwrap();
            let Some(RunEvent::Partial { line, .. }) = rx.recv().await else {
                panic!("a partial line");
            };
            assert!(line.starts_with("Two"), "{line}");
        }
        drop(writer);
        task.await.unwrap();
        let Some(RunEvent::Output { line, .. }) = rx.recv().await else {
            panic!("the last line");
        };
        assert_eq!(line, "Two    .F");
    }

    #[test]
    fn exits_read_as_words_not_debug_values() {
        assert_eq!(exit_label(Some(127)), "exit 127");
        assert_eq!(exit_label(None), "killed by signal");
    }

    #[tokio::test]
    async fn a_failed_version_check_names_the_exit_code_plainly() {
        let temp = tempfile::tempdir().unwrap();
        let engine = temp.path().join("robot");
        std::fs::write(
            &engine,
            "#!/bin/sh\necho 'robot: command not found' >&2\nexit 127\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o755)).unwrap();
        let config = crate::config::Config {
            robot: engine.to_string_lossy().into_owned(),
            ..Default::default()
        };
        let error = check_environment(&config).await.unwrap_err().to_string();
        assert!(error.contains("version check failed (exit 127)"), "{error}");
        assert!(!error.contains("Some("), "{error}");
    }

    #[test]
    fn live_output_preserves_text_without_terminal_control_sequences() {
        assert_eq!(
            sanitize_output(
                "\x1b[31mFAIL\x1b[0m \x1b]8;;https://example.test\x1b\\log.html\x1b]8;;\x1b\\\tmessage\r\x08\0"
            ),
            "FAIL log.html\tmessage"
        );
        assert_eq!(
            sanitize_output("Before\x1b]0;window title\x07 after"),
            "Before after"
        );
        assert_eq!(sanitize_output("\u{9b}32mPASS\u{9b}0m"), "PASS");
        assert_eq!(sanitize_output("Visible\x1b[31;"), "Visible");
    }

    #[test]
    fn a_virtual_env_puts_its_scripts_directory_first_on_path() {
        let root = Path::new("venv");
        let scripts = root.join("bin");
        let path = std::env::join_paths([Path::new("a"), Path::new("b")]).unwrap();
        let joined = venv_path(root, Some(path)).unwrap();
        assert_eq!(
            std::env::split_paths(&joined).collect::<Vec<_>>(),
            [scripts.clone(), "a".into(), "b".into()]
        );
        let alone = venv_path(root, None).unwrap();
        assert_eq!(std::env::split_paths(&alone).collect::<Vec<_>>(), [scripts]);
    }

    #[tokio::test]
    async fn version_probe_output_is_bounded() {
        let error = bounded_probe_output(tokio::io::repeat(b'x'))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("exceeded 32768 bytes"));
    }

    #[tokio::test]
    async fn existing_artifacts_are_never_reused_or_overwritten() {
        use std::{collections::HashSet, fs, os::unix::fs::PermissionsExt};
        let temp = tempfile::tempdir().unwrap();
        let engine = temp.path().join("fake-robot");
        let marker = temp.path().join("execution-started");
        fs::write(&engine, format!("#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'Robot Framework 7.5.1'; exit 251; fi\ntouch '{}'\n", marker.display())).unwrap();
        fs::set_permissions(&engine, fs::Permissions::from_mode(0o755)).unwrap();
        let suite = temp.path().join("suite.robot");
        fs::write(&suite, "*** Test Cases ***\nOne\n    No Operation\n").unwrap();
        let project = crate::discovery::discover(&suite, true).unwrap();
        let config = crate::config::Config {
            robot: engine.to_string_lossy().into_owned(),
            output_dir: temp.path().join("output"),
            ..Default::default()
        };
        let plan = super::super::planner::plan(
            &project,
            &config,
            &HashSet::new(),
            &crate::filter::CompiledFilter::default(),
            super::super::planner::Scope::Project,
        )
        .unwrap();
        fs::create_dir_all(&plan.output_dir).unwrap();
        let output = plan.output_dir.join("output.xml");
        fs::write(&output, "Earlier artifacts").unwrap();
        let error = start(plan)
            .await
            .err()
            .expect("existing run directory should be rejected");
        assert!(error.to_string().contains("never overwritten"));
        assert_eq!(fs::read_to_string(output).unwrap(), "Earlier artifacts");
        assert!(!marker.exists());
    }
}
