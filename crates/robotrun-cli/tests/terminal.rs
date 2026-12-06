//! Exercise real raw-mode terminal ownership without depending on an engine.
#![cfg(unix)]
mod common;
use common::{ChildGuard, Pty, assert_restored, demo, wait_for};
use std::{
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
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
    assert!(alive(pid), "c asks first");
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

/// One throwaway home directory shared by every child of this test binary.
fn isolated_home() -> &'static std::path::Path {
    static HOME: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    HOME.get_or_init(|| tempfile::tempdir().unwrap()).path()
}
