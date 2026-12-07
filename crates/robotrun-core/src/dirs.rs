//! Per-user directories: the XDG layout on every platform (ADR 0002 D1, D3).
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

/// Where configuration and per-project state live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dirs {
    pub home: PathBuf,
    /// `$XDG_CONFIG_HOME`, else `<home>/.config`.
    pub config_home: PathBuf,
    /// `$XDG_STATE_HOME`, else `<home>/.local/state`.
    pub state_home: PathBuf,
}

impl Dirs {
    /// Read `HOME` (`USERPROFILE` first on Windows), `XDG_CONFIG_HOME` and
    /// `XDG_STATE_HOME`. Empty or relative values are ignored, as the XDG
    /// specification asks. Without an absolute `HOME` the account's home
    /// directory is used (Unix: the password database). When no absolute home
    /// is known, `home` is empty and so are the directories derived from it:
    /// nothing is ever looked up relative to the current directory (see
    /// `known`).
    pub fn from_env() -> Self {
        Self::from_lookup(|name| std::env::var_os(name), account_home)
    }

    /// Whether `path` (one of `config_file`, `projects_dir`) is usable: an
    /// absolute path, not one derived from an unknown home.
    pub fn known(path: &Path) -> bool {
        path.is_absolute()
    }

    fn from_lookup(
        var: impl Fn(&str) -> Option<OsString>,
        account_home: impl FnOnce() -> Option<PathBuf>,
    ) -> Self {
        let set = |name: &str| var(name).filter(|value| !value.is_empty());
        let home_vars: &[&str] = if cfg!(windows) {
            &["USERPROFILE", "HOME"]
        } else {
            &["HOME"]
        };
        let home = home_vars
            .iter()
            .find_map(|name| set(name))
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| account_home().filter(|path| path.is_absolute()))
            .unwrap_or_default();
        let xdg = |name: &str, fallback: &[&str]| {
            set(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .unwrap_or_else(|| {
                    if home.as_os_str().is_empty() {
                        return PathBuf::new();
                    }
                    fallback
                        .iter()
                        .fold(home.clone(), |path, part| path.join(part))
                })
        };
        Self {
            config_home: xdg("XDG_CONFIG_HOME", &[".config"]),
            state_home: xdg("XDG_STATE_HOME", &[".local", "state"]),
            home,
        }
    }

    /// `<config_home>/robotrun/config.toml`.
    pub fn config_file(&self) -> PathBuf {
        self.config_home.join("robotrun").join("config.toml")
    }

    /// `<state_home>/robotrun/projects`: one state file per project.
    pub fn projects_dir(&self) -> PathBuf {
        self.state_home.join("robotrun").join("projects")
    }
}

/// The current user's home directory from the password database.
#[cfg(unix)]
fn account_home() -> Option<PathBuf> {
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

#[cfg(not(unix))]
fn account_home() -> Option<PathBuf> {
    None
}

/// Replace a leading `~` component with `home` (`~` and `~/…`; `~user` is kept).
pub fn expand_tilde(path: &Path, home: &Path) -> PathBuf {
    match path.strip_prefix("~") {
        Ok(rest) if rest.as_os_str().is_empty() => home.to_path_buf(),
        Ok(rest) => home.join(rest),
        Err(_) => path.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn dirs(vars: &[(&str, &str)]) -> Dirs {
        dirs_with(vars, None)
    }

    fn dirs_with(vars: &[(&str, &str)], account: Option<&str>) -> Dirs {
        let vars: HashMap<_, _> = vars.iter().copied().collect();
        Dirs::from_lookup(
            |name| vars.get(name).map(OsString::from),
            || account.map(PathBuf::from),
        )
    }

    fn home_var() -> &'static str {
        if cfg!(windows) { "USERPROFILE" } else { "HOME" }
    }

    #[test]
    fn defaults_live_under_home() {
        let home = Path::new("/home/me");
        let dirs = dirs(&[(home_var(), "/home/me")]);
        assert_eq!(dirs.home, home);
        assert_eq!(dirs.config_home, home.join(".config"));
        assert_eq!(dirs.state_home, home.join(".local").join("state"));
        assert_eq!(
            dirs.config_file(),
            home.join(".config").join("robotrun").join("config.toml")
        );
        assert_eq!(
            dirs.projects_dir(),
            home.join(".local")
                .join("state")
                .join("robotrun")
                .join("projects")
        );
    }

    #[test]
    fn absolute_xdg_variables_win_and_empty_or_relative_ones_are_ignored() {
        let root = if cfg!(windows) { "C:\\xdg" } else { "/xdg" };
        let config = Path::new(root).join("config");
        let state = Path::new(root).join("state");
        let set = dirs(&[
            (home_var(), "/home/me"),
            ("XDG_CONFIG_HOME", config.to_str().unwrap()),
            ("XDG_STATE_HOME", state.to_str().unwrap()),
        ]);
        assert_eq!(set.config_home, config);
        assert_eq!(set.state_home, state);
        assert_eq!(
            set.config_file(),
            config.join("robotrun").join("config.toml")
        );
        assert_eq!(set.projects_dir(), state.join("robotrun").join("projects"));

        let ignored = dirs(&[
            (home_var(), "/home/me"),
            ("XDG_CONFIG_HOME", ""),
            ("XDG_STATE_HOME", "relative/state"),
        ]);
        assert_eq!(ignored.config_home, Path::new("/home/me").join(".config"));
        assert_eq!(
            ignored.state_home,
            Path::new("/home/me").join(".local").join("state")
        );
    }

    #[test]
    fn a_missing_home_derives_no_relative_paths() {
        // No absolute home at all: nothing is derived from the current
        // directory (an untrusted checkout could hold `.config/robotrun`).
        for vars in [&[][..], &[(home_var(), "relative/home")][..]] {
            let dirs = dirs(vars);
            assert_eq!(dirs.home, PathBuf::new());
            assert_eq!(dirs.config_home, PathBuf::new());
            assert_eq!(dirs.state_home, PathBuf::new());
            assert!(!Dirs::known(&dirs.config_file()));
            assert!(!Dirs::known(&dirs.projects_dir()));
        }
        // Without `HOME`, the account's home directory.
        let root = if cfg!(windows) {
            "C:\\Users\\me"
        } else {
            "/home/me"
        };
        let account = dirs_with(&[], Some(root));
        assert_eq!(account.home, Path::new(root));
        assert_eq!(account.config_home, Path::new(root).join(".config"));
        assert!(Dirs::known(&account.config_file()));
        // An absolute XDG directory still counts without a home.
        let xdg = if cfg!(windows) { "C:\\xdg" } else { "/xdg" };
        let partial = dirs(&[("XDG_CONFIG_HOME", xdg)]);
        assert!(Dirs::known(&partial.config_file()));
        assert!(!Dirs::known(&partial.projects_dir()));
    }

    #[cfg(unix)]
    #[test]
    fn the_account_home_comes_from_the_password_database() {
        let home = account_home().expect("the test user has a home directory");
        assert!(home.is_absolute(), "{}", home.display());
    }

    #[test]
    fn tilde_expands_only_as_a_leading_component() {
        let home = Path::new("/home/me");
        assert_eq!(expand_tilde(Path::new("~"), home), home);
        assert_eq!(
            expand_tilde(Path::new("~/venvs/a"), home),
            home.join("venvs").join("a")
        );
        for kept in ["~user/venvs", "/opt/~/x", "venvs/~", "relative"] {
            assert_eq!(expand_tilde(Path::new(kept), home), Path::new(kept));
        }
    }
}
