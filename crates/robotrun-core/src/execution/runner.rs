//! Bounded asynchronous subprocess output and process-group cancellation.
use super::{
    planner::{ExecutionPlan, PlanKind},
    results::{self, RunResults},
};
use anyhow::{Context, Result, bail};
use std::{
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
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
    Finished {
        code: Option<i32>,
        cancelled: bool,
        elapsed: Duration,
        results: std::result::Result<RunResults, String>,
    },
}
pub struct RunHandle {
    pub events: mpsc::Receiver<RunEvent>,
    cancel: Option<oneshot::Sender<()>>,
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
        }
    }
    pub fn request_cancel(&mut self) -> Result<()> {
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
        Ok(())
    }
}
impl Drop for RunHandle {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
    }
}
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
    #[cfg(unix)]
    cmd.process_group(0);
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
    let mut command = Command::new(&plan.program);
    command
        .args(&plan.args)
        .current_dir(&plan.cwd)
        .env_remove("ROBOT_OPTIONS")
        .env_remove("REBOT_OPTIONS")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    if let Some(root) = &plan.virtual_env {
        command
            .env("VIRTUAL_ENV", root)
            .env("PATH", venv_path(root, std::env::var_os("PATH"))?);
    }
    let mut child = command.spawn().with_context(||format!("Cannot launch {:?}; activate your Robot Framework environment or configure its executable",plan.program))?;
    let pid = child.id();
    let stdout = child.stdout.take().context("Missing child stdout")?;
    let stderr = child.stderr.take().context("Missing child stderr")?;
    let (tx, rx) = mpsc::channel(256);
    let (cancel_tx, mut cancel_rx) = oneshot::channel();
    let out = tokio::spawn(pump(stdout, false, tx.clone()));
    let err = tokio::spawn(pump(stderr, true, tx.clone()));
    let group_guard = ProcessGroupGuard(pid);
    tokio::spawn(async move {
        let mut group_guard = group_guard;
        let started = Instant::now();
        let (status, cancelled) = tokio::select! {
            status = child.wait() => (status,false),
            _ = &mut cancel_rx => {
                terminate_group(pid);
                let status = match tokio::time::timeout(Duration::from_secs(2),child.wait()).await {
                    Ok(status)=>status,
                    Err(_)=>{ group_guard.cleanup(); let _ = child.start_kill(); child.wait().await }
                };
                (status,true)
            }
        };
        // Descendants must not outlive the engine, including when a library spawned them.
        // Disarm after cleanup: retaining an old process-group ID during IO/XML
        // processing could kill an unrelated group if the OS reuses that ID.
        group_guard.cleanup();
        // Closed descendants' pipes are drained; abort stuck IO after a short grace period.
        let mut out = out;
        let mut err = err;
        if tokio::time::timeout(Duration::from_secs(2), async {
            let _ = (&mut out).await;
            let _ = (&mut err).await;
        })
        .await
        .is_err()
        {
            out.abort();
            err.abort();
        }
        let mut parsed = if let Err(error) = &status {
            Err(format!("Process error: {error}"))
        } else {
            let output = plan.output_dir.join("output.xml");
            match tokio::task::spawn_blocking(move || results::parse_file(&output)).await {
                Ok(results) => results.map_err(|error| error.to_string()),
                Err(error) => Err(format!("Result parsing task failed: {error}")),
            }
        };
        if !cancelled
            && plan.kind == PlanKind::Run
            && let Ok(results) = &parsed
        {
            let expected: std::collections::HashSet<_> = plan
                .expected_tests
                .iter()
                .map(|(name, source)| (crate::model::normalize(name), source.clone()))
                .collect();
            let actual: std::collections::HashSet<_> = results
                .tests
                .iter()
                .map(|test| {
                    (
                        crate::model::normalize(&test.long_name),
                        test.source.clone().unwrap_or_default(),
                    )
                })
                .collect();
            if actual != expected || results.total() != plan.test_ids.len() {
                parsed = Err(format!(
                    "Execution results differ from the confirmed plan (planned {}, reported {}). Inspect {} before trusting the result mapping",
                    plan.test_ids.len(),
                    results.tests.len(),
                    plan.output_dir.join("output.xml").display()
                ));
            }
        }
        let _ = tx
            .send(RunEvent::Finished {
                code: status.ok().and_then(|s| s.code()),
                cancelled,
                elapsed: started.elapsed(),
                results: parsed,
            })
            .await;
    });
    Ok(RunHandle {
        events: rx,
        cancel: Some(cancel_tx),
    })
}
/// `PATH` for a child run in the environment at `root`: its scripts directory
/// (`bin`, `Scripts` on Windows) first, then `path`.
fn venv_path(root: &Path, path: Option<std::ffi::OsString>) -> Result<std::ffi::OsString> {
    let scripts = root.join(if cfg!(windows) { "Scripts" } else { "bin" });
    let rest = path
        .as_deref()
        .map(std::env::split_paths)
        .into_iter()
        .flatten();
    std::env::join_paths(std::iter::once(scripts).chain(rest))
        .with_context(|| format!("Cannot put {} on PATH", root.display()))
}
async fn pump(mut input: impl AsyncRead + Unpin, stderr: bool, tx: mpsc::Sender<RunEvent>) {
    let mut chunk = [0u8; 4096];
    let mut line = Vec::with_capacity(4096);
    // A carriage return not followed by a newline returns to the start of
    // the line: what follows replaces it, as on a terminal. Robot clears its
    // keyword markers this way before writing a test's status.
    let mut carriage = false;
    loop {
        match input.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                for byte in &chunk[..n] {
                    if std::mem::take(&mut carriage) && *byte != b'\n' {
                        line.clear();
                    }
                    if *byte == b'\r' {
                        carriage = true;
                        continue;
                    }
                    if *byte == 0x08 {
                        // Backspace: the last character goes (markers are ASCII).
                        if line.last().is_some_and(u8::is_ascii) {
                            line.pop();
                        }
                        continue;
                    }
                    if *byte == b'\n' || line.len() >= 8192 {
                        let text =
                            sanitize_output(String::from_utf8_lossy(&line).trim_end_matches('\r'));
                        if tx
                            .send(RunEvent::Output { stderr, line: text })
                            .await
                            .is_err()
                        {
                            return;
                        }
                        line.clear();
                    }
                    if *byte != b'\n' {
                        line.push(*byte);
                    }
                }
                // A read that ends mid-line: show what is there now rather
                // than waiting for the newline (a running test's name).
                if !line.is_empty() {
                    let text =
                        sanitize_output(String::from_utf8_lossy(&line).trim_end_matches('\r'));
                    if tx
                        .send(RunEvent::Partial { stderr, line: text })
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
            }
        }
    }
    if !line.is_empty() {
        let _ = tx
            .send(RunEvent::Output {
                stderr,
                line: sanitize_output(&String::from_utf8_lossy(&line)),
            })
            .await;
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

#[cfg(unix)]
fn terminate_group(pid: Option<u32>) {
    if let Some(pid) = pid {
        unsafe {
            libc::kill(-(pid as i32), libc::SIGTERM);
        }
    }
}
#[cfg(unix)]
fn kill_group(pid: Option<u32>) {
    if let Some(pid) = pid {
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
    }
}
#[cfg(not(unix))]
fn terminate_group(_pid: Option<u32>) {}
#[cfg(windows)]
fn kill_group(pid: Option<u32>) {
    if let Some(pid) = pid {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}
#[cfg(not(any(unix, windows)))]
fn kill_group(_pid: Option<u32>) {}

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
                RunEvent::Finished { .. } => unreachable!(),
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

    #[cfg(unix)]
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
        let scripts = root.join(if cfg!(windows) { "Scripts" } else { "bin" });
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

    #[cfg(unix)]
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
