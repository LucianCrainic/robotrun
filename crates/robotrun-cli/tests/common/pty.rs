//! The pseudo-terminal harness of the tests that drive the real binary
//! (`terminal.rs`, `flows.rs`, `mouse.rs`): the child owns the slave, the
//! test plays the terminal, and a small screen model turns Ratatui's cell
//! diffs back into rows that can be searched.
use super::{ChildGuard, isolate};
use std::{
    ffi::OsStr,
    fs::File,
    io::{Read, Write},
    os::fd::{AsRawFd, FromRawFd},
    path::Path,
    process::{Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

pub const ROWS: u16 = 32;
pub const COLUMNS: u16 = 120;

/// A pseudo-terminal: the child owns the slave, the test plays the terminal.
pub struct Pty {
    pub master: File,
    pub slave: File,
    /// What the terminal shows, from everything `drain` read.
    pub screen: Screen,
}
impl Pty {
    pub fn open() -> Self {
        let mut master_fd = 0;
        let mut slave_fd = 0;
        let mut size = libc::winsize {
            ws_row: ROWS,
            ws_col: COLUMNS,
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
        // openpty sets no close-on-exec: without it, children that parallel
        // tests spawn would hold this terminal open.
        for fd in [master.as_raw_fd(), slave.as_raw_fd()] {
            assert_ne!(
                unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) },
                -1
            );
        }
        assert_ne!(
            unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) },
            -1
        );
        Self {
            master,
            slave,
            screen: Screen::new(COLUMNS.into(), ROWS.into()),
        }
    }
    pub fn termios(&self) -> libc::termios {
        let mut termios = unsafe { std::mem::zeroed::<libc::termios>() };
        assert_eq!(
            unsafe { libc::tcgetattr(self.slave.as_raw_fd(), &mut termios) },
            0
        );
        termios
    }
    /// The real binary on this terminal, its per-user directories in `home`.
    pub fn spawn<I: AsRef<OsStr>>(
        &self,
        home: &Path,
        args: impl IntoIterator<Item = I>,
    ) -> ChildGuard {
        let mut command = Command::new(env!("CARGO_BIN_EXE_robotrun"));
        command.args(args).env("TERM", "xterm-256color");
        isolate(&mut command, home);
        let child = command
            .stdin(Stdio::from(self.slave.try_clone().unwrap()))
            .stdout(Stdio::from(self.slave.try_clone().unwrap()))
            .stderr(Stdio::from(self.slave.try_clone().unwrap()))
            .spawn()
            .unwrap();
        ChildGuard(child)
    }
    /// A PTY has a small kernel buffer. Consume render output like a real
    /// terminal so redraws cannot block the child's next input event.
    pub fn drain(&mut self) {
        let mut bytes = [0u8; 65536];
        while let Ok(read @ 1..) = self.master.read(&mut bytes) {
            self.screen.feed(&bytes[..read]);
        }
    }
    /// Keep draining for a while, e.g. so one key's redraw lands before the next.
    pub fn pump(&mut self, duration: Duration) {
        let start = Instant::now();
        while start.elapsed() < duration {
            self.drain();
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    /// Type `keys`, then let the screen settle. An `Esc` must be sent on its
    /// own: followed at once by a character, it reads as Alt+character.
    pub fn send(&mut self, keys: &[u8]) {
        self.master.write_all(keys).unwrap();
        self.pump(Duration::from_millis(150));
    }
    /// Drain until `ready` returns a value; panics after `timeout`, showing
    /// the screen.
    pub fn wait_until<T>(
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
            assert!(
                start.elapsed() < timeout,
                "Timed out waiting for {what}; the screen:\n{}",
                self.screen.text()
            );
            self.drain();
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    /// Drain until the screen satisfies `ready`.
    pub fn wait_screen(&mut self, timeout: Duration, what: &str, ready: impl Fn(&Screen) -> bool) {
        let start = Instant::now();
        loop {
            self.drain();
            if ready(&self.screen) {
                return;
            }
            assert!(
                start.elapsed() < timeout,
                "Timed out waiting for {what}; the screen:\n{}",
                self.screen.text()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    /// Wait for the footer's mode pill (`EXPLORER`, `HISTORY`, `REVIEW`…).
    pub fn wait_pill(&mut self, pill: &str) {
        self.wait_screen(Duration::from_secs(10), &format!("the {pill} pill"), |s| {
            s.footer().contains(pill)
        });
    }
    pub fn wait_exit(&mut self, child: &mut ChildGuard, timeout: Duration) -> ExitStatus {
        self.wait_until(timeout, "the TUI to quit", || child.0.try_wait().unwrap())
    }
    /// Like `wait_exit`, also returning the raw bytes read on the way (the
    /// screen is fed too).
    pub fn exit_output(
        &mut self,
        child: &mut ChildGuard,
        timeout: Duration,
    ) -> (ExitStatus, Vec<u8>) {
        let start = Instant::now();
        let mut raw = vec![];
        let mut bytes = [0u8; 65536];
        loop {
            let status = child.0.try_wait().unwrap();
            while let Ok(read @ 1..) = self.master.read(&mut bytes) {
                raw.extend_from_slice(&bytes[..read]);
                self.screen.feed(&bytes[..read]);
            }
            if let Some(status) = status {
                return (status, raw);
            }
            assert!(
                start.elapsed() < timeout,
                "Timed out waiting for the exit; the screen:\n{}",
                self.screen.text()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Read the raw output until it contains `text` (a whole first frame does).
pub fn wait_for(master: &mut File, transcript: &mut String, text: &str) {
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

pub fn assert_restored(before: &libc::termios, after: &libc::termios) {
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

/// Just enough of a terminal for Ratatui's output: cursor addressing,
/// erasing, printable text; colours, modes and other sequences are skipped.
/// One character is one cell (Ratatui addresses the cell after a wide one).
pub struct Screen {
    width: usize,
    height: usize,
    cells: Vec<Vec<char>>,
    row: usize,
    col: usize,
    /// An incomplete sequence or character from the end of the last read.
    pending: Vec<u8>,
}
impl Screen {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            cells: vec![vec![' '; width]; height],
            row: 0,
            col: 0,
            pending: vec![],
        }
    }
    pub fn feed(&mut self, bytes: &[u8]) {
        let mut data = std::mem::take(&mut self.pending);
        data.extend_from_slice(bytes);
        let mut at = 0;
        while at < data.len() {
            match self.step(&data[at..]) {
                Some(used) => at += used,
                None => {
                    self.pending = data[at..].to_vec();
                    return;
                }
            }
        }
    }
    /// Interpret one item at the start of `data`; `None` when it is cut off.
    fn step(&mut self, data: &[u8]) -> Option<usize> {
        match data[0] {
            0x1b => {
                let kind = *data.get(1)?;
                match kind {
                    b'[' => {
                        let end = 2 + data[2..]
                            .iter()
                            .position(|byte| (0x40..=0x7e).contains(byte))?;
                        let params = String::from_utf8_lossy(&data[2..end]).into_owned();
                        self.csi(&params, data[end]);
                        Some(end + 1)
                    }
                    // OSC, DCS, APC, PM: up to BEL or ST.
                    b']' | b'P' | b'_' | b'^' => {
                        let body = &data[2..];
                        let bel = body.iter().position(|&b| b == 0x07).map(|i| i + 1);
                        let st = body.windows(2).position(|w| w == b"\x1b\\").map(|i| i + 2);
                        let used = match (bel, st) {
                            (Some(a), Some(b)) => a.min(b),
                            (a, b) => a.or(b)?,
                        };
                        Some(2 + used)
                    }
                    b'(' | b')' | b'*' | b'+' | b'#' => data.get(2).map(|_| 3),
                    _ => Some(2),
                }
            }
            b'\r' => {
                self.col = 0;
                Some(1)
            }
            b'\n' => {
                self.row = (self.row + 1).min(self.height - 1);
                Some(1)
            }
            0x08 => {
                self.col = self.col.saturating_sub(1);
                Some(1)
            }
            byte if byte < 0x20 || byte == 0x7f => Some(1),
            byte => {
                let length = match byte {
                    0xc0..=0xdf => 2,
                    0xe0..=0xef => 3,
                    0xf0..=0xf7 => 4,
                    0x80..=0xbf | 0xf8..=0xff => return Some(1),
                    _ => 1,
                };
                let bytes = data.get(..length)?;
                let c = std::str::from_utf8(bytes)
                    .ok()
                    .and_then(|text| text.chars().next())
                    .unwrap_or('?');
                self.put(c);
                Some(length)
            }
        }
    }
    fn csi(&mut self, params: &str, last: u8) {
        let private = params.starts_with(['?', '>', '<', '=']);
        let numbers: Vec<usize> = params
            .trim_start_matches(['?', '>', '<', '='])
            .split(';')
            .map(|n| n.parse().unwrap_or(0))
            .collect();
        let n = |i: usize, default: usize| match numbers.get(i) {
            Some(0) | None => default,
            Some(&value) => value,
        };
        match last {
            b'H' | b'f' if !private => {
                self.row = (n(0, 1) - 1).min(self.height - 1);
                self.col = (n(1, 1) - 1).min(self.width);
            }
            b'A' => self.row = self.row.saturating_sub(n(0, 1)),
            b'B' => self.row = (self.row + n(0, 1)).min(self.height - 1),
            b'C' => self.col = (self.col + n(0, 1)).min(self.width),
            b'D' => self.col = self.col.saturating_sub(n(0, 1)),
            b'G' => self.col = (n(0, 1) - 1).min(self.width),
            b'd' => self.row = (n(0, 1) - 1).min(self.height - 1),
            b'J' if !private => match numbers.first().copied().unwrap_or(0) {
                0 => {
                    self.erase_line_from(self.row, self.col);
                    for row in self.row + 1..self.height {
                        self.erase_line_from(row, 0);
                    }
                }
                1 => {}
                _ => self.clear(),
            },
            b'K' if !private => match numbers.first().copied().unwrap_or(0) {
                0 => self.erase_line_from(self.row, self.col),
                2 => self.erase_line_from(self.row, 0),
                _ => {}
            },
            b'X' => {
                for col in self.col..(self.col + n(0, 1)).min(self.width) {
                    self.cells[self.row][col] = ' ';
                }
            }
            // Entering or leaving the alternate screen shows a fresh one.
            b'h' | b'l' if private && [47, 1047, 1049].contains(&n(0, 0)) => self.clear(),
            _ => {}
        }
    }
    fn put(&mut self, c: char) {
        if self.col < self.width {
            self.cells[self.row][self.col] = c;
        }
        self.col = (self.col + 1).min(self.width);
    }
    fn erase_line_from(&mut self, row: usize, col: usize) {
        for cell in self.cells[row].iter_mut().skip(col) {
            *cell = ' ';
        }
    }
    fn clear(&mut self) {
        self.cells = vec![vec![' '; self.width]; self.height];
        self.row = 0;
        self.col = 0;
    }
    /// One row, trailing blanks trimmed.
    pub fn row(&self, y: usize) -> String {
        let row: String = self.cells[y].iter().collect();
        row.trim_end().to_owned()
    }
    pub fn rows(&self) -> Vec<String> {
        (0..self.height).map(|y| self.row(y)).collect()
    }
    pub fn text(&self) -> String {
        self.rows().join("\n")
    }
    pub fn header(&self) -> String {
        self.row(0)
    }
    pub fn footer(&self) -> String {
        self.row(self.height - 1)
    }
    /// Whether one row contains every part of `parts`.
    pub fn has_row_with(&self, parts: &[&str]) -> bool {
        self.rows()
            .iter()
            .any(|row| parts.iter().all(|part| row.contains(part)))
    }
}
