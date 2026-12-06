//! Layout view state (ADR 0002 D8, design §7): the mode, the split ratio and
//! zoom, persisted in the project state's `frontends.tui` table through
//! `Command::SetFrontendState` whenever they change.
use super::{App, Pane};
use crate::config::{Layout, TuiConfig};
use robotrun_core::{protocol::Command, state::FrontendState};

/// Below this many columns an automatic `split` becomes `stacked`.
pub const STACK_BELOW: u16 = 100;
/// `<` / `>` change the split by this many percent.
pub const SPLIT_STEP: u16 = 5;
/// The front-end's key in `ProjectState::frontends`.
pub const FRONTEND: &str = "tui";

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutView {
    /// The mode the user chose for this project (restored from the state or
    /// picked this session); `None` follows `[tui] layout` and the width.
    pub chosen: Option<Layout>,
    /// Explorer width (split) or height (stacked) in percent, 25–75.
    pub split: u16,
    /// While zoomed: the choice `z` restores.
    pub zoomed_from: Option<Option<Layout>>,
    /// Columns of the last frame drawn; `None` before the first.
    pub width: Option<u16>,
    /// The last frame was below the smallest workspace (`ui::layout::MIN_*`):
    /// it showed a notice instead of the workspace and its dialogs' detail.
    pub tiny: bool,
    /// The table last restored or sent, so only changes are sent.
    persisted: toml::Table,
}
impl LayoutView {
    pub fn new(tui: &TuiConfig) -> Self {
        Self {
            chosen: None,
            split: tui.split.clamp(
                *TuiConfig::SPLIT_RANGE.start(),
                *TuiConfig::SPLIT_RANGE.end(),
            ),
            zoomed_from: None,
            width: None,
            tiny: false,
            persisted: toml::Table::new(),
        }
    }
    pub fn zoomed(&self) -> bool {
        self.zoomed_from.is_some()
    }
}

fn mode_name(mode: Layout) -> &'static str {
    match mode {
        Layout::Split => "split",
        Layout::Stacked => "stacked",
        Layout::Explorer => "explorer",
        Layout::Detail => "detail",
    }
}
fn mode_of(name: &str) -> Option<Layout> {
    Some(match name {
        "split" => Layout::Split,
        "stacked" => Layout::Stacked,
        "explorer" => Layout::Explorer,
        "detail" => Layout::Detail,
        _ => return None,
    })
}
fn tab_name(pane: Pane) -> &'static str {
    match pane {
        Pane::Source => "source",
        Pane::Output => "output",
        Pane::History => "history",
    }
}
fn tab_of(name: &str) -> Option<Pane> {
    Some(match name {
        "source" => Pane::Source,
        "output" => Pane::Output,
        "history" => Pane::History,
        _ => return None,
    })
}

impl App {
    /// The mode drawn now: the chosen one, else `[tui] layout`, where an
    /// automatic `split` stacks below `STACK_BELOW` columns.
    pub fn layout_mode(&self) -> Layout {
        let layout = &self.layout;
        match layout.chosen {
            Some(mode) => mode,
            None => match self.tui.layout {
                Layout::Split if layout.width.is_some_and(|width| width < STACK_BELOW) => {
                    Layout::Stacked
                }
                mode => mode,
            },
        }
    }
    /// `z`: maximise the focused pane; again restores the previous mode. In a
    /// one-pane mode that was not zoomed, `z` returns to `split`.
    pub(crate) fn zoom(&mut self) {
        if let Some(previous) = self.layout.zoomed_from.take() {
            self.layout.chosen = previous;
            return;
        }
        match self.layout_mode() {
            Layout::Split | Layout::Stacked => {
                self.layout.zoomed_from = Some(self.layout.chosen);
                self.layout.chosen = Some(if self.detail_focus {
                    Layout::Detail
                } else {
                    Layout::Explorer
                });
            }
            Layout::Explorer | Layout::Detail => self.layout.chosen = Some(Layout::Split),
        }
    }
    /// `\`: split → stacked → explorer → detail → split; ends a zoom.
    pub(crate) fn cycle_layout(&mut self) {
        let next = match self.layout_mode() {
            Layout::Split => Layout::Stacked,
            Layout::Stacked => Layout::Explorer,
            Layout::Explorer => Layout::Detail,
            Layout::Detail => Layout::Split,
        };
        self.layout.zoomed_from = None;
        self.layout.chosen = Some(next);
        match next {
            Layout::Explorer => self.detail_focus = false,
            Layout::Detail => self.detail_focus = true,
            _ => {}
        }
    }
    /// `<` / `>`: the explorer's share in `SPLIT_STEP`s, clamped to 25–75.
    pub(crate) fn resize(&mut self, grow: bool) {
        let (low, high) = TuiConfig::SPLIT_RANGE.into_inner();
        let split = if grow {
            self.layout.split.saturating_add(SPLIT_STEP)
        } else {
            self.layout.split.saturating_sub(SPLIT_STEP)
        };
        self.layout.split = split.clamp(low, high);
    }

    /// The state table as the view is now: the un-zoomed chosen mode (a zoom
    /// is not remembered), the split and the detail tab, over whatever else
    /// the table holds.
    fn layout_table(&self) -> toml::Table {
        let mut table = (self.session.state().frontends.get(FRONTEND))
            .cloned()
            .unwrap_or_default();
        let chosen = match self.layout.zoomed_from {
            Some(previous) => previous,
            None => self.layout.chosen,
        };
        match chosen {
            Some(mode) => {
                table.insert("layout".into(), mode_name(mode).into());
            }
            None => {
                table.remove("layout");
            }
        }
        table.insert("split".into(), i64::from(self.layout.split).into());
        table.insert("detail_tab".into(), tab_name(self.pane).into());
        table
    }
    /// `SetFrontendState` when the persisted view changed since it was last
    /// restored or sent; nothing otherwise.
    pub(crate) fn persist(&mut self) -> Vec<Command> {
        let table = self.layout_table();
        if table == self.layout.persisted {
            return vec![];
        }
        self.layout.persisted = table.clone();
        vec![Command::SetFrontendState {
            frontend: FRONTEND.into(),
            state: FrontendState(table),
        }]
    }
    /// Adopt the saved mode, split and tab (after `Session::restore`); the
    /// result is the baseline `persist` compares against.
    pub(crate) fn restore_layout(&mut self) {
        if let Some(table) = self.session.state().frontends.get(FRONTEND).cloned() {
            if let Some(mode) = table
                .get("layout")
                .and_then(|v| v.as_str())
                .and_then(mode_of)
            {
                self.layout.chosen = Some(mode);
            }
            if let Some(split) = table.get("split").and_then(|v| v.as_integer()) {
                let (low, high) = TuiConfig::SPLIT_RANGE.into_inner();
                self.layout.split = split.clamp(low.into(), high.into()) as u16;
            }
            if let Some(pane) = table
                .get("detail_tab")
                .and_then(|v| v.as_str())
                .and_then(tab_of)
            {
                self.pane = pane;
            }
        }
        self.focus_for_mode();
        self.layout.persisted = self.layout_table();
    }
    /// A one-pane mode starts on its pane.
    pub(crate) fn focus_for_mode(&mut self) {
        match self.layout_mode() {
            Layout::Explorer => self.detail_focus = false,
            Layout::Detail => self.detail_focus = true,
            _ => {}
        }
    }
    /// The baseline for an app that never restores.
    pub(crate) fn init_layout(&mut self) {
        self.focus_for_mode();
        self.layout.persisted = self.layout_table();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{draw, rows, small};
    use crossterm::event::{KeyCode, KeyEvent};
    use robotrun_core::{session::Restore, state::ProjectState};
    use std::time::Instant;

    fn sent(app: &mut App, code: KeyCode) -> Vec<Command> {
        let commands = app.map_key(KeyEvent::from(code));
        app.apply(commands.clone(), Instant::now());
        commands
    }
    fn saved_layouts(commands: &[Command]) -> Vec<toml::Table> {
        (commands.iter())
            .filter_map(|command| match command {
                Command::SetFrontendState { frontend, state } if frontend == FRONTEND => {
                    Some(state.0.clone())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_automatic_split_stacks_below_one_hundred_columns() {
        let (_directory, mut app) = small();
        assert_eq!(app.layout_mode(), Layout::Split);
        draw(&mut app, 99, 30);
        assert_eq!(app.layout_mode(), Layout::Stacked);
        // Stacked: two full-width panes, one above the other.
        let screen = rows(&draw(&mut app, 80, 24));
        let tops: Vec<usize> = (screen.iter().enumerate())
            .filter(|(_, row)| row.starts_with('╭') && row.ends_with('╮'))
            .map(|(at, _)| at)
            .collect();
        assert_eq!(tops.len(), 2, "{}", screen.join("\n"));
        draw(&mut app, 100, 30);
        assert_eq!(app.layout_mode(), Layout::Split);
        // A chosen mode does not follow the width.
        app.layout.chosen = Some(Layout::Split);
        draw(&mut app, 80, 24);
        assert_eq!(app.layout_mode(), Layout::Split);
    }

    #[test]
    fn layout_keys_persist_only_when_the_saved_view_changes() {
        let (_directory, mut app) = small();
        // Moving the cursor changes nothing persisted.
        assert!(saved_layouts(&sent(&mut app, KeyCode::Char('j'))).is_empty());
        let cycled = saved_layouts(&sent(&mut app, KeyCode::Char('\\')));
        assert_eq!(cycled.len(), 1);
        assert_eq!(cycled[0]["layout"].as_str(), Some("stacked"));
        // The session holds the table; the next state write saves it.
        assert_eq!(app.session.state().frontends[FRONTEND], cycled[0]);
        let before = i64::from(app.layout.split);
        let grown = saved_layouts(&sent(&mut app, KeyCode::Char('>')));
        assert_eq!(grown[0]["split"].as_integer(), Some(before + 5));
        // At the limit, growing again changes nothing and sends nothing.
        for _ in 0..10 {
            sent(&mut app, KeyCode::Char('>'));
        }
        assert_eq!(app.layout.split, 75);
        assert!(saved_layouts(&sent(&mut app, KeyCode::Char('>'))).is_empty());
        // A zoom is not remembered: the un-zoomed mode is.
        let zoomed = saved_layouts(&sent(&mut app, KeyCode::Char('z')));
        assert!(zoomed.is_empty(), "{zoomed:?}");
        assert!(app.layout.zoomed());
        // A tab is remembered.
        let tab = saved_layouts(&sent(&mut app, KeyCode::Char('2')));
        assert_eq!(tab[0]["detail_tab"].as_str(), Some("output"));
    }

    #[test]
    fn a_saved_layout_is_restored_and_not_sent_back() {
        let (_directory, mut app) = small();
        let mut table = toml::Table::new();
        table.insert("layout".into(), "detail".into());
        table.insert("split".into(), 90.into());
        table.insert("detail_tab".into(), "history".into());
        table.insert("other".into(), "kept".into());
        let mut state = ProjectState::default();
        state.frontends.insert(FRONTEND.into(), table);
        let restore = Restore {
            state,
            ..Restore::default()
        };
        app.restore(restore, Instant::now());
        assert_eq!(app.layout.chosen, Some(Layout::Detail));
        assert_eq!(app.layout.split, 75, "clamped to the range");
        assert_eq!((app.pane, app.detail_focus), (Pane::History, true));
        // A key that does not change the saved view sends nothing.
        assert!(saved_layouts(&sent(&mut app, KeyCode::Char('j'))).is_empty());
        // Changing it keeps the table's other keys.
        let shrunk = saved_layouts(&sent(&mut app, KeyCode::Char('<')));
        assert_eq!(shrunk[0]["split"].as_integer(), Some(70));
        assert_eq!(shrunk[0]["other"].as_str(), Some("kept"));
    }

    #[test]
    fn zoom_maximises_the_focused_pane_and_restores_the_mode() {
        let (_directory, mut app) = small();
        app.detail_focus = true;
        app.zoom();
        assert_eq!(app.layout_mode(), Layout::Detail);
        app.zoom();
        assert_eq!(
            (app.layout_mode(), app.layout.chosen),
            (Layout::Split, None)
        );
        app.cycle_layout();
        app.cycle_layout();
        assert_eq!(app.layout_mode(), Layout::Explorer);
        assert!(!app.detail_focus);
        app.zoom();
        assert_eq!(
            app.layout_mode(),
            Layout::Split,
            "z in a one-pane mode splits"
        );
    }
}
