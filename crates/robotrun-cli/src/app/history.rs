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
//! - `App::clamp_history` runs after every core event; keep it cheap.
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

/// Open `path` with the platform's opener, detached, with null stdio and no
/// shell string (`xdg-open`, macOS `open`, Windows `cmd /C start`).
pub fn open_path(path: &Path) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    let mut command = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(windows) {
        let mut command = Command::new("cmd");
        // `start` takes the window title first; an empty one keeps the path an argument.
        command.args(["/C", "start", ""]);
        command
    } else {
        Command::new("xdg-open")
    };
    let mut child = command
        .arg(path)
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
                if let Some(path) = self.history_cursor_entry().map(HistoryEntry::report) {
                    self.open_artifact(path);
                }
            }
            (Detail, Action::OpenLog) => {
                if let Some(path) = self.history_cursor_entry().map(HistoryEntry::log) {
                    self.open_artifact(path);
                }
            }
            _ => {}
        }
        vec![]
    }

    /// Put the cursor on `row` (clamped); a new row is focused in the core,
    /// which loads its results.
    fn history_move(&mut self, row: usize) -> Vec<Command> {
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

    /// Open a run's report or log, or say why not.
    fn open_artifact(&mut self, path: PathBuf) {
        let shown = self.display_path(&path);
        if !path.is_file() {
            self.toast_error(format!("{shown} does not exist"));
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
