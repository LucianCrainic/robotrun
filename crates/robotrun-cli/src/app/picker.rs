//! Environment picker view state and keys (ADR 0002 §6 "environment picker").
//!
//! Phase 2b: the picker agent owns this file and `ui/picker.rs`. Contract:
//! - `App::picker: Option<PickerView>`; `Some` is an open modal. `open_picker`
//!   opens it (key `e`, and `Effect::PromptEnvironment`); `PickerClose`
//!   sets it to `None`.
//! - `App::picker_action(Action, KeyEvent)` is called by the keymap for the
//!   `Picker` context only: `PickerType` (the key's character joins `query`),
//!   `PickerErase`, `Down`/`Up` (cursor over `rows`), `PickerSelect`
//!   (`SelectEnvironment{interpreter}` or `SelectRobotCommand` for the row
//!   under the cursor, then close), `PickerRescan` (`RefreshEnvironments`),
//!   `PickerClose`. Return commands; never change `Session` directly.
//! - `rows` is the single source of the rows both the keys and the modal
//!   use; refine its matching and grouping here (fuzzy subsequence over name
//!   and path, groups in source order) so the two cannot disagree.
use super::App;
use crate::ui::keymap::Action;
use crossterm::event::{KeyCode, KeyEvent};
use robotrun_core::{environments::Environment, protocol::Command, session::Session};

/// The picker's view state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PickerView {
    pub query: String,
    /// Row of `rows(session, query)`.
    pub cursor: usize,
}

/// One selectable row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerRow<'a> {
    Environment(&'a Environment),
    /// `robot.command` on `PATH`.
    RobotCommand,
}

/// Case-insensitive subsequence match.
pub fn matches(query: &str, text: &str) -> bool {
    let mut wanted = query.chars().flat_map(char::to_lowercase).peekable();
    for c in text.chars().flat_map(char::to_lowercase) {
        if wanted.peek() == Some(&c) {
            wanted.next();
        }
    }
    wanted.peek().is_none()
}

/// The rows matching `query`: discovered environments in their order, then
/// the robot command on `PATH`.
pub fn rows<'a>(session: &'a Session, query: &str) -> Vec<PickerRow<'a>> {
    let mut rows: Vec<PickerRow> = (session.environments().iter())
        .filter(|environment| {
            matches(query, &environment.name) || matches(query, &environment.root.to_string_lossy())
        })
        .map(PickerRow::Environment)
        .collect();
    if matches(query, "PATH") || matches(query, &session.config().robot) {
        rows.push(PickerRow::RobotCommand);
    }
    rows
}

impl App {
    /// Open the picker with the cursor on the environment in use.
    pub fn open_picker(&mut self) {
        let active = self
            .session
            .active_environment()
            .map(|e| e.interpreter.clone());
        let cursor = rows(&self.session, "")
            .iter()
            .position(|row| match row {
                PickerRow::Environment(environment) => {
                    Some(&environment.interpreter) == active.as_ref()
                }
                PickerRow::RobotCommand => active.is_none(),
            })
            .unwrap_or(0);
        self.picker = Some(PickerView {
            query: String::new(),
            cursor,
        });
    }

    /// The picker context's keys.
    pub(crate) fn picker_action(&mut self, action: Action, key: KeyEvent) -> Vec<Command> {
        let Some(picker) = &mut self.picker else {
            return vec![];
        };
        let length = rows(&self.session, &picker.query).len();
        match action {
            Action::PickerType => {
                if let KeyCode::Char(c) = key.code {
                    picker.query.push(c);
                    picker.cursor = 0;
                }
            }
            Action::PickerErase => {
                picker.query.pop();
                picker.cursor = 0;
            }
            Action::Down => picker.cursor = (picker.cursor + 1).min(length.saturating_sub(1)),
            Action::Up => picker.cursor = picker.cursor.saturating_sub(1),
            Action::PickerRescan => return vec![Command::RefreshEnvironments],
            Action::PickerClose => self.picker = None,
            Action::PickerSelect => {
                let query = picker.query.clone();
                let cursor = picker.cursor;
                let command = match rows(&self.session, &query).get(cursor) {
                    Some(PickerRow::Environment(environment)) => Command::SelectEnvironment {
                        interpreter: environment.interpreter.clone(),
                    },
                    Some(PickerRow::RobotCommand) => Command::SelectRobotCommand,
                    None => return vec![],
                };
                self.picker = None;
                return vec![command];
            }
            _ => {}
        }
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::matches;
    #[test]
    fn matching_is_a_case_insensitive_subsequence() {
        assert!(matches("", "anything"));
        assert!(matches("vn", ".venv"));
        assert!(matches("VEN", ".venv"));
        assert!(!matches("nev", ".venv"));
    }
}
