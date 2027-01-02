//! Linux and macOS: sessions, process groups, signals and `flock`.
use crate::execution::live;
use std::{
    borrow::Cow,
    fs::{File, OpenOptions},
    io,
    os::unix::{fs::OpenOptionsExt, io::AsRawFd, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

/// The variable that names the home directory.
pub(crate) const HOME: &str = "HOME";

/// `path`, absolute and without links.
pub(crate) fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    path.canonicalize()
}

/// A file created with these options is its owner's only.
pub(crate) fn owner_only(options: &mut OpenOptions) -> &mut OpenOptions {
    options.mode(0o600)
}

/// Opening a link fails, and opening a FIFO does not block.
pub(crate) fn no_follow(options: &mut OpenOptions) -> &mut OpenOptions {
    options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
}

/// Lock `file` until it is closed; `false` when somebody else holds it.
pub(crate) fn try_lock(file: &File) -> io::Result<bool> {
    // SAFETY: `file` is an open descriptor for the call's duration.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::WouldBlock {
        Ok(false)
    } else {
        Err(error)
    }
}

/// Names of environment variables are told apart by case.
pub(crate) fn env_name(name: &str) -> String {
    name.to_owned()
}

/// Console bytes as text.
pub(crate) fn console_text(bytes: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(bytes)
}

/// The current user's home directory from the password database.
pub(crate) fn account_home() -> Option<PathBuf> {
    use std::{ffi::CStr, os::unix::ffi::OsStrExt};
    let mut buffer = vec![0 as libc::c_char; 4096];
    loop {
        // SAFETY: `getpwuid_r` writes only `passwd`, `buffer` (of the length
        // given) and `result`; the strings it returns point into `buffer`.
        let mut passwd: libc::passwd = unsafe { std::mem::zeroed() };
        let mut result = std::ptr::null_mut();
        let code = unsafe {
            libc::getpwuid_r(
                libc::getuid(),
                &mut passwd,
                buffer.as_mut_ptr(),
                buffer.len(),
                &mut result,
            )
        };
        if code == libc::ERANGE && buffer.len() < 1 << 20 {
            buffer.resize(buffer.len() * 2, 0);
            continue;
        }
        if code != 0 || result.is_null() || passwd.pw_dir.is_null() {
            return None;
        }
        // SAFETY: `pw_dir` is a NUL-terminated string inside `buffer`.
        let dir = unsafe { CStr::from_ptr(passwd.pw_dir) };
        let dir = std::ffi::OsStr::from_bytes(dir.to_bytes());
        return (!dir.is_empty()).then(|| PathBuf::from(dir));
    }
}

/// `time` as local time; `None` where that is not known.
pub(crate) fn local_time(time: libc::time_t) -> Option<libc::tm> {
    // SAFETY: `localtime_r` only writes the `tm` it is given; a zeroed `tm` is valid.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    (!unsafe { libc::localtime_r(&time, &mut tm) }.is_null()).then_some(tm)
}

// ---- a short-lived program and what it starts ----

/// Start `command` in a process group of its own, for `Tree`.
pub(crate) fn own_tree(command: &mut Command) {
    command.process_group(0);
}

/// A process started with `own_tree`, and all it started. Killed on drop,
/// which covers a panic and a runtime that shuts down.
pub(crate) struct Tree(Option<u32>);

impl Tree {
    pub(crate) fn of(child: &tokio::process::Child) -> Self {
        Self(child.id())
    }
    pub(crate) fn kill(&mut self) {
        if let Some(pid) = self.0.take() {
            kill_group(pid);
        }
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        self.kill();
    }
}

/// SIGKILL a process group, then once more shortly after: on macOS a process
/// the group forks at that instant can miss the first signal (Linux restarts
/// such a fork), as a version probe's `sleep` did in CI. The group's id is not
/// handed to another process that soon: pids are given out in order.
fn kill_group(pid: u32) {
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

// ---- runs ----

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

/// The command that runs a program detached from this process and records in
/// `dir` how it ended; the program and its arguments come after.
pub(crate) fn run_command(dir: &Path) -> io::Result<Command> {
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg(WRAPPER)
        .arg("robotrun-run")
        .arg(dir.join(live::EXIT));
    // A session of its own: no terminal's hangup or Ctrl-C reaches the run,
    // and its process group is the wrapper's pid.
    // SAFETY: `setsid` is async-signal-safe.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(command)
}

pub(crate) fn spawn_run(
    command: &mut tokio::process::Command,
) -> io::Result<tokio::process::Child> {
    command.spawn()
}

/// Nothing to do: the wrapper is a shell script.
pub(crate) fn run_helper() {}

/// The run's process group: the wrapper's pid, never 0 or 1.
fn group(leader: &live::ProcessIdentity) -> Option<i32> {
    i32::try_from(leader.pid).ok().filter(|pid| *pid > 1)
}

/// Whether anything of the run led by `leader` is alive. A pid cannot be
/// reused while it names a living group, so a group found with the leader
/// gone is still the run's (Robot, or a process a library left behind).
pub(crate) fn run_alive(leader: &live::ProcessIdentity) -> bool {
    let Some(group) = group(leader) else {
        return false;
    };
    // SAFETY: signal 0 only checks for existence and permission.
    let result = unsafe { libc::kill(-group, 0) };
    result == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Ask the run to stop and write its results.
pub(crate) fn stop_run(_dir: &Path, leader: &live::ProcessIdentity) {
    if let Some(group) = group(leader) {
        // SAFETY: a plain syscall; the negative pid addresses the group.
        unsafe {
            libc::kill(-group, libc::SIGTERM);
        }
    }
}

/// End the run and everything it started.
pub(crate) fn kill_run(leader: &live::ProcessIdentity) {
    if group(leader).is_some() {
        kill_group(leader.pid);
    }
}

/// When the living process `pid` started, as an opaque token.
#[cfg(target_os = "linux")]
pub(crate) fn start_token(pid: u32) -> Option<String> {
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

/// When the living process `pid` started, as an opaque token.
#[cfg(target_os = "macos")]
pub(crate) fn start_token(pid: u32) -> Option<String> {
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
pub(crate) fn start_token(_pid: u32) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_account_home_comes_from_the_password_database() {
        let home = account_home().expect("the test user has a home directory");
        assert!(home.is_absolute(), "{}", home.display());
    }
}
