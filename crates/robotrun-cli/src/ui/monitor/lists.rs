//! The list cards: failures, latest results, slowest tests, suites. A row is
//! a glyph, a name, a note after it while there is room, and a number in a
//! column of its own on the right, which a long name never pushes out.
use super::{Data, Group, cell};
use crate::{
    app::{App, Card},
    ui::{chrome, mouse::Grid, theme},
};
use ratatui::{
    style::Style,
    text::{Line, Span},
};
use robotrun_core::{
    execution::results::{Status, plain_message},
    session::Verdict,
};
use std::time::Duration;

/// `1m 05s`, `~12.3s`: the durations' column.
const TIME: usize = 7;
/// The fewest columns of a note worth reading.
const NOTE_MIN: usize = 10;
/// From this room the suites get a column of their own.
const SUITES_FROM: usize = 60;

/// The last part of a suite's long name.
pub(super) fn suite_label(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// The project tests of a list card, first row first. A suite is a row with
/// the test to open for it: its first failure, else its first test.
pub(super) fn tests(app: &App, data: &Data, card: Card) -> Vec<usize> {
    match card {
        Card::Failures => failures(app, data),
        Card::Latest => latest(data),
        Card::Slowest => slowest(app, data),
        Card::Suites => (data.groups.iter())
            .filter_map(|group| {
                let failed = (group.tests.iter())
                    .find(|&&at| data.statuses[at] == Some(Status::Fail))
                    .or(group.tests.first())?;
                Some(data.tests[*failed])
            })
            .collect(),
        Card::Map | Card::Pace => vec![],
    }
}
/// Newest first.
fn failures(app: &App, data: &Data) -> Vec<usize> {
    if data.finishes.is_empty() {
        return (data.tests.iter().zip(&data.statuses))
            .filter(|(_, status)| **status == Some(Status::Fail))
            .map(|(&test, _)| test)
            .collect();
    }
    (data.finishes.iter().rev())
        .map(|(test, _, _)| *test)
        .filter(|&test| app.session.status_of(test) == Some(Status::Fail))
        .collect()
}
/// Newest first.
fn latest(data: &Data) -> Vec<usize> {
    if data.finishes.is_empty() {
        return (data.tests.iter().zip(&data.statuses).rev())
            .filter(|(_, status)| status.is_some())
            .map(|(&test, _)| test)
            .collect();
    }
    (data.finishes.iter().rev())
        .map(|(test, _, _)| *test)
        .collect()
}
/// From output.xml, else from when each finished.
fn slowest(app: &App, data: &Data) -> Vec<usize> {
    let mut timed: Vec<(usize, Duration)> = (data.tests.iter())
        .filter_map(|&test| Some((test, duration(app, data, test)?.0)))
        .collect();
    timed.sort_by_key(|(_, took)| std::cmp::Reverse(*took));
    timed.into_iter().map(|(test, _)| test).collect()
}

/// How long a test took, and whether Robot said so (else it is about the
/// time since the test before it finished).
fn duration(app: &App, data: &Data, test: usize) -> Option<(Duration, bool)> {
    let exact = app.session.test_result(test).and_then(|r| r.elapsed);
    exact
        .map(|took| (took, true))
        .or_else(|| data.gaps.get(&test).map(|took| (*took, false)))
}
/// `0.4s`, or `~0.4s` for an estimate.
pub(super) fn took(app: &App, data: &Data, test: usize) -> Option<String> {
    let (took, exact) = duration(app, data, test)?;
    let about = if exact { "" } else { "~" };
    Some(format!("{about}{}", chrome::duration(took)))
}

/// The entry of `grid` a card follows while the run goes on.
pub(super) fn running_entry(app: &App, data: &Data, card: Card, grid: &Grid) -> Option<usize> {
    let running = data.running?;
    let tests = &app.session.project().tests;
    match card {
        Card::Map => grid.tests.iter().position(|&test| test == running),
        Card::Suites => {
            (grid.tests.iter()).position(|&test| tests[test].path == tests[running].path)
        }
        _ => None,
    }
}

/// What an empty card says.
pub(super) fn empty(data: &Data, card: Card) -> &'static str {
    if data.verdict == Verdict::Idle && !data.active {
        return "Nothing has run yet";
    }
    match card {
        Card::Failures if data.active => "No failures so far",
        Card::Failures => "No failures",
        Card::Slowest => "No durations yet",
        Card::Pace if !data.own => "Recorded only for runs watched here",
        Card::Pace => "No test has finished yet",
        _ => "No results yet",
    }
}

/// Row `at` of a list card: ` ✗ name  note      0.4s `, `width` wide.
pub(super) fn line(
    app: &App,
    data: &Data,
    card: Card,
    at: usize,
    test: usize,
    width: usize,
) -> Line<'static> {
    if card == Card::Suites {
        return suite(data, &data.groups[at], width);
    }
    let session = &app.session;
    let tests = &session.project().tests[test];
    let suite = suite_label(&tests.suite_name);
    // The first line of the message, once Robot reported it.
    let message = (session.test_result(test))
        .filter(|_| card == Card::Failures)
        .and_then(|result| {
            plain_message(&result.message)
                .lines()
                .next()
                .map(str::to_owned)
        })
        .filter(|message| !message.trim().is_empty());
    let note = match &message {
        Some(message) => Note::Message(message),
        None => Note::Suite(suite),
    };
    let time = took(app, data, test).unwrap_or_default();
    let glyph = match session.status_of(test) {
        Some(status) => {
            let style = if status == Status::Fail {
                theme::bold(theme::FAIL)
            } else {
                theme::fg(theme::status_color(status))
            };
            Span::styled(theme::icons(app.tui.icons).status(status), style)
        }
        None => Span::raw(" "),
    };
    row(glyph, &tests.name, note, &time, width)
}

/// What follows a name.
enum Note<'a> {
    /// Right after the name, in the room it leaves.
    Message(&'a str),
    /// In a column, the same on every row, when the card is wide.
    Suite(&'a str),
}

fn row(
    glyph: Span<'static>,
    name: &str,
    note: Note<'_>,
    time: &str,
    width: usize,
) -> Line<'static> {
    // The gutter, the glyph and its space, the space on the right.
    let mut room = width.saturating_sub(4);
    let time = if room >= 3 * TIME {
        room -= TIME + 1;
        format!(" {time:>TIME$}")
    } else {
        String::new()
    };
    let wanted = Span::raw(name).width();
    let fits = room.saturating_sub(wanted + 2) >= NOTE_MIN;
    // The name's columns, when a note follows it.
    let split = match note {
        Note::Suite(_) => (room >= SUITES_FROM).then_some(room * 2 / 3),
        Note::Message(_) if fits => Some(wanted),
        // A long name leaves a third to the message.
        Note::Message(_) => (room >= SUITES_FROM).then_some(room * 2 / 3),
    };
    let mut spans = vec![Span::raw(" "), glyph, Span::raw(" ")];
    if let Some(split) = split {
        let (Note::Message(note) | Note::Suite(note)) = note;
        spans.push(Span::styled(cell(name, split), theme::text()));
        let note = cell(note, room - split - 2);
        spans.push(Span::styled(format!("  {note}"), theme::muted()));
    } else {
        spans.push(Span::styled(cell(name, room), theme::text()));
    }
    spans.push(Span::styled(time, theme::info()));
    spans.push(Span::raw(" "));
    Line::from(spans)
}

/// ` name  ━━━━━━──────  12/45  ✗ 3 `.
fn suite(data: &Data, group: &Group, width: usize) -> Line<'static> {
    let largest = |of: fn(&Group) -> usize| data.groups.iter().map(of).max().unwrap_or(0);
    let digits = largest(|group| group.tests.len()).to_string().len();
    let label = largest(|group| Span::raw(group.label.as_str()).width());
    let (pass, fail, skip) = data.tally(group);
    let (done, total) = (pass + fail + skip, group.tests.len());
    // ` 12/45 ✗ 3` and the space on each side of the row.
    let room = width.saturating_sub(3 * digits + 6 + 1);
    let label = label.min((room / 2).max(room.saturating_sub(26)));
    let gauge = room.saturating_sub(label + 1);
    let style: Style = if fail > 0 {
        theme::bold(theme::FAIL)
    } else {
        theme::text()
    };
    let mut spans = vec![Span::styled(
        format!(" {} ", cell(&group.label, label)),
        style,
    )];
    if done > 0 {
        spans.extend(chrome::gauge_spans(
            (pass, fail, skip),
            total,
            gauge,
            Duration::from_millis(400),
        ));
    } else {
        spans.push(Span::styled("─".repeat(gauge), theme::dim()));
    }
    spans.push(Span::styled(
        format!(" {done:>digits$}/{total:<digits$}"),
        theme::info(),
    ));
    spans.push(if fail > 0 {
        Span::styled(format!(" ✗ {fail:<digits$}"), theme::bold(theme::FAIL))
    } else {
        Span::raw(" ".repeat(digits + 3))
    });
    Line::from(spans)
}
