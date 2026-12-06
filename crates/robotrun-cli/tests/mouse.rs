//! `tui.mouse` on a real terminal: capture is on only when configured, a
//! click reaches the TUI, and quitting releases the mouse.
#![cfg(unix)]
mod common;
use common::{Pty, assert_restored, demo};
use std::{
    ffi::OsString,
    io::{Read, Write},
    time::{Duration, Instant},
};

/// What crossterm's `EnableMouseCapture` starts with and `DisableMouseCapture` ends with.
const CAPTURE_ON: &str = "\x1b[?1000h";
const CAPTURE_OFF: &str = "\x1b[?1000l";

/// Read until `ready` holds for the raw output or the screen; feeds both.
fn read_until(
    pty: &mut Pty,
    raw: &mut String,
    what: &str,
    ready: impl Fn(&str, &common::Screen) -> bool,
) {
    let start = Instant::now();
    let mut bytes = [0u8; 65536];
    loop {
        while let Ok(read @ 1..) = pty.master.read(&mut bytes) {
            raw.push_str(&String::from_utf8_lossy(&bytes[..read]));
            pty.screen.feed(&bytes[..read]);
        }
        if ready(raw, &pty.screen) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "Timed out waiting for {what}; the screen:\n{}",
            pty.screen.text()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn launch(
    pty: &Pty,
    home: &std::path::Path,
    config: Option<&std::path::Path>,
) -> common::ChildGuard {
    let mut args: Vec<OsString> = vec![
        demo().into(),
        "--robot".into(),
        "robotrun-missing-mouse-test-engine".into(),
    ];
    if let Some(config) = config {
        args.extend(["--config".into(), config.into()]);
    }
    pty.spawn(home, args)
}

#[test]
fn mouse_capture_follows_the_config_and_is_released_on_exit() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join("mouse.toml");
    std::fs::write(&config, "[tui]\nmouse = true\n").unwrap();

    let mut pty = Pty::open();
    let before = pty.termios();
    let mut child = launch(&pty, home.path(), Some(&config));
    let mut raw = String::new();
    read_until(&mut pty, &mut raw, "the first frame", |_, screen| {
        screen.footer().contains("EXPLORER")
    });
    assert!(raw.contains(CAPTURE_ON), "{raw:?}");
    // A left click (SGR, 1-based) on the `3 History` tab title shows History.
    let (x, y) = (0..common::ROWS as usize)
        .find_map(|y| {
            let row = pty.screen.row(y);
            let byte = row.find("3 History")?;
            Some((row[..byte].chars().count(), y))
        })
        .expect("the History tab title");
    let click = format!("\x1b[<0;{};{}M\x1b[<0;{};{}m", x + 2, y + 1, x + 2, y + 1);
    pty.master.write_all(click.as_bytes()).unwrap();
    read_until(&mut pty, &mut raw, "the History tab", |_, screen| {
        screen.footer().contains("HISTORY")
    });
    let on = raw.len();
    pty.master.write_all(b"q").unwrap();
    read_until(&mut pty, &mut raw, "the capture to end", |raw, _| {
        raw[on..].contains(CAPTURE_OFF)
    });
    let status = pty.wait_exit(&mut child, Duration::from_secs(10));
    assert!(status.success());
    assert_restored(&before, &pty.termios());

    // Without `tui.mouse` the terminal keeps its own selection.
    let mut pty = Pty::open();
    let mut child = launch(&pty, home.path(), None);
    let mut raw = String::new();
    read_until(&mut pty, &mut raw, "the first frame", |_, screen| {
        screen.footer().contains("EXPLORER")
    });
    pty.master.write_all(b"q").unwrap();
    let status = pty.wait_exit(&mut child, Duration::from_secs(10));
    assert!(status.success());
    pty.drain();
    assert!(!raw.contains(CAPTURE_ON), "{raw:?}");
}
