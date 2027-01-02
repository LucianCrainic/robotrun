//! Windows: job objects, hidden consoles and file locks (ADR 0004).
//!
//! A run is led by a helper, this program started again with `HELPER`
//! (`run_helper`). The helper puts itself in a job that ends with it, so
//! everything the run starts lives exactly as long as the helper: whether the
//! run is alive, and how to kill it, are questions about one process.
use crate::execution::live;
use std::{
    borrow::Cow,
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    io,
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::Command,
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_IO_PENDING, ERROR_LOCK_VIOLATION, FILETIME, HANDLE, MAX_PATH, WAIT_TIMEOUT,
    },
    Globalization::{CP_ACP, MultiByteToWideChar},
    Storage::FileSystem::{
        FILE_FLAG_OPEN_REPARSE_POINT, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY,
        LockFileEx,
    },
    System::{
        Console::{
            AttachConsole, CTRL_C_EVENT, FreeConsole, GenerateConsoleCtrlEvent,
            SetConsoleCtrlHandler,
        },
        IO::OVERLAPPED,
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        },
        Threading::{
            CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, GetCurrentProcess, GetProcessTimes,
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
            TerminateProcess, WaitForSingleObject,
        },
    },
};

/// The variable that names the home directory. `HOME` is no Windows variable:
/// tools that bring one (Git's shell) disagree on its form.
pub(crate) const HOME: &str = "USERPROFILE";

/// `path`, absolute and without links, as people and Robot write it: Windows
/// answers in the verbatim form `\\?\C:\…`, which would end up on Robot's
/// command line, in its log and on the screen. A path that only the verbatim
/// form can express keeps it: a long one, or a name such as `con` or `a.`.
pub(crate) fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    path.canonicalize().map(plain)
}

fn plain(path: PathBuf) -> PathBuf {
    let Some(rest) = path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) else {
        return path;
    };
    let plain = match rest.strip_prefix(r"UNC\") {
        Some(share) => PathBuf::from(format!(r"\\{share}")),
        None => PathBuf::from(rest),
    };
    let long = plain.as_os_str().len() >= MAX_PATH as usize;
    let same = std::path::absolute(&plain).is_ok_and(|read| read == plain);
    if same && !long { plain } else { path }
}

/// Nothing to ask for: what RobotRun writes for its owner only is in the
/// user's profile, whose files other accounts cannot open.
pub(crate) fn owner_only(options: &mut OpenOptions) -> &mut OpenOptions {
    options
}

/// Opening a link opens the link itself, which is no regular file.
pub(crate) fn no_follow(options: &mut OpenOptions) -> &mut OpenOptions {
    options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
}

/// Lock `file` until it is closed; `false` when somebody else holds it.
pub(crate) fn try_lock(file: &File) -> io::Result<bool> {
    let mut overlapped = OVERLAPPED::default();
    // SAFETY: `file` is open and `overlapped` lives for the call's duration.
    let locked = unsafe {
        LockFileEx(
            file.as_raw_handle(),
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &mut overlapped,
        )
    };
    if locked != 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error().map(|code| code as u32) {
        Some(ERROR_LOCK_VIOLATION | ERROR_IO_PENDING) => Ok(false),
        _ => Err(error),
    }
}

/// Names of environment variables ignore case: `Path` is `PATH`.
pub(crate) fn env_name(name: &str) -> String {
    name.to_uppercase()
}

/// Console bytes as text. Python writes a redirected console in the system's
/// code page, and in UTF-8 when it is asked to (or from Python 3.15 on).
pub(crate) fn console_text(bytes: &[u8]) -> Cow<'_, str> {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.into();
    }
    let length = i32::try_from(bytes.len()).unwrap_or(i32::MAX);
    // A character takes at least one byte, so this is room enough.
    let mut wide = vec![0u16; length as usize];
    // SAFETY: both buffers are as long as the call is told.
    let written = unsafe {
        MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), length, wide.as_mut_ptr(), length)
    };
    wide.truncate(usize::try_from(written).unwrap_or_default());
    String::from_utf16_lossy(&wide).into()
}

/// The current user's home directory from the account's profile.
pub(crate) fn account_home() -> Option<PathBuf> {
    std::env::home_dir()
}

/// `time` as local time; `None` where that is not known.
pub(crate) fn local_time(time: libc::time_t) -> Option<libc::tm> {
    // SAFETY: `localtime_s` only writes the `tm` it is given; a zeroed `tm` is valid.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    (unsafe { libc::localtime_s(&mut tm, &time) } == 0).then_some(tm)
}

/// A job that ends its processes when its last handle closes. A program that
/// asks to leave it can, as `setsid` leaves a process group.
fn job() -> io::Result<OwnedHandle> {
    // SAFETY: no name and default security; the handle is checked, then owned.
    let job = unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(job)
    };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
    // SAFETY: `limits` is the structure this class takes, with its size.
    let set = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        )
    };
    if set == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}

/// A job holding `process`.
fn job_of(process: RawHandle) -> io::Result<OwnedHandle> {
    let job = job()?;
    // SAFETY: both handles are open for the call's duration.
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}

// ---- a short-lived program and what it starts ----

/// Start `command` without the console window a windowed program would open.
pub(crate) fn own_tree(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW);
}

/// A process started with `own_tree`, and all it started: its job. Killed on
/// drop, which covers a panic and a runtime that shuts down. What the process
/// started before this call is not in the job; it has had no time to.
pub(crate) struct Tree(Option<OwnedHandle>);

impl Tree {
    pub(crate) fn of(child: &tokio::process::Child) -> Self {
        Self(child.raw_handle().and_then(|process| job_of(process).ok()))
    }
    pub(crate) fn kill(&mut self) {
        // Closing the job ends its processes.
        self.0 = None;
    }
}

// ---- runs ----

/// The first argument of the helper that leads a run.
const HELPER: &str = "--robotrun-run-helper";
/// How often the helper looks for a stop request.
const LOOK_MS: u32 = 50;

/// The command that runs a program detached from this process and records in
/// `dir` how it ended; the program and its arguments come after.
pub(crate) fn run_command(dir: &Path) -> io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    command.arg(HELPER).arg(dir);
    Ok(command)
}

/// Start a `run_command` outside this process's job, where that is allowed:
/// a terminal or an editor can end its job's processes when it closes.
pub(crate) fn spawn_run(
    command: &mut tokio::process::Command,
) -> io::Result<tokio::process::Child> {
    command.creation_flags(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB);
    match command.spawn() {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            command.creation_flags(CREATE_NO_WINDOW);
            command.spawn()
        }
        spawned => spawned,
    }
}

/// Lead a run and exit, when this process was started to (`run_command`).
pub(crate) fn run_helper() {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(OsStr::new(HELPER)) {
        return;
    }
    let (Some(dir), Some(program)) = (args.next(), args.next()) else {
        std::process::exit(2);
    };
    std::process::exit(lead(Path::new(&dir), &program, args));
}

/// Run `program`, pass a stop request on to it, and record how it ended.
fn lead(dir: &Path, program: &OsStr, args: impl Iterator<Item = OsString>) -> i32 {
    // SAFETY: the pseudo handle of this process is always valid.
    match job_of(unsafe { GetCurrentProcess() }) {
        // Held until this process ends, and with it the run's processes.
        Ok(job) => std::mem::forget(job),
        Err(error) => eprintln!("RobotRun cannot group the run's processes: {error}"),
    }
    // Ctrl-C stops Robot only if it is not ignored, and a child inherits that.
    // SAFETY: no handler is passed.
    unsafe { SetConsoleCtrlHandler(None, 0) };
    // A hidden console of its own: Ctrl-C there reaches only the run.
    let child = (Command::new(program).args(args))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    let mut cancelled = false;
    let code = match child {
        Ok(mut child) => loop {
            // SAFETY: `child` holds its process handle.
            let waited = unsafe { WaitForSingleObject(child.as_raw_handle(), LOOK_MS) };
            if waited != WAIT_TIMEOUT {
                break child.wait().ok().and_then(|status| status.code());
            }
            if !cancelled && dir.join(live::STOP).exists() {
                cancelled = true;
                interrupt(child.id());
            }
        },
        Err(error) => {
            eprintln!("Cannot launch {}: {error}", program.display());
            // As a shell says it.
            Some(127)
        }
    };
    let record = live::ExitRecord { code, cancelled };
    if let Err(error) = record.write_if_missing(dir) {
        eprintln!("{error:#}");
    }
    code.unwrap_or(1)
}

/// Ctrl-C in the console of `pid`: Robot then stops and writes its results.
fn interrupt(pid: u32) {
    // SAFETY: plain calls. This process ignores the Ctrl-C it sends.
    unsafe {
        FreeConsole();
        if AttachConsole(pid) != 0 {
            SetConsoleCtrlHandler(None, 1);
            GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0);
        }
    }
}

/// Whether anything of the run led by `leader` is alive: its job ends with it.
pub(crate) fn run_alive(leader: &live::ProcessIdentity) -> bool {
    leader.alive()
}

/// Ask the run to stop and write its results. The helper does it: only a
/// process in Robot's console can press Ctrl-C there.
pub(crate) fn stop_run(dir: &Path, _leader: &live::ProcessIdentity) {
    let _ = std::fs::write(dir.join(live::STOP), "");
}

/// End the run and everything it started.
pub(crate) fn kill_run(leader: &live::ProcessIdentity) {
    // The open handle keeps the pid from being given to another process.
    let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE;
    if let Some(process) = open(leader.pid, access)
        && started(process.as_raw_handle()).as_ref() == Some(&leader.start)
    {
        // SAFETY: `process` is open with the right to end it.
        unsafe { TerminateProcess(process.as_raw_handle(), 1) };
    }
}

fn open(pid: u32, access: u32) -> Option<OwnedHandle> {
    // SAFETY: the handle is checked, then owned.
    unsafe {
        let process = OpenProcess(access, 0, pid);
        (!process.is_null()).then(|| OwnedHandle::from_raw_handle(process))
    }
}

fn started(process: HANDLE) -> Option<String> {
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: `process` is open and the four times are writable.
    if unsafe { GetProcessTimes(process, created, exited, kernel, user) } == 0 {
        return None;
    }
    let ticks = u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
    Some(ticks.to_string())
}

/// When the living process `pid` started, as an opaque token.
pub(crate) fn start_token(pid: u32) -> Option<String> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE)?;
    // A process that ended exists until its last handle closes.
    // SAFETY: `process` is open.
    if unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } != WAIT_TIMEOUT {
        return None;
    }
    started(process.as_raw_handle())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_paths_lose_the_verbatim_prefix_when_they_can() {
        let cases = [
            (r"\\?\C:\work\a b.robot", r"C:\work\a b.robot"),
            (r"\\?\UNC\server\share\x", r"\\server\share\x"),
            (r"C:\work", r"C:\work"),
            // Windows reads these otherwise without the prefix.
            (r"\\?\C:\work\dot.", r"\\?\C:\work\dot."),
            (r"\\?\Volume{1}\x", r"\\?\Volume{1}\x"),
        ];
        for (canonical, expected) in cases {
            assert_eq!(plain(canonical.into()), Path::new(expected));
        }
        let long = format!(r"\\?\C:\{}", "a\\".repeat(200));
        assert_eq!(plain(long.clone().into()), Path::new(&long));
        let temp = tempfile::tempdir().unwrap();
        let root = canonicalize(temp.path()).unwrap();
        assert!(!root.to_string_lossy().starts_with(r"\\?\"), "{root:?}");
    }

    #[test]
    fn console_text_is_utf_8_or_the_systems_code_page() {
        assert_eq!(console_text("né".as_bytes()), "né");
        // What the last byte means depends on the code page; it is not lost.
        let text = console_text(b"caf\xe9");
        assert!(
            text.starts_with("caf") && !text.contains('\u{fffd}'),
            "{text}"
        );
        assert_eq!(console_text(b""), "");
    }
}
