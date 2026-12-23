//! Mouse hit-testing (`tui.mouse`). Rendering records where the last frame
//! put the clickable things (`App::regions`, view state, reset every frame);
//! `hit` maps a cell to what is drawn there. `App::mouse` (app/mouse.rs)
//! decides what a click or the wheel does with it.
use super::keymap::Action;
use crate::app::{Card, Pane};
use ratatui::layout::{Position, Rect};
use std::ops::Range;

/// The rectangles of the last frame. Empty below the smallest workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Regions {
    /// The explorer frame.
    pub explorer: Option<Rect>,
    /// The tree's rows: their area, the first row drawn, the rows there are.
    pub tree: Option<Rows>,
    /// The detail frame and the tab it showed.
    pub detail: Option<(Rect, Pane)>,
    /// The tab titles in the detail frame's top border.
    pub tabs: Vec<(Rect, Pane)>,
    /// History's run list.
    pub history_list: Option<Rows>,
    /// History's detail of the cursor's run.
    pub history_detail: Option<Rect>,
    /// The monitor's cards.
    pub monitor: Vec<CardRegion>,
}

/// A card of the monitor and the tests in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardRegion {
    pub card: Card,
    pub area: Rect,
    /// Where its lines go.
    pub content: Rect,
    /// The first line drawn.
    pub offset: usize,
    pub grid: Grid,
    /// The entry of `grid.tests` the selection is on.
    pub current: Option<usize>,
}
impl CardRegion {
    /// The entry drawn at `at`.
    fn entry(&self, at: Position) -> Option<usize> {
        if !self.content.contains(at) {
            return None;
        }
        let line = self.offset + usize::from(at.y - self.content.y);
        let range = self.grid.lines.get(line)?;
        let column = (at.x - self.content.x).checked_sub(self.grid.x)?;
        let entry = range.start + usize::from(column / self.grid.cell.max(1));
        (entry < range.end).then_some(entry)
    }
}

/// Tests laid out in lines: one per line in a list, many in the map.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grid {
    /// Project tests, in reading order.
    pub tests: Vec<usize>,
    /// The entries of `tests` on each line; never empty.
    pub lines: Vec<Range<usize>>,
    /// The first entry's column in the content, and the columns of each.
    pub x: u16,
    pub cell: u16,
}
impl Grid {
    /// One test per line, `width` wide.
    pub fn list(tests: Vec<usize>, width: u16) -> Self {
        Self {
            lines: (0..tests.len()).map(|at| at..at + 1).collect(),
            tests,
            x: 0,
            cell: width,
        }
    }
    /// The line entry `at` is on.
    pub fn line_of(&self, at: usize) -> usize {
        self.lines.partition_point(|line| line.end <= at)
    }
    /// The entry a movement key goes to from `at`; the first (or, going
    /// backwards from nowhere, the first too) when nothing is selected.
    pub fn step(&self, at: Option<usize>, action: Action, page: usize) -> Option<usize> {
        let last = self.tests.len().checked_sub(1)?;
        let Some(at) = at else {
            return Some(if action == Action::Bottom { last } else { 0 });
        };
        let at = at.min(last);
        let line = self.line_of(at);
        let column = at - self.lines[line].start;
        let onto = |line: usize| {
            let range = &self.lines[line.min(self.lines.len() - 1)];
            (range.start + column).min(range.end - 1)
        };
        Some(match action {
            Action::Down => onto(line + 1),
            Action::Up => onto(line.saturating_sub(1)),
            Action::PageDown => onto(line + page),
            Action::PageUp => onto(line.saturating_sub(page)),
            Action::Right => (at + 1).min(last),
            Action::Left => at.saturating_sub(1),
            Action::Top => 0,
            Action::Bottom => last,
            _ => at,
        })
    }
}

/// A list drawn one item per row from `offset`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rows {
    pub area: Rect,
    pub offset: usize,
    pub total: usize,
}
impl Rows {
    /// The item drawn on screen row `y`, if any.
    fn item(&self, y: u16) -> Option<usize> {
        let item = self.offset + usize::from(y - self.area.y);
        (item < self.total).then_some(item)
    }
}

/// What is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// A detail tab's title.
    Tab(Pane),
    /// A tree row.
    TreeRow(usize),
    /// The explorer frame elsewhere.
    Explorer,
    /// A History list row.
    HistoryRow(usize),
    /// History's detail.
    HistoryDetail,
    /// The detail frame elsewhere, showing this tab.
    Detail(Pane),
    /// A card of the monitor, and the entry of its grid there.
    Card(Card, Option<usize>),
}

impl Regions {
    /// What the last frame drew at (`column`, `row`).
    pub fn hit(&self, column: u16, row: u16) -> Option<Target> {
        let at = Position::new(column, row);
        let inside = |rect: &Rect| rect.contains(at);
        if let Some(region) = self.monitor.iter().find(|region| inside(&region.area)) {
            return Some(Target::Card(region.card, region.entry(at)));
        }
        if let Some((_, pane)) = self.tabs.iter().find(|(rect, _)| inside(rect)) {
            return Some(Target::Tab(*pane));
        }
        if let Some(rows) = self.tree.filter(|rows| inside(&rows.area)) {
            return Some(rows.item(row).map_or(Target::Explorer, Target::TreeRow));
        }
        if self.explorer.is_some_and(|rect| inside(&rect)) {
            return Some(Target::Explorer);
        }
        if let Some(rows) = self.history_list.filter(|rows| inside(&rows.area)) {
            return Some(
                rows.item(row)
                    .map_or(Target::Detail(Pane::History), Target::HistoryRow),
            );
        }
        if self.history_detail.is_some_and(|rect| inside(&rect)) {
            return Some(Target::HistoryDetail);
        }
        let (_, pane) = self.detail.filter(|(rect, _)| inside(rect))?;
        Some(Target::Detail(pane))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_hits_the_innermost_region_drawn_there() {
        let regions = Regions {
            explorer: Some(Rect::new(0, 1, 40, 20)),
            tree: Some(Rows {
                area: Rect::new(1, 2, 38, 18),
                offset: 10,
                total: 12,
            }),
            detail: Some((Rect::new(40, 1, 60, 20), Pane::History)),
            tabs: vec![
                (Rect::new(43, 1, 8, 1), Pane::Source),
                (Rect::new(54, 1, 8, 1), Pane::Output),
            ],
            history_list: Some(Rows {
                area: Rect::new(41, 2, 58, 3),
                offset: 0,
                total: 2,
            }),
            history_detail: Some(Rect::new(41, 6, 58, 14)),
            monitor: vec![],
        };
        assert_eq!(regions.hit(43, 1), Some(Target::Tab(Pane::Source)));
        assert_eq!(regions.hit(61, 1), Some(Target::Tab(Pane::Output)));
        assert_eq!(regions.hit(52, 1), Some(Target::Detail(Pane::History)));
        // Rows count from the first one drawn; below the last is the frame.
        assert_eq!(regions.hit(5, 2), Some(Target::TreeRow(10)));
        assert_eq!(regions.hit(5, 3), Some(Target::TreeRow(11)));
        assert_eq!(regions.hit(5, 4), Some(Target::Explorer));
        assert_eq!(regions.hit(0, 1), Some(Target::Explorer));
        assert_eq!(regions.hit(41, 3), Some(Target::HistoryRow(1)));
        assert_eq!(regions.hit(41, 4), Some(Target::Detail(Pane::History)));
        assert_eq!(regions.hit(60, 10), Some(Target::HistoryDetail));
        assert_eq!(regions.hit(99, 20), Some(Target::Detail(Pane::History)));
        assert_eq!(regions.hit(100, 5), None);
        assert_eq!(Regions::default().hit(5, 5), None);
    }

    /// Two suites: five tests over two lines, then two.
    fn grid() -> Grid {
        Grid {
            tests: (10..17).collect(),
            lines: vec![0..3, 3..5, 5..7],
            x: 4,
            cell: 2,
        }
    }

    #[test]
    fn movement_in_a_grid_keeps_the_column_and_stops_at_the_edges() {
        let grid = grid();
        let step = |at, action| grid.step(at, action, 2);
        assert_eq!(step(None, Action::Down), Some(0));
        assert_eq!(step(None, Action::Bottom), Some(6));
        assert_eq!(step(Some(1), Action::Down), Some(4));
        assert_eq!(step(Some(2), Action::Down), Some(4), "a shorter line");
        assert_eq!(step(Some(6), Action::Down), Some(6));
        assert_eq!(step(Some(6), Action::Up), Some(4));
        assert_eq!(step(Some(0), Action::Up), Some(0));
        assert_eq!(step(Some(2), Action::Right), Some(3), "onto the next line");
        assert_eq!(step(Some(0), Action::Left), Some(0));
        assert_eq!(step(Some(6), Action::Right), Some(6));
        assert_eq!(step(Some(1), Action::PageDown), Some(6));
        assert_eq!(step(Some(6), Action::PageUp), Some(1));
        assert_eq!(step(Some(4), Action::Top), Some(0));
        assert_eq!(Grid::default().step(None, Action::Down, 2), None);
    }

    #[test]
    fn a_cell_of_the_map_hits_its_test_and_the_label_only_the_card() {
        let regions = Regions {
            monitor: vec![CardRegion {
                card: Card::Map,
                area: Rect::new(0, 0, 20, 4),
                content: Rect::new(2, 1, 16, 2),
                offset: 1,
                grid: grid(),
                current: None,
            }],
            ..Regions::default()
        };
        let card = |entry| Some(Target::Card(Card::Map, entry));
        assert_eq!(regions.hit(6, 1), card(Some(3)));
        assert_eq!(regions.hit(9, 1), card(Some(4)));
        assert_eq!(regions.hit(10, 1), card(None), "past the line's tests");
        assert_eq!(regions.hit(3, 1), card(None), "the suite's name");
        assert_eq!(regions.hit(6, 2), card(Some(5)));
        assert_eq!(regions.hit(0, 0), card(None), "the border");
        assert_eq!(regions.hit(20, 0), None);
    }
}
