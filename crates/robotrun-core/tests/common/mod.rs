//! Fake programs for the tests: shell scripts, on every system. Windows runs
//! no script by its first line, so a fake there is this test program under the
//! fake's name (`start`), which passes its arguments to Git's `bash`.
#![allow(dead_code)]
use std::{
    fs,
    path::{Path, PathBuf},
};

/// What every fake can use: `pid <shell's pid>`, the pid the system knows a
/// process by. Git's `bash` counts its own.
const PRELUDE: &str = if cfg!(windows) {
    "pid() { cat \"/proc/$1/winpid\"; }"
} else {
    "pid() { echo \"$1\"; }"
};

/// Make `path` (parents created) a program that runs the shell script `body`;
/// the program's real path, which ends in `.exe` on Windows.
pub fn program(path: &Path, body: &str) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let script = format!("#!/bin/sh\n{PRELUDE}\n{body}\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::write(path, script).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        path.to_path_buf()
    }
    #[cfg(windows)]
    {
        let path = if path.extension().is_some_and(|extension| extension == "exe") {
            path.to_path_buf()
        } else {
            PathBuf::from(format!("{}.exe", path.display()))
        };
        fs::write(windows::script(&path), script).unwrap();
        let this = std::env::current_exe().unwrap();
        // A link is free; it needs both on one drive.
        if fs::hard_link(&this, &path).is_err() {
            fs::copy(&this, &path).unwrap();
        }
        path
    }
}

/// Whether the process `pid` exists.
pub fn alive(pid: u32) -> bool {
    #[cfg(unix)]
    // SAFETY: signal 0 only checks that the process exists.
    return unsafe { libc::kill(pid as i32, 0) } == 0;
    #[cfg(windows)]
    windows::alive(pid)
}

/// Whether the process `pid`, or one it left in its process group, exists.
/// Windows has no such groups: the job ends with its leader.
pub fn group_alive(pid: u32) -> bool {
    #[cfg(unix)]
    // SAFETY: as above; the negative pid addresses the group.
    return unsafe { libc::kill(-(pid as i32), 0) } == 0;
    #[cfg(windows)]
    alive(pid)
}

/// A symbolic link at `link` to `target`, which may be missing.
pub fn symlink(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, link).unwrap();
    } else {
        std::os::windows::fs::symlink_file(target, link).unwrap();
    }
}

#[cfg(windows)]
mod windows {
    use std::{
        path::{Path, PathBuf},
        process::Command,
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, WAIT_TIMEOUT},
        System::{
            Console::SetConsoleCtrlHandler,
            Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        },
    };

    /// The script the fake `program` runs.
    pub fn script(program: &Path) -> PathBuf {
        PathBuf::from(format!("{}.sh", program.display()))
    }

    pub fn alive(pid: u32) -> bool {
        // SAFETY: the handle is checked, used and closed here.
        unsafe {
            let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if process.is_null() {
                return false;
            }
            let running = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
            CloseHandle(process);
            running
        }
    }

    // Runs before the test harness reads its arguments: a run started by a test
    // is led by this program too (`robotrun_core::execution::run_helper`).
    #[used]
    #[unsafe(link_section = ".CRT$XCU")]
    static START: extern "C" fn() = start;

    extern "C" fn start() {
        let this = std::env::current_exe().unwrap();
        let script = script(&this);
        if script.is_file() {
            std::process::exit(fake(&script));
        }
        robotrun_core::execution::run_helper();
    }

    /// Ctrl-C is for the script: it decides how the fake ends.
    unsafe extern "system" fn pass_on(_event: u32) -> i32 {
        1
    }

    fn fake(script: &Path) -> i32 {
        // SAFETY: `pass_on` is a handler for as long as the process lives.
        unsafe { SetConsoleCtrlHandler(Some(pass_on), 1) };
        let bash = Path::new(&std::env::var_os("ProgramFiles").unwrap()).join(r"Git\bin\bash.exe");
        let status = Command::new(&bash)
            .arg(script.display().to_string().replace('\\', "/"))
            .args(std::env::args_os().skip(1))
            // `bash` changes its `PATH`; this is the one the fake was given.
            .env("FAKE_PATH", std::env::var_os("PATH").unwrap_or_default())
            .status()
            .unwrap_or_else(|error| panic!("{}: {error}", bash.display()));
        status.code().unwrap_or(1)
    }
}
