//! The environment of the programs RobotRun starts: the user's Python, Robot
//! and shell.
//!
//! The Linux desktop app runs from an app directory (its AppImage, or the
//! same directory unpacked) whose launcher points the app at what it bundles:
//! it sets `APPDIR`, `PYTHONHOME=$APPDIR/usr/`, `GTK_PATH` and friends, and
//! puts `$APPDIR/...` first in `PATH`, `LD_LIBRARY_PATH`, `PYTHONPATH` and
//! `XDG_DATA_DIRS`. The app needs them (WebKit's helper processes find its
//! libraries through `LD_LIBRARY_PATH`); the user's programs must not see
//! them: a venv's Python started with that `PYTHONHOME` cannot find its
//! standard library, and system programs would load the bundled libraries.
//!
//! So a child gets the environment back as it was before the launcher: every
//! entry under `$APPDIR` is dropped from each variable, a variable left empty
//! is removed, and so are the launcher's own variables. Outside an app
//! directory (`APPDIR` unset: macOS, the TUI, the deb) nothing
//! changes.
use std::ffi::{OsStr, OsString};

/// Set by the AppImage runtime and launcher to describe the bundle itself.
#[cfg(unix)]
const LAUNCHER_VARS: [&str; 4] = ["APPDIR", "APPIMAGE", "ARGV0", "OWD"];

/// Give `command` the environment from before the app directory's launcher.
pub fn apply(command: &mut std::process::Command) {
    let appdir = std::env::var_os("APPDIR");
    for (name, value) in changes(appdir.as_deref(), std::env::vars_os()) {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
}

/// The variable `name` as a child sees it after [`apply`].
pub fn var(name: &str) -> Option<OsString> {
    let value = std::env::var_os(name)?;
    let appdir = std::env::var_os("APPDIR");
    let pair = (OsString::from(name), value.clone());
    match changes(appdir.as_deref(), [pair]).pop() {
        Some((_, changed)) => changed,
        None => Some(value),
    }
}

/// The whole environment as a child sees it after [`apply`], for display.
/// Values that are not UTF-8 are shown lossily.
pub fn vars() -> Vec<(String, String)> {
    let appdir = std::env::var_os("APPDIR");
    let mut vars: std::collections::BTreeMap<OsString, OsString> = std::env::vars_os().collect();
    for (name, value) in changes(appdir.as_deref(), vars.clone()) {
        match value {
            Some(value) => vars.insert(name, value),
            None => vars.remove(&name),
        };
    }
    vars.into_iter()
        // Windows keeps each drive's directory in variables such as `=C:`.
        .filter(|(name, _)| !name.as_encoded_bytes().starts_with(b"="))
        .map(|(name, value)| {
            (
                name.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect()
}

/// The variables to change, given the app directory and the environment:
/// `(name, None)` removes one, `(name, Some(value))` replaces it.
#[cfg(not(unix))]
fn changes(
    _appdir: Option<&OsStr>,
    _vars: impl IntoIterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, Option<OsString>)> {
    Vec::new()
}
#[cfg(unix)]
fn changes(
    appdir: Option<&OsStr>,
    vars: impl IntoIterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, Option<OsString>)> {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    // `/` or a relative path would match far too much: not an app directory.
    let Some(root) = appdir
        .map(|dir| dir.as_bytes().trim_ascii_end())
        .map(|dir| dir.strip_suffix(b"/").unwrap_or(dir))
        .filter(|dir| dir.len() > 1 && dir.starts_with(b"/"))
    else {
        return Vec::new();
    };
    let inside = |entry: &[u8]| {
        entry
            .strip_prefix(root)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(b"/"))
    };
    let mut changes = Vec::new();
    for (name, value) in vars {
        if LAUNCHER_VARS.iter().any(|var| name == *var) {
            changes.push((name, None));
            continue;
        }
        let entries: Vec<&[u8]> = value.as_bytes().split(|byte| *byte == b':').collect();
        if !entries.iter().any(|entry| inside(entry)) {
            continue;
        }
        // An empty entry the launcher left (`$APPDIR/x:` + an unset value)
        // means the current directory in PATH-like lists: drop those too.
        let kept: Vec<&[u8]> = entries
            .into_iter()
            .filter(|entry| !entry.is_empty() && !inside(entry))
            .collect();
        let value = (!kept.is_empty()).then(|| OsString::from_vec(kept.join(&b':')));
        changes.push((name, value));
    }
    changes
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn run(appdir: Option<&str>, vars: &[(&str, &str)]) -> Vec<(String, Option<String>)> {
        let vars = vars
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)));
        changes(appdir.map(OsStr::new), vars)
            .into_iter()
            .map(|(k, v)| {
                let v = v.map(|v| v.into_string().unwrap());
                (k.into_string().unwrap(), v)
            })
            .collect()
    }

    fn change(name: &str, value: Option<&str>) -> (String, Option<String>) {
        (name.to_owned(), value.map(str::to_owned))
    }

    /// What the AppImage launcher and its GTK hook set, before the user's own.
    #[test]
    fn the_launchers_variables_are_undone() {
        let app = "/opt/robotrun-desktop";
        let got = run(
            Some(app),
            &[
                ("APPDIR", app),
                ("PYTHONHOME", "/opt/robotrun-desktop/usr/"),
                ("PYTHONPATH", "/opt/robotrun-desktop/usr/share/pyshared/:"),
                (
                    "PATH",
                    "/opt/robotrun-desktop/usr/bin/:/opt/robotrun-desktop/bin/:/home/u/.local/bin:/usr/bin",
                ),
                (
                    "LD_LIBRARY_PATH",
                    "/opt/robotrun-desktop/usr/lib/:/opt/robotrun-desktop/lib64/:/opt/oracle/lib",
                ),
                (
                    "XDG_DATA_DIRS",
                    "/opt/robotrun-desktop/usr/share:/usr/share:",
                ),
                ("GTK_PATH", "/opt/robotrun-desktop//usr/lib/gtk-3.0"),
                ("HOME", "/home/u"),
                ("VIRTUAL_ENV", "/home/u/venv"),
            ],
        );
        assert_eq!(
            got,
            [
                change("APPDIR", None),
                change("PYTHONHOME", None),
                change("PYTHONPATH", None),
                change("PATH", Some("/home/u/.local/bin:/usr/bin")),
                change("LD_LIBRARY_PATH", Some("/opt/oracle/lib")),
                change("XDG_DATA_DIRS", Some("/usr/share")),
                change("GTK_PATH", None),
            ]
        );
    }

    #[test]
    fn outside_an_app_directory_nothing_changes() {
        let vars = [("PYTHONHOME", "/usr"), ("PATH", "/usr/bin:")];
        assert_eq!(run(None, &vars), []);
        assert_eq!(run(Some("/"), &vars), []);
        assert_eq!(run(Some("relative/dir"), &vars), []);
        assert_eq!(run(Some(""), &vars), []);
    }

    /// `/opt/robotrun-desktop-tools` is not inside `/opt/robotrun-desktop`; a
    /// trailing slash on `APPDIR` does not matter.
    #[test]
    fn only_entries_inside_the_directory_go() {
        let got = run(
            Some("/opt/robotrun-desktop/"),
            &[
                (
                    "PATH",
                    "/opt/robotrun-desktop-tools/bin:/opt/robotrun-desktop:/usr/bin",
                ),
                ("EDITOR", "vim"),
            ],
        );
        assert_eq!(
            got,
            [change(
                "PATH",
                Some("/opt/robotrun-desktop-tools/bin:/usr/bin")
            )]
        );
    }
}
