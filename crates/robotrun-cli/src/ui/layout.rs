//! Where the frame's regions go (design §Frame, §7): a header row, the body
//! in the current layout mode, and a footer row.
use crate::app::App;
use crate::config::Layout as Mode;
use ratatui::layout::{Constraint, Layout, Rect};

/// The smallest terminal the workspace is drawn in; below it a notice asks
/// for more room.
pub const MIN_WIDTH: u16 = 38;
pub const MIN_HEIGHT: u16 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Areas {
    pub header: Rect,
    /// Between header and footer.
    pub body: Rect,
    pub explorer: Option<Rect>,
    pub detail: Option<Rect>,
    pub footer: Rect,
}

/// Split `area` for `app`'s layout mode. A one-pane mode shows the focused pane.
pub fn areas(app: &App, area: Rect) -> Areas {
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(area);
    let split = u32::from(app.layout.split);
    let (explorer, detail) = match app.layout_mode() {
        Mode::Split => {
            let [left, right] = Layout::horizontal([
                Constraint::Ratio(split, 100),
                Constraint::Ratio(100 - split, 100),
            ])
            .areas(body);
            (Some(left), Some(right))
        }
        Mode::Stacked => {
            let [top, bottom] = Layout::vertical([
                Constraint::Ratio(split, 100),
                Constraint::Ratio(100 - split, 100),
            ])
            .areas(body);
            (Some(top), Some(bottom))
        }
        Mode::Explorer | Mode::Detail if app.detail_focus => (None, Some(body)),
        Mode::Explorer | Mode::Detail => (Some(body), None),
    };
    Areas {
        header,
        body,
        explorer,
        detail,
        footer,
    }
}

/// A rectangle of at most `width` × `height` centred in `area`.
pub fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

/// `rect` without a column on each side: content padding inside a frame.
pub fn padded(rect: Rect) -> Rect {
    Rect {
        x: rect.x.saturating_add(1).min(rect.right()),
        width: rect.width.saturating_sub(2),
        ..rect
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::small;

    #[test]
    fn modes_place_the_panes_and_one_pane_modes_follow_focus() {
        let (_directory, mut app) = small();
        let area = Rect::new(0, 0, 120, 30);
        app.layout.width = Some(120);
        let split = areas(&app, area);
        let (explorer, detail) = (split.explorer.unwrap(), split.detail.unwrap());
        assert_eq!((split.header.height, split.footer.height), (1, 1));
        assert_eq!(explorer.y, 1);
        assert_eq!(explorer.height, 28);
        assert_eq!(explorer.width + detail.width, 120);
        assert_eq!(detail.x, explorer.right());
        assert!((49..=52).contains(&explorer.width), "{explorer:?}");

        app.layout.chosen = Some(Mode::Stacked);
        let stacked = areas(&app, area);
        let (top, bottom) = (stacked.explorer.unwrap(), stacked.detail.unwrap());
        assert_eq!((top.width, bottom.width), (120, 120));
        assert_eq!(bottom.y, top.bottom());

        app.layout.chosen = Some(Mode::Explorer);
        let one = areas(&app, area);
        assert_eq!((one.explorer, one.detail), (Some(one.body), None));
        app.detail_focus = true;
        let one = areas(&app, area);
        assert_eq!((one.explorer, one.detail), (None, Some(one.body)));
    }

    #[test]
    fn centred_rectangles_fit_inside_their_area() {
        let area = Rect::new(2, 3, 40, 10);
        assert_eq!(centered(area, 20, 4), Rect::new(12, 6, 20, 4));
        assert_eq!(centered(area, 90, 90), area);
        assert_eq!(padded(Rect::new(0, 0, 1, 1)).width, 0);
    }
}
