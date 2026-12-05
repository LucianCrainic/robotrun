//! Exercise real raw-mode terminal ownership without depending on an engine.
#![cfg(unix)]
use std::{
    fs::File,
    io::{Read, Write},
    os::fd::{AsRawFd, FromRawFd},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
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
#[test]
fn real_terminal_navigation_input_and_exit_restore_raw_mode() {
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
                &mut size,
            )
        },
        0
    );
    let mut master = unsafe { File::from_raw_fd(master_fd) };
    let slave = unsafe { File::from_raw_fd(slave_fd) };
    let mut before = unsafe { std::mem::zeroed::<libc::termios>() };
    assert_eq!(
        unsafe { libc::tcgetattr(slave.as_raw_fd(), &mut before) },
        0
    );
    assert_ne!(
        unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) },
        -1
    );
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/demo");
    let child = Command::new(env!("CARGO_BIN_EXE_robotrun"))
        .arg(root)
        .args(["--robot", "robotrun-missing-terminal-test-engine"])
        .env("TERM", "xterm-256color")
        .stdin(Stdio::from(slave.try_clone().unwrap()))
        .stdout(Stdio::from(slave.try_clone().unwrap()))
        .stderr(Stdio::from(slave.try_clone().unwrap()))
        .spawn()
        .unwrap();
    let mut child = ChildGuard(child);
    let mut transcript = String::new();
    wait_for(&mut master, &mut transcript, "ROBOTRUN");
    master.write_all(b"?").unwrap();
    // Consume a redraw without searching contiguous strings: Ratatui emits
    // cell diffs that can split any label around unchanged characters.
    let help_render = Instant::now();
    while help_render.elapsed() < Duration::from_millis(250) {
        let mut bytes = [0u8; 65536];
        let _ = master.read(&mut bytes);
        std::thread::sleep(Duration::from_millis(10));
    }
    master.write_all(b"?/q\r").unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        child.0.try_wait().unwrap().is_none(),
        "q inside search must not quit"
    );
    master.write_all(b"q").unwrap();
    let start = Instant::now();
    loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "TUI did not quit"
        );
        // A PTY has a small kernel buffer. Consume render output like a real
        // terminal so redraws cannot block the child's next input event.
        let mut bytes = [0u8; 65536];
        let _ = master.read(&mut bytes);
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut after = unsafe { std::mem::zeroed::<libc::termios>() };
    assert_eq!(unsafe { libc::tcgetattr(slave.as_raw_fd(), &mut after) }, 0);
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
