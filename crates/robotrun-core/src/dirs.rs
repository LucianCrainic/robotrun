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
    /// `XDG_STATE_HOME`. Empty or relative XDG values are ignored, as the XDG
    /// specification asks. Without a home directory paths are relative to the
    /// current directory.
    pub fn from_env() -> Self {
        Self::from_lookup(|name| std::env::var_os(name))
    }

    fn from_lookup(var: impl Fn(&str) -> Option<OsString>) -> Self {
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
            .unwrap_or_default();
        let xdg = |name: &str, fallback: &[&str]| {
            set(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .unwrap_or_else(|| {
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
        let vars: HashMap<_, _> = vars.iter().copied().collect();
        Dirs::from_lookup(|name| vars.get(name).map(OsString::from))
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
    fn a_missing_home_leaves_relative_paths() {
        let dirs = dirs(&[]);
        assert_eq!(dirs.home, PathBuf::new());
        assert_eq!(dirs.config_home, Path::new(".config"));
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
