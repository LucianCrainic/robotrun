//! Monitor mode's view state: when each test of the active run finished, so
//! the monitor can draw the run's pace and its latest results (the session
//! keeps statuses, not times; this is what the TUI saw arrive), and which
//! card and test the user is on.
//!
//! One test is selected at a time, by id, whatever the card: a failure
//! picked in the list is the same test in the map, and it stays selected
//! while newer results push its row down.
use super::{App, Pane, View};
use crate::ui::keymap::Action;
use robotrun_core::{execution::results::Status, protocol::Command, tree::NodeKind};
use std::{collections::HashMap, time::Instant};

/// A card of the monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Card {
    /// A cell per test.
    Map,
    Failures,
    /// The newest results.
    Latest,
    Slowest,
    /// Progress per suite file.
    Suites,
    /// Tests finished over time.
    Pace,
}
impl Card {
    /// The order `Tab` goes through them in.
    pub const ALL: [Card; 6] = [
        Card::Map,
        Card::Failures,
        Card::Latest,
        Card::Slowest,
        Card::Suites,
        Card::Pace,
    ];
}

/// A test of the active run that finished.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finish {
    pub id: String,
    pub status: Status,
    /// When the TUI learnt of it (the time its status arrived).
    pub at: Instant,
}

#[derive(Clone, Debug, Default)]
pub struct MonitorView {
    /// Oldest first.
    pub finishes: Vec<Finish>,
    /// Test id to its entry in `finishes`.
    index: HashMap<String, usize>,
    /// A run is being recorded: from `RunStarted` to its `RunEnded`.
    recording: bool,
    /// The card with the keys, once the user went to one.
    pub focus: Option<Card>,
    /// The focused card fills the screen below the summary.
    pub zoomed: bool,
    /// The selected test's id.
    pub selected: Option<String>,
    /// The first line the focused card shows; drawing keeps the selection in view.
    pub offset: usize,
}

impl MonitorView {
    /// A run started: forget the previous one's finishes.
    pub fn start(&mut self) {
        self.finishes.clear();
        self.index.clear();
        self.recording = true;
        self.selected = None;
        self.offset = 0;
    }
    /// The run ended; its final statuses (from output.xml) arrive before this.
    pub fn end(&mut self) {
        self.recording = false;
    }
    /// A status arrived for `id` at `at`. A second status for the same test
    /// (output.xml settling what the console reported) keeps the first time.
    pub fn record(&mut self, id: &str, status: Status, at: Instant) {
        if !self.recording {
            return;
        }
        if let Some(&at) = self.index.get(id) {
            self.finishes[at].status = status;
            return;
        }
        self.index.insert(id.to_owned(), self.finishes.len());
        self.finishes.push(Finish {
            id: id.to_owned(),
            status,
            at,
        });
    }
}

impl App {
    /// Monitor mode's keys: the run's own actions, moving between and in the
    /// cards the last frame drew (`regions.monitor`), and the way back.
    pub(super) fn monitor_action(&mut self, action: Action) -> Vec<Command> {
        match action {
            // One step back: out of the zoom, then out of the monitor.
            Action::CloseMonitor if self.monitor.zoomed => self.monitor.zoomed = false,
            Action::CloseMonitor => self.view = View::Explorer,
            Action::OpenHelp => {
                self.view = View::Help;
                self.help_back = View::Monitor;
                self.help_scroll = 0;
            }
            Action::Quit => return vec![Command::Quit],
            Action::Cancel => return vec![Command::RequestCancel],
            Action::RerunFailed => {
                self.dialog_scroll = 0;
                return vec![Command::ReviewFailed];
            }
            Action::ReviewSelection => {
                self.dialog_scroll = 0;
                return vec![Command::ReviewSelection];
            }
            Action::CycleRerun => return self.cycle_rerun(),
            Action::NextCard => self.monitor_tab(true),
            Action::PrevCard => self.monitor_tab(false),
            Action::Zoom => {
                if self.monitor.focus.is_none() {
                    self.monitor_focus(Card::Map);
                }
                self.monitor.zoomed = !self.monitor.zoomed;
            }
            Action::Activate => return self.monitor_open_test(),
            _ => self.monitor_move(action, 1),
        }
        vec![]
    }

    pub(super) fn monitor_focus(&mut self, card: Card) {
        if self.monitor.focus != Some(card) {
            self.monitor.focus = Some(card);
            self.monitor.offset = 0;
        }
    }
    /// The next card on screen; every card in turn while one is zoomed.
    fn monitor_tab(&mut self, forward: bool) {
        let cards: Vec<Card> = if self.monitor.zoomed {
            Card::ALL.to_vec()
        } else {
            let drawn = &self.regions.monitor;
            (Card::ALL.into_iter())
                .filter(|card| drawn.iter().any(|region| region.card == *card))
                .collect()
        };
        let at =
            (self.monitor.focus).and_then(|focus| cards.iter().position(|card| *card == focus));
        let next = match (at, forward) {
            (None, true) => 0,
            (None, false) => cards.len().saturating_sub(1),
            (Some(at), true) => (at + 1) % cards.len(),
            (Some(at), false) => (at + cards.len() - 1) % cards.len(),
        };
        if let Some(card) = cards.get(next) {
            self.monitor_focus(*card);
        }
    }
    /// Move the selection in the focused card. Without one (or when it is
    /// not on screen) the failures take the keys, else the first card that
    /// lists a test.
    pub(super) fn monitor_move(&mut self, action: Action, times: usize) {
        let regions = &self.regions.monitor;
        let lists =
            |card: Card| (regions.iter()).position(|r| r.card == card && !r.grid.tests.is_empty());
        let at = match self.monitor.focus {
            Some(card) if regions.iter().any(|region| region.card == card) => lists(card),
            _ => [Card::Failures, Card::Map, Card::Latest]
                .into_iter()
                .find_map(lists),
        };
        let Some(at) = at else { return };
        let region = &mut self.regions.monitor[at];
        let page = usize::from(region.content.height).max(1);
        for _ in 0..times {
            region.current = region.grid.step(region.current, action, page);
        }
        let (card, test) = (region.card, region.current);
        self.monitor_focus(card);
        if let Some(test) = test {
            self.monitor_select(test);
        }
    }
    /// Select entry `at` of the focused card.
    pub(super) fn monitor_select(&mut self, at: usize) {
        let tests = (self.regions.monitor.iter())
            .find(|region| Some(region.card) == self.monitor.focus)
            .map(|region| &region.grid.tests);
        let test = tests.and_then(|tests| self.session.project().tests.get(*tests.get(at)?));
        self.monitor.selected = test.map(|test| test.id.clone());
    }

    /// `Enter`: the selected test in the workspace, its source and result in
    /// the detail. The groups above it open; a filter that hides it stays.
    fn monitor_open_test(&mut self) -> Vec<Command> {
        let Some(id) = self.monitor.selected.clone() else {
            return vec![];
        };
        let project = self.session.project();
        let Some(test) = project.tests.iter().position(|test| test.id == id) else {
            return vec![];
        };
        let tree = self.session.tree();
        if !self.session.matching().contains(&test) {
            let name = project.tests[test].name.clone();
            self.toast_info(format!(
                "The filter hides {name} · clear it to open the test"
            ));
            return vec![];
        }
        let mut commands: Vec<Command> = (tree.nodes().iter())
            .filter(|node| {
                node.kind != NodeKind::Test
                    && node.tests.contains(&test)
                    && !tree.expanded().contains(&node.key)
            })
            .map(|node| Command::SetExpanded {
                key: node.key.clone(),
                expanded: true,
            })
            .collect();
        self.follow_running = false;
        self.reveal = Some(id);
        self.show_pane(Pane::Source);
        commands.extend(self.persist());
        commands
    }
    /// The cursor on the test `monitor_open_test` asked for, now that its
    /// groups are open.
    pub(super) fn reveal(&mut self) {
        if let Some(id) = self.reveal.take()
            && let Some(row) = self.session.tree().row_of(&id)
        {
            self.cursor = row;
            self.source_scroll = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn finishes_are_recorded_once_per_test_and_only_during_a_run() {
        let mut monitor = MonitorView::default();
        let start = Instant::now();
        monitor.record("a", Status::Pass, start);
        assert!(monitor.finishes.is_empty(), "no run, nothing recorded");
        monitor.start();
        monitor.record("a", Status::Pass, start);
        monitor.record("b", Status::Fail, start + Duration::from_secs(1));
        // output.xml settles `a`: its status changes, its time stays.
        monitor.record("a", Status::Fail, start + Duration::from_secs(2));
        assert_eq!(monitor.finishes.len(), 2);
        assert_eq!(monitor.finishes[0].status, Status::Fail);
        assert_eq!(monitor.finishes[0].at, start);
        monitor.end();
        monitor.record("c", Status::Pass, start);
        assert_eq!(monitor.finishes.len(), 2);
        monitor.start();
        assert!(monitor.finishes.is_empty());
    }
}
