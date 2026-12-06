//! What the tests that start the real binary share: an isolated home, the
//! demo project, the Robot Framework Python, and (Unix) the pseudo-terminal.
// Each test binary compiles its own copy and uses a part of it.
#![allow(dead_code)]
use std::{
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::OnceLock,
};

#[cfg(unix)]
mod pty;
#[cfg(unix)]
pub use pty::*;

/// Kills and reaps the child however the test ends.
pub struct ChildGuard(pub Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Point every per-user directory of `command` into `home`, so a child never
/// reads the developer's config or writes their state (ADR 0002 D1, D3), and
/// drop the variables environment discovery reads.
pub fn isolate(command: &mut Command, home: &Path) {
    command
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env_remove("VIRTUAL_ENV")
        .env_remove("CONDA_PREFIX")
        .env_remove("WORKON_HOME")
        .env_remove("PYENV_ROOT");
}

pub fn demo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo")
}

/// The Robot Framework Python of the tests (`ROBOTRUN_TEST_PYTHON`), `None`
/// when unset, as an absolute path: CI names a bare `python`, and a run in an
/// environment puts `<env>/bin` first on `PATH`, where a fake environment's
/// `bin/python` that execs `python` would find itself forever. Resolved once,
/// by asking the interpreter for `sys.executable`.
pub fn python() -> Option<PathBuf> {
    static PYTHON: OnceLock<Option<PathBuf>> = OnceLock::new();
    PYTHON
        .get_or_init(|| {
            let python = std::env::var_os("ROBOTRUN_TEST_PYTHON")?;
            let output = Command::new(&python)
                .args(["-c", "import sys; print(sys.executable)"])
                .output()
                .unwrap_or_else(|error| panic!("ROBOTRUN_TEST_PYTHON={python:?}: {error}"));
            assert!(output.status.success(), "{python:?}: {output:?}");
            let path = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
            assert!(path.is_absolute(), "{python:?} reports {path:?}");
            Some(path)
        })
        .clone()
}
