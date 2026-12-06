//! History tab view state and keys (ADR 0002 §6 "History list" and
//! "History detail").
//!
//! Phase 2b: the history agent owns this file and `ui/history.rs`. Contract:
//! - `HistoryView` lives on `App::history`; `ui/history.rs` reads it, this
//!   file changes it. Keep the field names (the keymap tests read them).
//! - `App::history_action(Action)` is called by the keymap for the
//!   `HistoryList` and `HistoryDetail` contexts only; return the core
//!   `Command`s to send and change nothing in `Session` directly.
//! - The keymap (`ui/keymap.rs`, phase 2a) decides which key is which
//!   `Action`; add behaviour here, not keys. Actions: `Down`/`Up`/`Top`/
//!   `Bottom` (list: move + `FocusRun`; detail: scroll), `PageDown`/`PageUp`
//!   (detail), `ViewRun` → `ViewRun{id}`, `Mark` (toggle the cursor's id in
//!   `marks`), `Merge` → `MergeRuns{ids: marks}`, `Pin` → `TogglePin{id}`,
//!   `Delete` → `DeleteRuns{ids: marks, else the cursor's id}`,
//!   `ShowDetail`/`ShowList` (focus), `FailuresOnly`, `OpenReport`/`OpenLog`
//!   (`open_artifact`, a front-end side effect, never a `Command`).
//! - `App::clamp_history` runs after every core event; keep it cheap. It
//!   drops the marks of runs that are gone, so a confirmed delete clears
//!   them; a started run (a merge too) clears them in `App::react`.
use super::App;
use crate::ui::keymap::Action;
use robotrun_core::{history::HistoryEntry, protocol::Command};
use std::path::{Path, PathBuf};

/// Lines `PageDown`/`PageUp` scroll the detail.
pub const DETAIL_PAGE: usize = 12;

/// Which half of the History tab has the keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HistoryFocus {
    #[default]
    List,
    Detail,
}

/// The History tab's view state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryView {
    /// Row of `Session::history()` (newest first).
    pub cursor: usize,
    /// Run ids marked for a merge or a delete, in marking order.
    pub marks: Vec<String>,
    pub focus: HistoryFocus,
    /// The detail lists failed tests only (`x`).
    pub failures_only: bool,
    pub detail_scroll: usize,
}

/// How `o`/`O` open an artifact. Tests record instead of launching a browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opener {
    System,
    Record(Vec<PathBuf>),
}

/// The platform's opener for `path`: a program and the path as its one
/// argument, never a shell string (`cmd /C start` would re-parse the path,
/// so Windows uses `explorer`).
pub fn opener_command(path: &Path) -> std::process::Command {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let mut command = std::process::Command::new(program);
    command.arg(path);
    command
}

/// Open `path` with the platform's opener, detached (its own process group
/// on Unix, so the terminal's signals do not reach it), with null stdio.
pub fn open_path(path: &Path) -> std::io::Result<()> {
    use std::process::Stdio;
    let mut command = opener_command(path);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Reap it in the background so it never lingers as a zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Why `path` (an artifact of the run directory `dir`) is not opened, if not.
fn openable(path: &Path, dir: &Path) -> Result<(), &'static str> {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        // A run cancelled early, or one whose files were removed.
        return Err("the run has no such file");
    };
    if metadata.file_type().is_symlink() {
        return Err("it is a symbolic link");
    }
    if !metadata.is_file() {
        return Err("the run has no such file");
    }
    match (path.canonicalize(), dir.canonicalize()) {
        (Ok(path), Ok(dir)) if path.starts_with(&dir) => Ok(()),
        _ => Err("it is outside the run directory"),
    }
}

impl App {
    /// The entry under the History cursor.
    pub fn history_cursor_entry(&self) -> Option<&HistoryEntry> {
        self.session.history().get(self.history.cursor)
    }
    /// Keep the cursor on a row and the marks on runs that still exist.
    pub(crate) fn clamp_history(&mut self) {
        let history = self.session.history();
        self.history.cursor = self.history.cursor.min(history.len().saturating_sub(1));
        if !self.history.marks.is_empty() {
            self.history
                .marks
                .retain(|id| history.iter().any(|entry| &entry.id == id));
        }
    }

    /// The History contexts' keys.
    pub(crate) fn history_action(&mut self, action: Action) -> Vec<Command> {
        use super::history::HistoryFocus::{Detail, List};
        let length = self.session.history().len();
        let id = self.history_cursor_entry().map(|entry| entry.id.clone());
        match (self.history.focus, action) {
            (List, Action::Down) => return self.history_move(self.history.cursor + 1),
            (List, Action::Up) => {
                return self.history_move(self.history.cursor.saturating_sub(1));
            }
            (List, Action::Top) => return self.history_move(0),
            (List, Action::Bottom) => return self.history_move(length.saturating_sub(1)),
            (List, Action::ViewRun) => {
                if let Some(id) = id {
                    return vec![Command::ViewRun { id }];
                }
            }
            (List, Action::Mark) => {
                if let Some(id) = id {
                    match self.history.marks.iter().position(|mark| *mark == id) {
                        Some(at) => {
                            self.history.marks.remove(at);
                        }
                        None => self.history.marks.push(id),
                    }
                }
            }
            (List, Action::Merge) => {
                self.dialog_scroll = 0;
                return vec![Command::MergeRuns {
                    ids: self.history.marks.clone(),
                }];
            }
            (List, Action::Pin) => {
                if let Some(id) = id {
                    return vec![Command::TogglePin { id }];
                }
            }
            (List, Action::Delete) => {
                let ids = if self.history.marks.is_empty() {
                    id.into_iter().collect()
                } else {
                    self.history.marks.clone()
                };
                if !ids.is_empty() {
                    return vec![Command::DeleteRuns { ids }];
                }
            }
            (List, Action::ShowDetail) => {
                if id.is_some() {
                    self.history.focus = Detail;
                }
            }
            (Detail, Action::ShowList) => self.history.focus = List,
            (Detail, Action::Down) => self.history.detail_scroll += 1,
            (Detail, Action::Up) => {
                self.history.detail_scroll = self.history.detail_scroll.saturating_sub(1)
            }
            (Detail, Action::PageDown) => self.history.detail_scroll += DETAIL_PAGE,
            (Detail, Action::PageUp) => {
                self.history.detail_scroll = self.history.detail_scroll.saturating_sub(DETAIL_PAGE)
            }
            (Detail, Action::FailuresOnly) => {
                self.history.failures_only = !self.history.failures_only;
                self.history.detail_scroll = 0;
            }
            (Detail, Action::OpenReport) => {
                if let Some(entry) = self.history_cursor_entry() {
                    let (path, dir) = (entry.report(), entry.dir.clone());
                    self.open_artifact(path, &dir);
                }
            }
            (Detail, Action::OpenLog) => {
                if let Some(entry) = self.history_cursor_entry() {
                    let (path, dir) = (entry.log(), entry.dir.clone());
                    self.open_artifact(path, &dir);
                }
            }
            _ => {}
        }
        vec![]
    }

    /// Put the cursor on `row` (clamped); a new row is focused in the core,
    /// which loads its results when they are not loaded yet (`FocusRun` on a
    /// loaded, loading or broken run changes nothing, so every move sends it).
    pub(crate) fn history_move(&mut self, row: usize) -> Vec<Command> {
        let length = self.session.history().len();
        let row = row.min(length.saturating_sub(1));
        let moved = row != self.history.cursor;
        self.history.cursor = row;
        if moved {
            self.history.detail_scroll = 0;
        }
        match self.history_cursor_entry() {
            Some(entry) if moved => vec![Command::FocusRun {
                id: entry.id.clone(),
            }],
            _ => vec![],
        }
    }

    /// Open a run's report or log, or say why not. Only a regular file of
    /// the run directory `dir` is handed to the opener: never a symbolic
    /// link, nor a path that resolves outside the run.
    fn open_artifact(&mut self, path: PathBuf, dir: &Path) {
        let shown = self.display_path(&path);
        if let Err(why) = openable(&path, dir) {
            self.toast_error(format!("Cannot open {shown}: {why}"));
            return;
        }
        match &mut self.opener {
            Opener::Record(opened) => opened.push(path),
            Opener::System => match open_path(&path) {
                Ok(()) => self.toast_info(format!("Opening {shown}")),
                Err(error) => self.toast_error(format!("Cannot open {shown}: {error}")),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{HistoryFocus, Opener},
        testing::{command, event, press},
        ui::history::tests::{failed, passed, scanned},
    };
    use crossterm::event::KeyCode;
    use robotrun_core::{
        history::Loaded,
        protocol::{CoreEvent, Effect},
    };

    fn key(app: &mut App, code: KeyCode) -> Vec<Command> {
        app.map_key(crossterm::event::KeyEvent::from(code))
    }

    #[test]
    fn moving_the_cursor_loads_only_runs_that_are_not_loaded() {
        let (_directory, mut app) = scanned(|root| {
            let mut unread = failed(root, "run-b", 300);
            unread.results = Loaded::NotLoaded;
            vec![
                passed(root, "run-c", 10),
                unread,
                passed(root, "run-a", 600),
            ]
        });
        let loads = |effects: &[Effect]| {
            (effects.iter())
                .filter_map(|effect| match effect {
                    Effect::LoadRun { id, .. } => Some(id.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let effects = press(&mut app, KeyCode::Char('j'));
        assert_eq!(loads(&effects), ["run-b"]);
        assert!(matches!(app.session.history()[1].results, Loaded::Loading));
        // Loading, and loaded runs, are not loaded again.
        for code in [KeyCode::Char('j'), KeyCode::Char('k'), KeyCode::Char('g')] {
            assert_eq!(loads(&press(&mut app, code)), Vec::<String>::new());
        }
        // The cursor stops at the ends without a command.
        assert_eq!(key(&mut app, KeyCode::Char('k')), []);
        assert_eq!(app.history.cursor, 0);
    }

    #[test]
    fn enter_views_space_marks_m_merges_p_pins() {
        let (_directory, mut app) =
            scanned(|root| vec![passed(root, "run-b", 10), failed(root, "run-a", 300)]);
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(
            key(&mut app, KeyCode::Enter),
            [Command::ViewRun { id: "run-a".into() }]
        );
        assert_eq!(key(&mut app, KeyCode::Char(' ')), []);
        assert_eq!(app.history.marks, ["run-a"]);
        press(&mut app, KeyCode::Char('k'));
        key(&mut app, KeyCode::Char(' '));
        assert_eq!(app.history.marks, ["run-a", "run-b"]);
        // Space again unmarks.
        key(&mut app, KeyCode::Char(' '));
        assert_eq!(app.history.marks, ["run-a"]);
        key(&mut app, KeyCode::Char(' '));
        assert_eq!(
            key(&mut app, KeyCode::Char('m')),
            [Command::MergeRuns {
                ids: vec!["run-a".into(), "run-b".into()]
            }]
        );
        assert_eq!(
            key(&mut app, KeyCode::Char('p')),
            [Command::TogglePin { id: "run-b".into() }]
        );
        // Pinning goes through the core and shows in the list.
        press(&mut app, KeyCode::Char('p'));
        assert!(app.session.history()[0].pinned());
    }

    #[test]
    fn a_merge_with_fewer_than_two_marks_is_the_core_s_to_refuse() {
        let (_directory, mut app) =
            scanned(|root| vec![passed(root, "run-b", 10), failed(root, "run-a", 300)]);
        key(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Char('m'));
        assert!(app.session.review().is_none());
        assert!(app.toast.is_some(), "a notice explains it");
        assert_eq!(app.history.marks, ["run-b"]);
    }

    #[test]
    fn marks_clear_once_a_merge_starts() {
        let (_directory, mut app) =
            scanned(|root| vec![passed(root, "run-b", 10), failed(root, "run-a", 300)]);
        key(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Char('j'));
        key(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Char('m'));
        assert!(app.session.review().is_some());
        // Esc keeps the marks to adjust them.
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.history.marks.len(), 2);
        press(&mut app, KeyCode::Char('m'));
        let effects = press(&mut app, KeyCode::Enter);
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, Effect::Start(_))),
            "{effects:?}"
        );
        assert!(app.history.marks.is_empty());
    }

    #[test]
    fn d_deletes_the_marks_else_the_cursor_and_a_delete_clears_the_marks() {
        let (_directory, mut app) = scanned(|root| {
            vec![
                passed(root, "run-c", 10),
                failed(root, "run-b", 300),
                passed(root, "run-a", 600),
            ]
        });
        assert_eq!(
            key(&mut app, KeyCode::Char('d')),
            [Command::DeleteRuns {
                ids: vec!["run-c".into()]
            }]
        );
        app.history.marks = vec!["run-a".into(), "run-b".into()];
        assert_eq!(
            key(&mut app, KeyCode::Char('d')),
            [Command::DeleteRuns {
                ids: vec!["run-a".into(), "run-b".into()]
            }]
        );
        press(&mut app, KeyCode::Char('d'));
        assert_eq!(
            app.session.pending_delete(),
            Some(&["run-a".to_owned(), "run-b".to_owned()][..])
        );
        crate::testing::after_pause(&mut app);
        let effects = press(&mut app, KeyCode::Char('y'));
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, Effect::DeleteRuns { prune: false, .. })),
            "{effects:?}"
        );
        let ids = vec!["run-a".into(), "run-b".into()];
        let errors = vec![];
        event(
            &mut app,
            CoreEvent::RunsDeleted {
                ids,
                errors,
                prune: false,
            },
        );
        assert!(app.history.marks.is_empty());
        assert_eq!(app.session.history().len(), 1);
    }

    #[test]
    fn the_cursor_and_marks_follow_the_history_as_it_shrinks() {
        let (_directory, mut app) =
            scanned(|root| vec![passed(root, "run-b", 10), failed(root, "run-a", 300)]);
        app.history.cursor = 1;
        app.history.marks = vec!["run-a".into(), "run-b".into()];
        command(
            &mut app,
            Command::DeleteRuns {
                ids: vec!["run-a".into()],
            },
        );
        command(&mut app, Command::ConfirmDelete);
        let ids = vec!["run-a".into()];
        let errors = vec![];
        event(
            &mut app,
            CoreEvent::RunsDeleted {
                ids,
                errors,
                prune: false,
            },
        );
        assert_eq!(
            (app.history.cursor, &app.history.marks[..]),
            (0, &["run-b".to_owned()][..])
        );
    }

    #[test]
    fn the_detail_scrolls_filters_and_returns_to_the_list() {
        let (_directory, mut app) =
            scanned(|root| vec![passed(root, "run-b", 10), failed(root, "run-a", 300)]);
        press(&mut app, KeyCode::Char('l'));
        assert_eq!(app.history.focus, HistoryFocus::Detail);
        press(&mut app, KeyCode::PageDown);
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.history.detail_scroll, DETAIL_PAGE + 1);
        press(&mut app, KeyCode::Char('x'));
        assert!(app.history.failures_only);
        assert_eq!(app.history.detail_scroll, 0);
        press(&mut app, KeyCode::Left);
        assert_eq!(app.history.focus, HistoryFocus::List);
    }

    #[test]
    fn o_and_capital_o_open_existing_artifacts_and_explain_missing_ones() {
        let (_directory, mut app) =
            scanned(|root| vec![passed(root, "run-b", 10), failed(root, "run-a", 300)]);
        let entry = app.session.history()[0].clone();
        std::fs::create_dir_all(&entry.dir).unwrap();
        std::fs::write(entry.report(), "<html/>").unwrap();
        press(&mut app, KeyCode::Char('l'));
        press(&mut app, KeyCode::Char('o'));
        assert_eq!(app.opener, Opener::Record(vec![entry.report()]));
        assert!(app.toast.is_none());
        press(&mut app, KeyCode::Char('O'));
        assert_eq!(app.opener, Opener::Record(vec![entry.report()]));
        let toast = app.toast.clone().expect("a toast");
        assert!(toast.error);
        assert_eq!(
            toast.text,
            "Cannot open results/run-b/log.html: the run has no such file"
        );
    }

    #[cfg(unix)]
    #[test]
    fn o_never_opens_a_symbolic_link_or_a_file_outside_the_run() {
        let (directory, mut app) =
            scanned(|root| vec![passed(root, "run-b", 10), failed(root, "run-a", 300)]);
        let entry = app.session.history()[0].clone();
        std::fs::create_dir_all(&entry.dir).unwrap();
        // A report that points elsewhere (a planted link in a shared results dir).
        let elsewhere = directory.path().join("elsewhere.html");
        std::fs::write(&elsewhere, "<script/>").unwrap();
        std::os::unix::fs::symlink(&elsewhere, entry.report()).unwrap();
        press(&mut app, KeyCode::Char('l'));
        press(&mut app, KeyCode::Char('o'));
        assert_eq!(app.opener, Opener::Record(vec![]));
        let toast = app.toast.clone().expect("a toast");
        assert!(toast.error);
        assert_eq!(
            toast.text,
            "Cannot open results/run-b/report.html: it is a symbolic link"
        );
        // A link to a directory is refused the same way; a real file opens.
        std::os::unix::fs::symlink(directory.path(), entry.log()).unwrap();
        press(&mut app, KeyCode::Char('O'));
        assert_eq!(app.opener, Opener::Record(vec![]));
        assert!(app.toast.as_ref().unwrap().text.ends_with("symbolic link"));
        std::fs::remove_file(entry.report()).unwrap();
        std::fs::write(entry.report(), "<html/>").unwrap();
        press(&mut app, KeyCode::Char('o'));
        assert_eq!(app.opener, Opener::Record(vec![entry.report()]));
        // The path must resolve inside the run directory.
        assert_eq!(
            openable(&elsewhere, &entry.dir),
            Err("it is outside the run directory")
        );
        assert_eq!(openable(&entry.report(), &entry.dir), Ok(()));
    }

    #[test]
    fn the_opener_passes_the_path_as_one_argument_never_through_a_shell() {
        let path = Path::new("/tmp/a dir/report; rm -rf ~ & echo.html");
        let command = opener_command(path);
        let program = command.get_program().to_string_lossy().into_owned();
        assert!(
            ["open", "xdg-open", "explorer"].contains(&program.as_str()),
            "{program}"
        );
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, [path.as_os_str()]);
    }
}
