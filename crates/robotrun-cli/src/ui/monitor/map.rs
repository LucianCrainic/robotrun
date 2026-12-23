//! The map: a cell per planned test, a line per suite with its name and
//! numbers when that fits, one block of every test otherwise.
use super::{Data, cell, fit, lists};
use crate::{
    app::App,
    ui::{mouse::Grid, theme},
};
use ratatui::{
    style::Style,
    text::{Line, Span},
};
use robotrun_core::execution::results::Status;
use std::ops::Range;

/// Each status has its own glyph: the map must read without its colors.
const PASS: &str = "■";
const FAIL: &str = "✗";
const SKIP: &str = "▨";
const QUEUED: &str = "□";
const RUNNING: &str = "▣";

/// The columns of a card that are not content: borders and padding.
const FRAME: usize = 4;
/// The narrowest content that also has room for the suites' numbers.
const NUMBERS_FROM: usize = 54;

/// How the map lays out its cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shape {
    /// Each suite on its own lines, with its label (else one block).
    grouped: bool,
    /// Columns per test: 2 (`■ `) or 1 (`■`).
    cell: usize,
}
/// In order of preference.
const SHAPES: [Shape; 4] = [
    Shape {
        grouped: true,
        cell: 2,
    },
    Shape {
        grouped: true,
        cell: 1,
    },
    Shape {
        grouped: false,
        cell: 2,
    },
    Shape {
        grouped: false,
        cell: 1,
    },
];

/// The columns of a grouped map: the label's, the numbers' (0: not shown).
struct Columns {
    label: usize,
    numbers: usize,
}
fn digits(count: usize) -> usize {
    count.to_string().len()
}
/// The tests of the largest suite; its digits align every suite's numbers.
fn largest(data: &Data) -> usize {
    (data.groups.iter())
        .map(|group| group.tests.len())
        .max()
        .unwrap_or(0)
}
/// `12/45 ✗ 3`: the failures' room is kept, so the first one moves nothing.
fn numbers_width(data: &Data) -> usize {
    3 * digits(largest(data)) + 4
}
fn longest_label(data: &Data) -> usize {
    (data.groups.iter())
        .map(|group| Span::raw(group.label.as_str()).width())
        .max()
        .unwrap_or(0)
        .min(32)
}
fn columns(data: &Data, width: usize) -> Option<Columns> {
    let numbers = if width >= NUMBERS_FROM {
        numbers_width(data)
    } else {
        0
    };
    // A third of the width, or all that the largest suite's cells leave.
    let left = width.saturating_sub(2 * largest(data) + numbers + 2);
    let label = longest_label(data).min(left.max(width / 3));
    (label >= 4 && width >= label + 5).then_some(Columns { label, numbers })
}

/// Tests per line of a shape at `width`, if it can be drawn there at all.
fn per_line(data: &Data, shape: Shape, width: usize) -> Option<usize> {
    let width = if shape.grouped {
        let columns = columns(data, width)?;
        let numbers = columns.numbers + usize::from(columns.numbers > 0);
        width.checked_sub(columns.label + 1 + numbers)?
    } else {
        width
    };
    Some(width / shape.cell).filter(|&count| count > 0)
}
fn rows(data: &Data, shape: Shape, width: usize) -> Option<usize> {
    let per_line = per_line(data, shape, width)?;
    Some(if shape.grouped {
        (data.groups.iter())
            .map(|group| group.tests.len().div_ceil(per_line))
            .sum()
    } else {
        data.tests.len().div_ceil(per_line)
    })
}

/// The first shape that shows every test in `height` rows, else the densest.
/// With the screen to itself (`zoomed`) the map names the suites and scrolls.
pub(super) fn choose(data: &Data, width: usize, height: usize, zoomed: bool) -> Shape {
    let fits =
        |shape: &Shape| rows(data, *shape, width).is_some_and(|rows| zoomed || rows <= height);
    SHAPES.into_iter().find(fits).unwrap_or(SHAPES[3])
}
/// The rows, frame included, the map uses of at most `room` at `width`.
pub(super) fn height(data: &Data, width: u16, room: u16) -> u16 {
    let width = usize::from(width).saturating_sub(FRAME);
    let shape = choose(data, width, usize::from(room.saturating_sub(2)), false);
    let rows = rows(data, shape, width).unwrap_or(1).max(1);
    u16::try_from(rows + 2).unwrap_or(u16::MAX).min(room)
}
/// Whether a map `width` × `height`, frame included, says how each suite does.
pub(super) fn names_suites(data: &Data, width: u16, height: u16) -> bool {
    let width = usize::from(width).saturating_sub(FRAME);
    width >= NUMBERS_FROM
        && choose(data, width, usize::from(height).saturating_sub(2), false).grouped
}
/// The width, frame included, that gives every suite a single line.
pub(super) fn wanted_width(data: &Data) -> usize {
    let cells = 2 * largest(data);
    FRAME + longest_label(data) + 1 + cells + 1 + numbers_width(data)
}

pub(super) fn grid(data: &Data, shape: Shape, width: usize) -> Grid {
    let per_line = per_line(data, shape, width).unwrap_or(1);
    let mut grid = Grid {
        cell: shape.cell as u16,
        ..Grid::default()
    };
    if !shape.grouped {
        grid.tests.clone_from(&data.tests);
        let last = grid.tests.len();
        grid.lines = (0..last)
            .step_by(per_line)
            .map(|at| at..(at + per_line).min(last))
            .collect();
        return grid;
    }
    grid.x = columns(data, width).map_or(0, |columns| columns.label as u16 + 1);
    for group in &data.groups {
        for chunk in group.tests.chunks(per_line) {
            let start = grid.tests.len();
            grid.tests.extend(chunk.iter().map(|&at| data.tests[at]));
            grid.lines.push(start..grid.tests.len());
        }
    }
    grid
}

/// A test's glyph and style.
fn glyph(data: &Data, at: usize) -> (&'static str, Style) {
    if data.running == Some(data.tests[at]) {
        // Blinks with the spinner's clock, so the eye finds it.
        let on = (data.elapsed().as_millis() / 400).is_multiple_of(2);
        let style = if on {
            theme::accent()
        } else {
            theme::chip(theme::accent_color())
        };
        return (RUNNING, style);
    }
    match data.statuses[at] {
        Some(Status::Pass) => (PASS, theme::fg(theme::PASS)),
        Some(Status::Fail) => (FAIL, theme::bold(theme::FAIL)),
        Some(Status::Skip) => (SKIP, theme::fg(theme::SKIP)),
        None => (QUEUED, theme::dim()),
    }
}

/// The lines `shown` of the map; `selected` is an entry of `grid`.
pub(super) fn lines(
    data: &Data,
    shape: Shape,
    width: usize,
    grid: &Grid,
    shown: Range<usize>,
    selected: Option<usize>,
) -> Vec<Line<'static>> {
    // Entries of the grid in the order `grid` lists them.
    let order: Vec<usize> = if shape.grouped {
        (data.groups.iter())
            .flat_map(|group| group.tests.iter().copied())
            .collect()
    } else {
        (0..data.tests.len()).collect()
    };
    let columns = shape.grouped.then(|| columns(data, width)).flatten();
    // The first line of each group.
    let mut heads = std::collections::HashMap::new();
    if columns.is_some() {
        let mut entry = 0;
        for group in &data.groups {
            heads.insert(entry, group);
            entry += group.tests.len();
        }
    }
    shown
        .map(|line| {
            let range = grid.lines[line].clone();
            let head = heads.get(&range.start);
            let mut spans = vec![];
            if let Some(columns) = &columns {
                spans.push(match head {
                    Some(group) => {
                        let style = if data.tally(group).1 > 0 {
                            theme::bold(theme::FAIL)
                        } else {
                            theme::text()
                        };
                        Span::styled(format!("{} ", cell(&group.label, columns.label)), style)
                    }
                    None => Span::raw(" ".repeat(columns.label + 1)),
                });
            }
            for entry in range {
                let (glyph, style) = glyph(data, order[entry]);
                let style = if selected == Some(entry) {
                    theme::chip(style.fg.unwrap_or(theme::FG))
                } else {
                    style
                };
                spans.push(Span::styled(glyph, style));
                if shape.cell == 2 {
                    spans.push(Span::raw(" "));
                }
            }
            let mut line = Line::from(spans);
            if let (Some(columns), Some(group)) = (columns.as_ref(), head)
                && columns.numbers > 0
            {
                let pad = width.saturating_sub(line.width() + columns.numbers);
                line.spans.push(Span::raw(" ".repeat(pad)));
                line.spans.extend(numbers(data, group));
            }
            line
        })
        .collect()
}
/// `12/45 ✗ 3`, in `numbers_width` columns.
fn numbers(data: &Data, group: &super::Group) -> Vec<Span<'static>> {
    let digits = digits(largest(data));
    let (pass, fail, skip) = data.tally(group);
    let done = pass + fail + skip;
    let total = group.tests.len();
    let style = if done > 0 {
        theme::info()
    } else {
        theme::muted()
    };
    let mut spans = vec![Span::styled(
        format!("{done:>digits$}/{total:<digits$}"),
        style,
    )];
    spans.push(if fail > 0 {
        Span::styled(format!(" {FAIL} {fail:<digits$}"), theme::bold(theme::FAIL))
    } else {
        Span::raw(" ".repeat(digits + 3))
    });
    spans
}

/// `■ pass  ✗ fail  ▨ skip  □ queued  ▣ running`, when it fits whole.
pub(super) fn legend(room: usize) -> Option<Line<'static>> {
    let mut spans = vec![Span::raw(" ")];
    for (at, (glyph, label, style)) in [
        (PASS, "pass", theme::fg(theme::PASS)),
        (FAIL, "fail", theme::bold(theme::FAIL)),
        (SKIP, "skip", theme::fg(theme::SKIP)),
        (QUEUED, "queued", theme::dim()),
        (RUNNING, "running", theme::accent()),
    ]
    .into_iter()
    .enumerate()
    {
        let gap = if at > 0 { "  " } else { "" };
        spans.push(Span::raw(gap));
        spans.push(Span::styled(glyph, style));
        spans.push(Span::styled(format!(" {label}"), theme::muted()));
    }
    spans.push(Span::raw(" "));
    let line = Line::from(spans);
    (line.width() <= room).then_some(line)
}
/// What the selected cell is: its status, name, suite and duration.
pub(super) fn caption(app: &App, data: &Data, test: usize, room: usize) -> Line<'static> {
    let project = app.session.project();
    let at = data.tests.iter().position(|&t| t == test);
    let (glyph, style) = at.map_or((QUEUED, theme::dim()), |at| glyph(data, at));
    let tests = &project.tests[test];
    let mut spans = vec![
        Span::raw(" "),
        Span::styled(glyph, style),
        Span::styled(format!(" {}", tests.name), theme::bold(theme::FG)),
    ];
    if let Some(took) = lists::took(app, data, test) {
        spans.push(Span::styled(format!("  {took}"), theme::info()));
    }
    let suite = lists::suite_label(&tests.suite_name);
    spans.push(Span::styled(format!("  {suite}"), theme::muted()));
    let mut line = fit(Line::from(spans), room.saturating_sub(1));
    line.spans.push(Span::raw(" "));
    line
}
