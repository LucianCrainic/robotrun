//! Clicks and the wheel (`tui.mouse`), on what the last frame drew
//! (`ui::mouse::Regions`). A click does what the keys would: a tree row
//! moves the cursor there, a History row moves History's cursor (and loads
//! its run, like `j`/`k`), a tab title shows that tab, a test in a card of the
//! monitor is selected; the wheel scrolls the
//! pane under the pointer. While a modal or overlay is open, clicks do
//! nothing and the wheel scrolls only Help and the review.
use super::{App, HistoryFocus, Pane};
use crate::ui::{
    keymap::{Action, Context},
    mouse::Target,
};
use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use robotrun_core::protocol::{Command, Effect};
use std::time::Instant;

/// Lines (rows of the tree) one wheel notch scrolls.
pub const WHEEL: usize = 3;

impl App {
    /// map_mouse + apply.
    pub fn mouse(&mut self, event: MouseEvent, now: Instant) -> Vec<Effect> {
        let commands = self.map_mouse(event);
        self.apply(commands, now)
    }

    /// Pure input mapping, like `map_key`: updates view state and returns
    /// the commands to send. Ignored unless `tui.mouse` is on.
    pub fn map_mouse(&mut self, event: MouseEvent) -> Vec<Command> {
        let up = match event.kind {
            MouseEventKind::ScrollDown => false,
            MouseEventKind::ScrollUp => true,
            MouseEventKind::Down(MouseButton::Left) => return self.click(event.column, event.row),
            _ => return vec![],
        };
        if !self.tui.mouse {
            return vec![];
        }
        let context = self.contexts()[0];
        match context {
            Context::Explorer
            | Context::Source
            | Context::Output
            | Context::HistoryList
            | Context::HistoryDetail
            | Context::Monitor => self.wheel(event.column, event.row, up),
            // A modal's list scrolls wherever the pointer is.
            Context::Help | Context::Review | Context::DeleteConfirm => {
                let action = if up { Action::Up } else { Action::Down };
                for _ in 0..WHEEL {
                    self.perform(context, action, KeyEvent::from(KeyCode::Null));
                }
                vec![]
            }
            _ => vec![],
        }
    }

    /// Whether no modal, overlay or text field has the keys.
    fn workspace(&self) -> bool {
        matches!(
            self.contexts()[0],
            Context::Explorer
                | Context::Source
                | Context::Output
                | Context::HistoryList
                | Context::HistoryDetail
                | Context::Monitor
        )
    }

    fn click(&mut self, column: u16, row: u16) -> Vec<Command> {
        if !self.tui.mouse || !self.workspace() {
            return vec![];
        }
        // An error toast stays until the next key or click.
        if self.toast.as_ref().is_some_and(|toast| toast.error) {
            self.toast = None;
        }
        let Some(target) = self.regions.hit(column, row) else {
            return vec![];
        };
        match target {
            Target::Tab(pane) => {
                self.show_pane(pane);
                return self.persist();
            }
            Target::TreeRow(row) => {
                self.detail_focus = false;
                // The user took the cursor: stop following the running test.
                self.follow_running = false;
                if row != self.cursor {
                    self.cursor = row;
                    self.source_scroll = 0;
                }
            }
            Target::Explorer => self.detail_focus = false,
            Target::HistoryRow(row) => {
                self.detail_focus = true;
                self.history.focus = HistoryFocus::List;
                return self.history_move(row);
            }
            Target::HistoryDetail => {
                self.detail_focus = true;
                self.history.focus = HistoryFocus::Detail;
            }
            Target::Detail(_) => self.detail_focus = true,
            Target::Card(card, entry) => {
                self.monitor_focus(card);
                if let Some(entry) = entry {
                    self.monitor_select(entry);
                }
            }
        }
        vec![]
    }

    /// The wheel over a pane scrolls it, focused or not; `up` towards the top.
    fn wheel(&mut self, column: u16, row: u16, up: bool) -> Vec<Command> {
        let Some(target) = self.regions.hit(column, row) else {
            return vec![];
        };
        let lines = if up {
            -(WHEEL as isize)
        } else {
            WHEEL as isize
        };
        match target {
            // The tree keeps its cursor in view, so the wheel moves the cursor.
            Target::TreeRow(_) | Target::Explorer => {
                self.follow_running = false;
                let rows = self.session.tree().visible().len();
                let cursor = (self.cursor.saturating_add_signed(lines)).min(rows.saturating_sub(1));
                if cursor != self.cursor {
                    self.cursor = cursor;
                    self.source_scroll = 0;
                }
            }
            Target::HistoryRow(_) | Target::Detail(Pane::History) => {
                let row = self.history.cursor.saturating_add_signed(lines.signum());
                return self.history_move(row);
            }
            Target::HistoryDetail => {
                // Drawing clamps it to the last screenful.
                self.history.detail_scroll =
                    self.history.detail_scroll.saturating_add_signed(lines);
            }
            Target::Detail(Pane::Source) => {
                self.source_scroll = self.source_scroll.saturating_add_signed(lines);
            }
            Target::Detail(Pane::Output) => self.scroll_output(lines),
            Target::Tab(_) => {}
            // The view keeps the selection in it, so the wheel moves that.
            Target::Card(card, _) => {
                self.monitor_focus(card);
                let action = if up { Action::Up } else { Action::Down };
                self.monitor_move(action, WHEEL);
            }
        }
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::View;
    use crate::testing::{
        NAMES, console, draw, finish, press, result, results, rows, small, start, typing,
    };
    use crossterm::event::KeyModifiers;
    use robotrun_core::execution::results::Status;

    fn at(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }
    fn click(app: &mut App, column: u16, row: u16) -> Vec<Command> {
        app.map_mouse(at(MouseEventKind::Down(MouseButton::Left), column, row))
    }
    fn wheel(app: &mut App, down: bool, column: u16, row: u16) -> Vec<Command> {
        let kind = if down {
            MouseEventKind::ScrollDown
        } else {
            MouseEventKind::ScrollUp
        };
        app.map_mouse(at(kind, column, row))
    }
    /// The cell where `text` starts on the screen.
    fn find(app: &mut App, text: &str) -> (u16, u16) {
        let screen = rows(&draw(app, 120, 30));
        for (y, line) in screen.iter().enumerate() {
            if let Some(byte) = line.find(text) {
                let x = line[..byte].chars().count();
                return (x as u16, y as u16);
            }
        }
        panic!("{text:?} is not on screen:\n{}", screen.join("\n"));
    }
    fn mouse_app() -> (tempfile::TempDir, App) {
        let (directory, mut app) = small();
        app.tui.mouse = true;
        (directory, app)
    }
    /// Three finished runs, History shown.
    fn with_history() -> (tempfile::TempDir, App) {
        let (directory, mut app) = mouse_app();
        for _ in 0..3 {
            start(&mut app, "sub/");
            let tests = (NAMES.iter())
                .map(|name| result(&format!("Project.Suite.{name}"), Status::Pass))
                .collect();
            finish(&mut app, results(tests));
        }
        app.show_pane(Pane::History);
        (directory, app)
    }

    #[test]
    fn a_click_on_a_tree_row_moves_the_cursor_there_and_focuses_the_explorer() {
        let (_directory, mut app) = mouse_app();
        app.show_pane(Pane::Source);
        let (x, y) = find(&mut app, "Test 1");
        assert_eq!(click(&mut app, x, y), vec![]);
        assert_eq!(app.current_node().unwrap().label, "Test 1");
        assert!(!app.detail_focus);
        // Below the last row is the explorer: focus only.
        app.detail_focus = true;
        let (x, y) = find(&mut app, "Test 2");
        click(&mut app, x, y + 3);
        assert_eq!(app.current_node().unwrap().label, "Test 1");
        assert!(!app.detail_focus);
        // A click in the detail focuses it.
        let (x, y) = find(&mut app, "1 Source");
        click(&mut app, x, y + 5);
        assert!(app.detail_focus);
    }

    #[test]
    fn a_click_on_a_tab_title_shows_that_tab() {
        let (_directory, mut app) = mouse_app();
        let (x, y) = find(&mut app, "2 Output");
        let saved = click(&mut app, x + 3, y);
        assert_eq!((app.pane, app.detail_focus), (Pane::Output, true));
        assert!(
            matches!(&saved[..], [Command::SetFrontendState { .. }]),
            "{saved:?}"
        );
        let (x, y) = find(&mut app, "3 History");
        click(&mut app, x, y);
        assert_eq!(app.pane, Pane::History);
        let (x, y) = find(&mut app, "1 Source");
        click(&mut app, x + 7, y);
        assert_eq!(app.pane, Pane::Source);
        // The rule between two titles is no tab.
        let (x, y) = find(&mut app, " ─ 2 Output");
        click(&mut app, x + 1, y);
        assert_eq!(app.pane, Pane::Source);
    }

    #[test]
    fn a_click_on_a_history_row_moves_its_cursor_like_a_key() {
        let (_directory, mut app) = with_history();
        app.detail_focus = false;
        // The list starts on the detail frame's first inner row.
        let (x, y) = find(&mut app, "3 History");
        let second = &app.session.history()[1].id.clone();
        let sent = click(&mut app, x, y + 2);
        assert_eq!(sent, vec![Command::FocusRun { id: second.clone() }]);
        assert_eq!(app.history.cursor, 1);
        assert_eq!(
            (app.detail_focus, app.history.focus),
            (true, HistoryFocus::List)
        );
        // The same row again sends nothing, like a key that cannot move.
        assert_eq!(click(&mut app, x, y + 2), vec![]);
        // The detail below the list takes the keys.
        click(&mut app, x, y + 12);
        assert_eq!(app.history.focus, HistoryFocus::Detail);
    }

    #[test]
    fn the_wheel_scrolls_the_pane_under_the_pointer() {
        let (_directory, mut app) = with_history();
        // History's list under the pointer: its cursor moves a row.
        let (x, y) = find(&mut app, "3 History");
        let next = app.session.history()[1].id.clone();
        assert_eq!(
            wheel(&mut app, true, x, y + 1),
            vec![Command::FocusRun { id: next }]
        );
        // History's detail scrolls (drawing clamps it).
        wheel(&mut app, true, x, y + 12);
        assert_eq!(app.history.detail_scroll, WHEEL);
        wheel(&mut app, false, x, y + 12);
        assert_eq!(app.history.detail_scroll, 0);
        // The tree moves its cursor, focused or not; focus stays.
        app.cursor = 0;
        let (tx, ty) = find(&mut app, "Test 0");
        wheel(&mut app, true, tx, ty);
        assert_eq!((app.cursor, app.detail_focus), (3, true));
        wheel(&mut app, true, tx, ty);
        assert_eq!(app.cursor, 4, "clamped to the last row");
        wheel(&mut app, false, tx, ty);
        assert_eq!(app.cursor, 1);
        // Source scrolls.
        app.show_pane(Pane::Source);
        draw(&mut app, 120, 30);
        wheel(&mut app, true, x, y + 3);
        assert_eq!(app.source_scroll, WHEEL);
        // Output scrolls back from the newest line and stops following.
        let lines: Vec<String> = (0..30).map(|i| format!("line {i}")).collect();
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        console(&mut app, false, &lines);
        app.show_pane(Pane::Output);
        draw(&mut app, 120, 30);
        wheel(&mut app, false, x, y + 3);
        assert_eq!((app.log_scroll, app.follow_output), (WHEEL, false));
        wheel(&mut app, true, x, y + 3);
        assert_eq!((app.log_scroll, app.follow_output), (0, true));
    }

    #[test]
    fn modals_ignore_clicks_and_the_wheel_scrolls_only_their_lists() {
        let (_directory, mut app) = mouse_app();
        let (x, y) = find(&mut app, "Test 1");
        // Help: the wheel scrolls it, a click changes nothing.
        press(&mut app, KeyCode::Char('?'));
        draw(&mut app, 120, 30);
        assert_eq!(click(&mut app, x, y), vec![]);
        assert_eq!((app.view, app.cursor), (View::Help, 0));
        wheel(&mut app, true, 0, 0);
        assert_eq!(app.help_scroll, WHEEL);
        press(&mut app, KeyCode::Esc);
        // The review: the wheel scrolls it, a click outside does nothing.
        press(&mut app, KeyCode::Char('a'));
        press(&mut app, KeyCode::Char('r'));
        app.dialog_scroll = 0;
        draw(&mut app, 120, 30);
        assert_eq!(click(&mut app, x, y), vec![]);
        assert_eq!(app.cursor, 0);
        wheel(&mut app, true, x, y);
        assert_eq!(app.dialog_scroll, WHEEL);
        press(&mut app, KeyCode::Esc);
        // The filter popup and the search field: nothing.
        press(&mut app, KeyCode::Char('/'));
        typing(&mut app, "T");
        draw(&mut app, 120, 30);
        let before = (app.cursor, app.detail_focus, app.input);
        assert_eq!(click(&mut app, x, y), vec![]);
        assert_eq!(wheel(&mut app, true, x, y), vec![]);
        assert_eq!((app.cursor, app.detail_focus, app.input), before);
    }

    #[test]
    fn the_wheel_scrolls_the_delete_confirmation_and_a_click_cannot_answer_it() {
        let (_directory, mut app) = with_history();
        app.history.marks = (app.session.history().iter())
            .map(|entry| entry.id.clone())
            .collect();
        press(&mut app, KeyCode::Char('d'));
        assert!(app.session.pending_delete().is_some());
        // Three directories in a dialog with room for one.
        draw(&mut app, 60, 13);
        let (x, y) = (30, 6);
        assert_eq!(click(&mut app, x, y), vec![]);
        assert_eq!(wheel(&mut app, true, x, y), vec![]);
        draw(&mut app, 60, 13);
        assert!(app.dialog_scroll > 0, "{}", app.dialog_scroll);
        assert!(app.session.pending_delete().is_some());
    }

    #[test]
    fn without_tui_mouse_every_event_is_ignored() {
        let (_directory, mut app) = mouse_app();
        let (x, y) = find(&mut app, "Test 1");
        app.tui.mouse = false;
        assert_eq!(click(&mut app, x, y), vec![]);
        assert_eq!(wheel(&mut app, true, x, y), vec![]);
        assert_eq!(app.cursor, 0);
        // Below the smallest workspace nothing is clickable.
        app.tui.mouse = true;
        draw(&mut app, 20, 6);
        assert_eq!(click(&mut app, x, y), vec![]);
        assert_eq!(app.cursor, 0);
    }
}
