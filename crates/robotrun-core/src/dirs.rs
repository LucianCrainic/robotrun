//! Per-user directories: the XDG layout on every system (ADR 0002 D1, D3;
//! ADR 0004 D6).
use crate::sys;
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
    /// Read `HOME` (`USERPROFILE` on Windows), `XDG_CONFIG_HOME` and
    /// `XDG_STATE_HOME`. Empty or relative
    /// values are ignored, as the XDG specification asks. Without an absolute
    /// home there the account's home directory is used. When no absolute home
    /// is known, `home` is empty and so are the directories derived from it:
    /// nothing is ever looked up relative to the current directory (see
    /// `known`).
    pub fn from_env() -> Self {
        Self::from_lookup(|name| std::env::var_os(name), sys::account_home)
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
        let home = set(sys::HOME)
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

/// `path`, absolute and without links, in the form people and Robot write it
/// (`Path::canonicalize` answers `\\?\C:\…` on Windows).
pub fn canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    sys::canonicalize(path)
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

    /// Absolute on the system that runs the tests.
    const ME: &str = if cfg!(windows) {
        r"C:\home\me"
    } else {
        "/home/me"
    };
    const XDG: &str = if cfg!(windows) { r"C:\xdg" } else { "/xdg" };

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

    #[test]
    fn defaults_live_under_home() {
        let home = Path::new(ME);
        let dirs = dirs(&[(sys::HOME, ME)]);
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
        let root = XDG;
        let config = Path::new(root).join("config");
        let state = Path::new(root).join("state");
        let set = dirs(&[
            (sys::HOME, ME),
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
            (sys::HOME, ME),
            ("XDG_CONFIG_HOME", ""),
            ("XDG_STATE_HOME", "relative/state"),
        ]);
        assert_eq!(ignored.config_home, Path::new(ME).join(".config"));
        assert_eq!(
            ignored.state_home,
            Path::new(ME).join(".local").join("state")
        );
    }

    #[test]
    fn a_missing_home_derives_no_relative_paths() {
        // No absolute home at all: nothing is derived from the current
        // directory (an untrusted checkout could hold `.config/robotrun`).
        for vars in [&[][..], &[(sys::HOME, "relative/home")][..]] {
            let dirs = dirs(vars);
            assert_eq!(dirs.home, PathBuf::new());
            assert_eq!(dirs.config_home, PathBuf::new());
            assert_eq!(dirs.state_home, PathBuf::new());
            assert!(!Dirs::known(&dirs.config_file()));
            assert!(!Dirs::known(&dirs.projects_dir()));
        }
        // Without `HOME`, the account's home directory.
        let root = ME;
        let account = dirs_with(&[], Some(root));
        assert_eq!(account.home, Path::new(root));
        assert_eq!(account.config_home, Path::new(root).join(".config"));
        assert!(Dirs::known(&account.config_file()));
        // An absolute XDG directory still counts without a home.
        let xdg = XDG;
        let partial = dirs(&[("XDG_CONFIG_HOME", xdg)]);
        assert!(Dirs::known(&partial.config_file()));
        assert!(!Dirs::known(&partial.projects_dir()));
    }

    #[test]
    fn tilde_expands_only_as_a_leading_component() {
        let home = Path::new(ME);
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
