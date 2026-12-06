//! Exercise real raw-mode terminal ownership without depending on an engine.
#![cfg(unix)]
use std::{
    ffi::OsStr,
    fs::File,
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::PermissionsExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};
struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
/// A pseudo-terminal: the child owns the slave, the test plays the terminal.
struct Pty {
    master: File,
    slave: File,
}
impl Pty {
    fn open() -> Self {
        let mut master_fd = 0;
        let mut slave_fd = 0;
        let mut size = libc::winsize {
            ws_row: 32,
            ws_col: 120,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // openpty returns independent owned descriptors, transferred to File below.
        assert_eq!(
            unsafe {
                libc::openpty(
                    &mut master_fd,
                    &mut slave_fd,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    // `*const` on Linux, `*mut` on macOS: a raw `*mut` fits both.
                    &raw mut size,
                )
            },
            0
        );
        let master = unsafe { File::from_raw_fd(master_fd) };
        let slave = unsafe { File::from_raw_fd(slave_fd) };
        assert_ne!(
            unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) },
            -1
        );
        Self { master, slave }
    }
    fn termios(&self) -> libc::termios {
        let mut termios = unsafe { std::mem::zeroed::<libc::termios>() };
        assert_eq!(
            unsafe { libc::tcgetattr(self.slave.as_raw_fd(), &mut termios) },
            0
        );
        termios
    }
    fn spawn<I: AsRef<OsStr>>(&self, args: impl IntoIterator<Item = I>) -> ChildGuard {
        let child = Command::new(env!("CARGO_BIN_EXE_robotrun"))
            .args(args)
            .env("TERM", "xterm-256color")
            // Never read the developer's config or write their state (ADR 0002 D1, D3).
            .env("HOME", isolated_home())
            .env("USERPROFILE", isolated_home())
            .env("XDG_CONFIG_HOME", isolated_home().join("config"))
            .env("XDG_STATE_HOME", isolated_home().join("state"))
            .env_remove("VIRTUAL_ENV")
            .env_remove("CONDA_PREFIX")
            .env_remove("WORKON_HOME")
            .env_remove("PYENV_ROOT")
            .stdin(Stdio::from(self.slave.try_clone().unwrap()))
            .stdout(Stdio::from(self.slave.try_clone().unwrap()))
            .stderr(Stdio::from(self.slave.try_clone().unwrap()))
            .spawn()
            .unwrap();
        ChildGuard(child)
    }
    /// A PTY has a small kernel buffer. Consume render output like a real
    /// terminal so redraws cannot block the child's next input event.
    fn drain(&mut self) {
        let mut bytes = [0u8; 65536];
        let _ = self.master.read(&mut bytes);
    }
    /// Keep draining for a while, e.g. so one key's redraw lands before the next.
    fn pump(&mut self, duration: Duration) {
        let start = Instant::now();
        while start.elapsed() < duration {
            self.drain();
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn send(&mut self, keys: &[u8]) {
        self.master.write_all(keys).unwrap();
        self.pump(Duration::from_millis(150));
    }
    /// Drain until `ready` returns a value; panics after `timeout`.
    fn wait_until<T>(
        &mut self,
        timeout: Duration,
        what: &str,
        mut ready: impl FnMut() -> Option<T>,
    ) -> T {
        let start = Instant::now();
        loop {
            if let Some(value) = ready() {
                return value;
            }
            assert!(start.elapsed() < timeout, "Timed out waiting for {what}");
            self.drain();
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn wait_exit(&mut self, child: &mut ChildGuard, timeout: Duration) -> ExitStatus {
        self.wait_until(timeout, "the TUI to quit", || child.0.try_wait().unwrap())
    }
}
fn wait_for(master: &mut File, transcript: &mut String, text: &str) {
    let start = Instant::now();
    let mut bytes = [0u8; 65536];
    while start.elapsed() < Duration::from_secs(10) {
        match master.read(&mut bytes) {
            Ok(n) if n > 0 => transcript.push_str(&String::from_utf8_lossy(&bytes[..n])),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(error) => panic!("PTY read: {error}; output: {transcript}"),
        }
        if transcript.contains(text) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("Timed out waiting for {text:?}");
}
fn assert_restored(before: &libc::termios, after: &libc::termios) {
    assert_eq!(
        (
            before.c_iflag,
            before.c_oflag,
            before.c_cflag,
            before.c_lflag,
            before.c_cc
        ),
        (
            after.c_iflag,
            after.c_oflag,
            after.c_cflag,
            after.c_lflag,
            after.c_cc
        )
    );
}
fn demo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo")
}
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
        pty.spawn([
            demo().into_os_string(),
            "--robot".into(),
            self.path("fake-robot").into_os_string(),
            "--output-dir".into(),
            self.path("out").into_os_string(),
        ])
    }
}

#[test]
fn real_terminal_navigation_input_and_exit_restore_raw_mode() {
    let mut pty = Pty::open();
    let before = pty.termios();
    let mut child = pty.spawn([
        demo().into_os_string(),
        "--robot".into(),
        "robotrun-missing-terminal-test-engine".into(),
    ]);
    let mut transcript = String::new();
    wait_for(&mut pty.master, &mut transcript, "ROBOTRUN");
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
    wait_for(&mut pty.master, &mut String::new(), "ROBOTRUN");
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
    wait_for(&mut pty.master, &mut String::new(), "ROBOTRUN");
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
    wait_for(&mut pty.master, &mut String::new(), "ROBOTRUN");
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
