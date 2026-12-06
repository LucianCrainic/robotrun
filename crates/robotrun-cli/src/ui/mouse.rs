//! Mouse hit-testing (`tui.mouse`). Rendering records where the last frame
//! put the clickable things (`App::regions`, view state, reset every frame);
//! `hit` maps a cell to what is drawn there. `App::mouse` (app/mouse.rs)
//! decides what a click or the wheel does with it.
use crate::app::Pane;
use ratatui::layout::{Position, Rect};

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
}

impl Regions {
    /// What the last frame drew at (`column`, `row`).
    pub fn hit(&self, column: u16, row: u16) -> Option<Target> {
        let at = Position::new(column, row);
        let inside = |rect: &Rect| rect.contains(at);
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
}
