//! ADR 0002 §7 information homes, checked on rendered screens: every fact
//! has one home, so it is drawn once.
use super::{
    layout,
    render_tests::{State, state},
};
use crate::{
    app::{App, Pane, TOAST},
    testing::{command, draw, press, rows, small},
};
use crossterm::event::KeyCode;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier},
};
use robotrun_core::{execution::results::Status, protocol::Command};
use std::time::{Duration, Instant};

const SIZES: [(u16, u16); 4] = [(120, 35), (100, 30), (80, 24), (70, 20)];
/// Idle, running, finished with failures, History focused, picker open,
/// results reset, and every layout mode.
const CHECKED: [State; 13] = [
    State::Explorer,
    State::Source,
    State::Output,
    State::Search,
    State::Running,
    State::Results,
    State::HistoryDetail,
    State::Picker,
    State::Reset,
    State::Stacked,
    State::ExplorerOnly,
    State::DetailOnly,
    State::Zoomed,
];

/// The screen as rows, with the History pane's body blanked: its run list
/// carries per-run counts, which are history, not the header's aggregate.
fn outside_history(app: &App, buffer: &Buffer) -> Vec<String> {
    let area = buffer.area;
    let detail = layout::areas(app, area)
        .detail
        .filter(|_| app.pane == Pane::History);
    let inside = |x: u16, y: u16, rect: Rect| {
        x > rect.x && x + 1 < rect.right() && y > rect.y && y + 1 < rect.bottom()
    };
    (0..area.height)
        .map(|y| {
            (0..area.width)
                .map(|x| match detail {
                    Some(rect) if inside(x, y, rect) => " ",
                    _ => buffer[(x, y)].symbol(),
                })
                .collect()
        })
        .collect()
}
/// The header's aggregate counts, e.g. `✓ 1  ✗ 1  ↷ 1` or `✗ 2`, if it shows any.
fn header_counts(header: &str) -> Option<String> {
    let start = header.find(['✓', '✗', '↷'])?;
    let counts: Vec<&str> = header[start..]
        .split("  ")
        .take_while(|count| count.starts_with(['✓', '✗', '↷']))
        .map(|count| {
            let end = count.find(|c: char| !"✓✗↷ 0123456789".contains(c));
            &count[..end.unwrap_or(count.len())]
        })
        .collect();
    Some(counts.join("  ").trim().to_owned())
}

#[test]
fn every_fact_has_one_home_in_every_state_layout_and_size() {
    let mut broken = vec![];
    let checked = (CHECKED.into_iter()).flat_map(|which| [(which, false), (which, true)]);
    for (which, selected) in checked {
        for (width, height) in SIZES {
            let (_directory, mut app) = state(which);
            if selected {
                command(&mut app, Command::SelectAllMatching);
            }
            let buffer = draw(&mut app, width, height);
            let screen = rows(&buffer);
            let text = screen.join("\n");
            let mut fail = |what: String| {
                broken.push(format!(
                    "{which:?} selected={selected} {width}×{height}: {what}\n{text}"
                ));
            };
            // The header's aggregate counts appear once, outside History.
            if let Some(counts) = header_counts(&screen[0]) {
                let outside = outside_history(&app, &buffer).join("\n");
                let times = outside.matches(&counts).count();
                if times != 1 {
                    fail(format!("{counts:?} drawn {times} times"));
                }
            }
            // The selection count lives in the explorer's top border.
            let count = format!("{} selected", app.session.selected().len());
            let times = text.matches(&count).count();
            let explorer = layout::areas(&app, buffer.area).explorer.is_some();
            if times > 1 || (selected && explorer && times != 1) {
                fail(format!("{count:?} drawn {times} times"));
            }
            if text.matches("[ ]").count() > 1 {
                fail("more than one [ ]".into());
            }
            for dashes in ["---", "- - -", "╌", "┄"] {
                if text.contains(dashes) {
                    fail(format!("a dashed rule {dashes:?}"));
                }
            }
            // The bottom chrome is exactly one row: the footer, with the
            // mode pill, directly below a closing border.
            let last = screen.len() - 1;
            let mode = app.mode();
            let footer_rows: Vec<usize> = (screen.iter().enumerate())
                .filter(|(_, row)| row.trim_start().starts_with(&format!("{mode} ")))
                .map(|(at, _)| at)
                .collect();
            if footer_rows != [last] {
                fail(format!("the {mode} footer is on rows {footer_rows:?}"));
            }
            if !screen[last - 1].contains('╰') {
                fail("the row above the footer closes no pane".into());
            }
        }
    }
    assert!(broken.is_empty(), "{}", broken.join("\n\n"));
}

#[test]
fn the_header_counts_are_the_run_aggregate() {
    let (_directory, mut app) = state(State::Results);
    let screen = rows(&draw(&mut app, 120, 35));
    assert_eq!(header_counts(&screen[0]).as_deref(), Some("✓ 1  ✗ 1  ↷ 1"));
    assert!(screen[0].contains("FAILED"));
}

#[test]
fn the_header_leaves_zero_counts_out_like_history_rows() {
    // A run with one pass and one failure: no `↷0`.
    let (_directory, mut app) = small();
    crate::testing::start(&mut app, "sub/");
    crate::testing::finish(
        &mut app,
        crate::testing::results(vec![
            crate::testing::result("Project.Suite.Test 0", Status::Pass),
            crate::testing::result("Project.Suite.Test 1", Status::Fail),
        ]),
    );
    let screen = rows(&draw(&mut app, 120, 35));
    assert_eq!(header_counts(&screen[0]).as_deref(), Some("✓ 1  ✗ 1"));
    assert!(!screen[0].contains("↷0"), "{}", screen[0]);
    // A run that has not finished a test keeps a dim `✓ 0` in its place.
    let (_directory, mut app) = small();
    crate::testing::start(&mut app, "sub/");
    let buffer = draw(&mut app, 120, 35);
    let header = rows(&buffer).remove(0);
    assert_eq!(header_counts(&header).as_deref(), Some("✓ 0"), "{header}");
    let column = header[..header.find("✓ 0").unwrap()].chars().count() as u16;
    assert!(buffer[(column, 0)].modifier.contains(Modifier::DIM));
}

fn at(app: &mut App, start: Instant, after: Duration) {
    app.clock.instant = Some(start + after);
    app.tick();
}
fn footer(app: &mut App, width: u16) -> (String, Buffer) {
    let buffer = draw(app, width, 24);
    let row = rows(&buffer).pop().unwrap();
    (row, buffer)
}
/// The style of the first cell of `text` on the last row.
fn style_of(buffer: &Buffer, row: &str, text: &str) -> (Color, Modifier) {
    let column = row[..row.find(text).unwrap()].chars().count() as u16;
    let cell = &buffer[(column, buffer.area.height - 1)];
    (cell.fg, cell.modifier)
}

#[test]
fn info_toasts_sit_right_in_the_footer_and_fade_after_four_seconds() {
    let (_directory, mut app) = small();
    let start = Instant::now();
    app.clock.instant = Some(start);
    app.toast_info("Layout saved".into());
    assert!(app.animating(), "a toast keeps the clock running");
    let (row, buffer) = footer(&mut app, 120);
    assert!(row.trim_end().ends_with("Layout saved"), "{row}");
    assert!(row.trim_start().starts_with("EXPLORER "), "{row}");
    assert!(row.contains("help"), "{row}");
    assert!(!style_of(&buffer, &row, "Layout").1.contains(Modifier::DIM));
    // The last second dims it.
    at(&mut app, start, TOAST - Duration::from_millis(500));
    let (row, buffer) = footer(&mut app, 120);
    assert!(style_of(&buffer, &row, "Layout").1.contains(Modifier::DIM));
    at(&mut app, start, TOAST);
    assert!(app.toast.is_none());
    assert!(!app.animating(), "nothing left to animate");
    let (row, _) = footer(&mut app, 120);
    assert!(!row.contains("Layout saved"), "{row}");
}

#[test]
fn error_toasts_stay_red_until_the_next_key() {
    let (_directory, mut app) = small();
    let start = Instant::now();
    app.clock.instant = Some(start);
    app.toast_error("Could not save the state".into());
    assert!(!app.animating(), "an error toast does not tick");
    at(&mut app, start, Duration::from_secs(60));
    let (row, buffer) = footer(&mut app, 120);
    assert!(
        row.trim_end().ends_with("Could not save the state"),
        "{row}"
    );
    let (color, modifier) = style_of(&buffer, &row, "Could");
    assert_eq!(color, super::theme::FAIL);
    assert!(modifier.contains(Modifier::BOLD));
    press(&mut app, KeyCode::Char('j'));
    assert!(app.toast.is_none());
}

#[test]
fn a_long_toast_keeps_the_mode_the_first_keys_and_help() {
    let (_directory, mut app) = small();
    app.toast_info(
        "A very long message that would otherwise take over the whole footer row".into(),
    );
    for width in [120, 80, 70] {
        let (row, _) = footer(&mut app, width);
        assert!(row.trim_start().starts_with("EXPLORER "), "{row}");
        assert!(row.contains("Space"), "{width}: {row}");
        assert!(row.contains("help"), "{width}: {row}");
        let toast = row.find("A very").unwrap_or(row.len());
        assert!(
            row[toast..].chars().count() <= usize::from(width) / 2 + 1,
            "{row}"
        );
    }
}

#[test]
fn a_failed_run_toasts_its_failures_and_where_to_look() {
    let (_directory, mut app) = state(State::Running);
    let start = Instant::now();
    app.clock.instant = Some(start);
    crate::testing::finish(
        &mut app,
        crate::testing::results(vec![crate::testing::result(
            "Project.Suite.Test 1",
            Status::Fail,
        )]),
    );
    let toast = app.toast.as_ref().expect("a toast");
    assert_eq!(toast.text, "1 failed · F reruns failures · H history");
    let (row, _) = footer(&mut app, 120);
    assert!(
        row.contains("1 failed · F reruns failures · H history"),
        "{row}"
    );
}

#[test]
fn a_narrow_footer_keeps_the_failure_count_and_drops_the_toast_asides() {
    let (_directory, mut app) = state(State::Running);
    app.clock.instant = Some(Instant::now());
    crate::testing::finish(
        &mut app,
        crate::testing::results(vec![crate::testing::result(
            "Project.Suite.Test 1",
            Status::Fail,
        )]),
    );
    let (row, _) = footer(&mut app, 80);
    // The footer offers the keys the asides named; the toast is not cut.
    assert!(row.contains("F rerun failed"), "{row}");
    assert!(row.trim_end().ends_with("1 failed"), "{row}");
    assert!(!row.contains('…'), "{row}");
    assert!(!row.contains("reruns failures"), "{row}");
}
