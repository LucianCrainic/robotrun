//! Exercise real raw-mode terminal ownership without depending on an engine.
mod common;
use common::{ChildGuard, Pty, assert_restored, demo, wait_for};
use std::{
    ffi::CString,
    io::Write,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt, process::ExitStatusExt},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

fn alive(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}
/// Read a PID file written with an atomic rename; None until it exists.
fn read_pid(path: &Path) -> Option<i32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}
/// A fake engine: `--version` reports Robot 7 (after a slow, recorded probe once
/// `probe.armed` exists); a run records its PID and sleeps in place.
struct FakeEngine {
    dir: tempfile::TempDir,
}
impl FakeEngine {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name).display().to_string();
        let script = format!(
            "#!/bin/sh\n\
             if [ \"$1\" = \"--version\" ]; then\n\
             \x20 if [ -e '{armed}' ]; then echo $$ > '{probe}.tmp'; mv '{probe}.tmp' '{probe}'; sleep 5; fi\n\
             \x20 echo 'Robot Framework 7.5.1'\n\
             \x20 exit 251\n\
             fi\n\
             echo $$ > '{run}.tmp'\n\
             mv '{run}.tmp' '{run}'\n\
             exec sleep 30\n",
            armed = path("probe.armed"),
            probe = path("probe.pid"),
            run = path("run.pid"),
        );
        let engine = dir.path().join("fake-robot");
        std::fs::write(&engine, script).unwrap();
        std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self { dir }
    }
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
    /// robotrun on the demo, with this engine and artifacts kept in the tempdir.
    fn launch(&self, pty: &Pty) -> ChildGuard {
        pty.spawn(
            isolated_home(),
            [
                demo().into_os_string(),
                "--robot".into(),
                self.path("fake-robot").into_os_string(),
                "--output-dir".into(),
                self.path("out").into_os_string(),
            ],
        )
    }
}

#[test]
fn real_terminal_navigation_input_and_exit_restore_raw_mode() {
    let mut pty = Pty::open();
    let before = pty.termios();
    let mut child = pty.spawn(
        isolated_home(),
        [
            demo().into_os_string(),
            "--robot".into(),
            "robotrun-missing-terminal-test-engine".into(),
        ],
    );
    let mut transcript = String::new();
    wait_for(&mut pty.master, &mut transcript, "EXPLORER");
    pty.master.write_all(b"?").unwrap();
    // Consume a redraw without searching contiguous strings: Ratatui emits
    // cell diffs that can split any label around unchanged characters.
    pty.pump(Duration::from_millis(250));
    pty.master.write_all(b"?/q\r").unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        child.0.try_wait().unwrap().is_none(),
        "q inside search must not quit"
    );
    pty.master.write_all(b"q").unwrap();
    let status = pty.wait_exit(&mut child, Duration::from_secs(10));
    assert!(status.success());
    assert_restored(&before, &pty.termios());
}

/// Select every test, open the review and start the run.
fn start_run(pty: &mut Pty) {
    pty.send(b"a");
    pty.send(b"r");
    pty.send(b"\r");
}

/// The stop dialog is on screen (its question and the footer's pill).
fn wait_stop_dialog(pty: &mut Pty) {
    pty.wait_screen(Duration::from_secs(10), "the stop dialog", |screen| {
        screen.footer().contains("CANCEL")
            && screen.has_row_with(&["Terminate the active Robot Framework process group?"])
    });
}

#[test]
fn quitting_during_an_active_run_reaps_the_engine_and_restores_the_terminal() {
    let engine = FakeEngine::new();
    let mut pty = Pty::open();
    let before = pty.termios();
    let mut child = engine.launch(&pty);
    wait_for(&mut pty.master, &mut String::new(), "EXPLORER");
    start_run(&mut pty);
    let pidfile = engine.path("run.pid");
    let pid = pty.wait_until(Duration::from_secs(10), "the engine to start", || {
        read_pid(&pidfile)
    });
    assert!(alive(pid));
    pty.send(b"q"); // opens the stop dialog
    wait_stop_dialog(&mut pty);
    assert!(child.0.try_wait().unwrap().is_none(), "q asks first");
    assert!(alive(pid));
    pty.master.write_all(b"\r").unwrap();
    let status = pty.wait_exit(&mut child, Duration::from_secs(10));
    assert!(status.success(), "{status:?}");
    pty.wait_until(Duration::from_secs(3), "the engine to be reaped", || {
        (!alive(pid)).then_some(())
    });
    assert_restored(&before, &pty.termios());
}

#[test]
fn cancelling_during_launch_kills_the_version_probe() {
    let engine = FakeEngine::new();
    let mut pty = Pty::open();
    let before = pty.termios();
    let mut child = engine.launch(&pty);
    // The startup environment check has finished once the TUI draws.
    wait_for(&mut pty.master, &mut String::new(), "EXPLORER");
    std::fs::write(engine.path("probe.armed"), "").unwrap();
    start_run(&mut pty);
    let probe = engine.path("probe.pid");
    let pid = pty.wait_until(Duration::from_secs(10), "the version probe", || {
        read_pid(&probe)
    });
    assert!(alive(pid));
    pty.send(b"c"); // opens the stop dialog
    wait_stop_dialog(&mut pty);
    assert!(alive(pid), "c asks first");
    assert!(child.0.try_wait().unwrap().is_none());
    pty.master.write_all(b"\r").unwrap();
    pty.wait_until(Duration::from_secs(3), "the probe to die", || {
        (!alive(pid)).then_some(())
    });
    // Its process group, including the `sleep`, goes as well (SIGKILL is asynchronous).
    pty.wait_until(Duration::from_secs(3), "the probe's group to die", || {
        (unsafe { libc::kill(-pid, 0) } != 0).then_some(())
    });
    pty.pump(Duration::from_secs(1));
    assert!(!engine.path("run.pid").exists(), "the run never started");
    assert!(!engine.path("out").exists(), "no run directory was created");
    assert!(
        child.0.try_wait().unwrap().is_none(),
        "cancelling a launch does not quit"
    );
    pty.send(b"q");
    let status = pty.wait_exit(&mut child, Duration::from_secs(10));
    assert!(status.success(), "{status:?}");
    assert_restored(&before, &pty.termios());
}

#[test]
fn quitting_with_ctrl_c_during_a_run_reaps_the_engine() {
    let engine = FakeEngine::new();
    let mut pty = Pty::open();
    let before = pty.termios();
    let mut child = engine.launch(&pty);
    wait_for(&mut pty.master, &mut String::new(), "EXPLORER");
    start_run(&mut pty);
    let pidfile = engine.path("run.pid");
    let pid = pty.wait_until(Duration::from_secs(10), "the engine to start", || {
        read_pid(&pidfile)
    });
    pty.send(b"\x03"); // Ctrl+C opens the stop dialog during a run
    wait_stop_dialog(&mut pty);
    assert!(child.0.try_wait().unwrap().is_none(), "Ctrl+C asks first");
    assert!(alive(pid));
    pty.master.write_all(b"y").unwrap();
    let status = pty.wait_exit(&mut child, Duration::from_secs(10));
    assert!(status.success(), "{status:?}");
    pty.wait_until(Duration::from_secs(3), "the engine to be reaped", || {
        (!alive(pid)).then_some(())
    });
    assert_restored(&before, &pty.termios());
}

#[test]
fn a_terminating_signal_during_a_run_leaves_it_running_for_the_next_robotrun() {
    for signal in [libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT] {
        let engine = FakeEngine::new();
        let mut pty = Pty::open();
        let before = pty.termios();
        let mut child = engine.launch(&pty);
        wait_for(&mut pty.master, &mut String::new(), "EXPLORER");
        start_run(&mut pty);
        let pidfile = engine.path("run.pid");
        let pid = pty.wait_until(Duration::from_secs(10), "the engine to start", || {
            read_pid(&pidfile)
        });
        assert!(alive(pid));
        let robotrun = i32::try_from(child.0.id()).unwrap();
        assert_eq!(unsafe { libc::kill(robotrun, signal) }, 0);
        let status = pty.wait_exit(&mut child, Duration::from_secs(15));
        // The conventional status of a signal handled, not a death by it.
        assert_eq!(status.signal(), None, "{signal}: {status:?}");
        assert_eq!(status.code(), Some(128 + signal), "{status:?}");
        assert_restored(&before, &pty.termios());
        // The run goes on in a session of its own (ADR 0003 D6) ...
        assert!(alive(pid), "{signal}: the run was stopped");

        // ... and the next RobotRun reconnects to it, and can stop it.
        let mut pty = Pty::open();
        let mut child = engine.launch(&pty);
        pty.wait_screen(Duration::from_secs(15), "the reconnection", |screen| {
            screen.text().contains("Reconnected")
        });
        pty.send(b"q");
        pty.wait_screen(Duration::from_secs(5), "the stop dialog", |screen| {
            screen.text().contains("leave it running")
        });
        pty.send(b"\r");
        let status = pty.wait_exit(&mut child, Duration::from_secs(15));
        assert_eq!(status.code(), Some(0), "{status:?}");
        pty.wait_until(Duration::from_secs(3), "the engine to be reaped", || {
            (!alive(pid)).then_some(())
        });
    }
}

#[test]
fn bracketed_paste_reaches_the_search_only_and_ends_with_the_session() {
    let mut pty = Pty::open();
    let before = pty.termios();
    let mut child = pty.spawn(
        isolated_home(),
        [
            demo().into_os_string(),
            "--robot".into(),
            "robotrun-missing-terminal-test-engine".into(),
        ],
    );
    let mut transcript = String::new();
    wait_for(&mut pty.master, &mut transcript, "EXPLORER");
    assert!(transcript.contains("\x1b[?2004h"), "bracketed paste is on");
    pty.screen.feed(transcript.as_bytes());
    // Outside a text field a paste is ignored: no `q` quits, no `?` helps.
    pty.send(b"\x1b[200~q?/\x1b[201~");
    pty.pump(Duration::from_millis(300));
    assert!(child.0.try_wait().unwrap().is_none(), "a pasted q quit");
    assert!(
        pty.screen.footer().contains("EXPLORER"),
        "{}",
        pty.screen.text()
    );
    // In the search it is text, `q` included.
    pty.send(b"/");
    pty.send(b"\x1b[200~TC0q\x1b[201~");
    pty.wait_screen(Duration::from_secs(5), "the pasted search", |screen| {
        screen.footer().contains("SEARCH") && screen.text().contains("search: TC0q")
    });
    pty.send(b"\r");
    pty.master.write_all(b"q").unwrap();
    let (status, raw) = pty.exit_output(&mut child, Duration::from_secs(10));
    assert!(status.success());
    let raw = String::from_utf8_lossy(&raw);
    assert!(raw.contains("\x1b[?2004l"), "bracketed paste is off again");
    assert_restored(&before, &pty.termios());
}

#[test]
fn quitting_does_not_wait_for_blocking_work_that_never_ends() {
    // A history entry whose sidecar is a FIFO: the scan's blocking read never
    // returns, and Tokio cannot abort a blocking task.
    let project = tempfile::tempdir().unwrap();
    std::fs::write(
        project.path().join("Steady.robot"),
        "*** Test Cases ***\nSteady\n    No Operation\n",
    )
    .unwrap();
    let run = project.path().join(".robotrun/results/run-stuck");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(run.join("output.xml"), "<robot/>").unwrap();
    let fifo = CString::new(run.join("robotrun-run.toml").as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    let mut pty = Pty::open();
    let before = pty.termios();
    let mut child = pty.spawn(
        isolated_home(),
        [
            project.path().as_os_str().to_owned(),
            "--robot".into(),
            "robotrun-missing-terminal-test-engine".into(),
        ],
    );
    wait_for(&mut pty.master, &mut String::new(), "EXPLORER");
    pty.pump(Duration::from_millis(300));
    let quit = Instant::now();
    pty.master.write_all(b"q").unwrap();
    // Shutdown waits 2 s for jobs, the runtime 1 s for blocking threads.
    let status = pty.wait_exit(&mut child, Duration::from_secs(10));
    assert!(status.success(), "{status:?}");
    assert!(
        quit.elapsed() < Duration::from_secs(8),
        "{:?}",
        quit.elapsed()
    );
    assert_restored(&before, &pty.termios());
}

/// One throwaway home directory shared by every child of this test binary.
fn isolated_home() -> &'static std::path::Path {
    static HOME: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    HOME.get_or_init(|| tempfile::tempdir().unwrap()).path()
}
