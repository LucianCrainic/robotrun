//! Monitor mode (`M`): the viewed run as a full-screen dashboard, to keep an
//! eye on a long run from across the room, as the desktop app's monitor.
//!
//! Below the header: a summary band (`summary`: the verdict, what is running
//! now, the counts, a big percentage and a gauge across the screen), then
//! cards (`layout` says which and where): a map of every planned test
//! (`map`), the failures as they land, the latest results, the slowest tests
//! and the suites (`lists`), and the pace over time (`pace`).
//!
//! Where things go depends on the terminal and on the planned tests, never
//! on the results: nothing moves while a run goes on.
mod layout;
mod lists;
mod map;
mod pace;
mod summary;

use super::{
    chrome,
    mouse::{CardRegion, Grid},
    theme,
};
use crate::app::{App, Card};
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::Paragraph,
};
use robotrun_core::{
    execution::{PlanKind, results::Status},
    session::{RunPhase, Verdict},
};
use std::{collections::HashMap, time::Duration};

/// A suite file of the run.
struct Group {
    label: String,
    /// Positions in `Data::tests`, consecutive or not.
    tests: Vec<usize>,
}

/// What one frame of the monitor shows.
struct Data {
    /// Project tests the map shows, in project order.
    tests: Vec<usize>,
    /// The viewed run's status of each of `tests`.
    statuses: Vec<Option<Status>>,
    /// The project test running now.
    running: Option<usize>,
    pass: usize,
    fail: usize,
    skip: usize,
    planned: usize,
    /// The viewed run's; a run from History may not say.
    elapsed: Option<Duration>,
    active: bool,
    launching: bool,
    /// The active run merges a run and its automatic reruns (no tests run).
    merging: bool,
    verdict: Verdict,
    /// The viewed run is the session's own latest one.
    own: bool,
    /// (project test, status, time since the run started), oldest first:
    /// the active or last run's finishes as the TUI saw them arrive.
    finishes: Vec<(usize, Status, Duration)>,
    /// Between a test's finish and the one before: about how long it took.
    gaps: HashMap<usize, Duration>,
    /// The time the run's finishes span.
    span: Duration,
    /// Suites (by file) of `tests`.
    groups: Vec<Group>,
}
impl Data {
    fn done(&self) -> usize {
        self.pass + self.fail + self.skip
    }
    fn total(&self) -> usize {
        self.planned.max(self.done())
    }
    fn elapsed(&self) -> Duration {
        self.elapsed.unwrap_or_default()
    }
    /// The estimate of the time left, from the pace so far.
    fn eta(&self) -> Option<Duration> {
        let (done, left) = (self.done(), self.total().saturating_sub(self.done()));
        (self.active && done > 0 && left > 0 && self.elapsed() >= Duration::from_secs(1))
            .then(|| self.elapsed().mul_f64(left as f64 / done as f64))
    }
    /// Tests finished per minute, e.g. `4.5/min`, `276/min`.
    fn pace(&self) -> Option<String> {
        let elapsed = self.elapsed().as_secs_f64();
        (elapsed >= 1.0 && self.done() > 0).then(|| {
            let pace = self.done() as f64 * 60.0 / elapsed;
            // Tenths of a fast run change with every frame and say nothing.
            if pace < 10.0 {
                format!("{pace:.1}/min")
            } else {
                format!("{pace:.0}/min")
            }
        })
    }
    /// The status of a group's tests: (passed, failed, skipped).
    fn tally(&self, group: &Group) -> (usize, usize, usize) {
        let count = |status| {
            (group.tests.iter())
                .filter(|&&at| self.statuses[at] == Some(status))
                .count()
        };
        (
            count(Status::Pass),
            count(Status::Fail),
            count(Status::Skip),
        )
    }
}

/// Whether the viewed run is the session's own latest run (live, or its
/// History entry once it finished), whose finishes the monitor recorded.
fn own_run(app: &App) -> bool {
    let session = &app.session;
    let plan = session.run().last_plan.as_ref();
    session.viewed().is_none_or(|entry| {
        plan.is_some_and(|plan| {
            (plan.output_dir.file_name()).is_some_and(|name| name == entry.id.as_str())
        })
    })
}

fn gather(app: &App) -> Data {
    let session = &app.session;
    let project = session.project();
    let run = session.run();
    let now = app.clock.now();
    let count = project.tests.len();
    // The session's own run: its plan; a run from History: what it ran.
    let own = own_run(app);
    let mut tests: Vec<usize> = if own && !run.planned.is_empty() {
        (0..count)
            .filter(|&test| run.planned.contains(&project.tests[test].id))
            .collect()
    } else {
        vec![]
    };
    if tests.is_empty() {
        tests = (0..count)
            .filter(|&test| session.status_of(test).is_some())
            .collect();
    }
    if tests.is_empty() {
        tests = (0..count).collect();
    }
    let statuses = tests.iter().map(|&test| session.status_of(test)).collect();
    let (pass, fail, skip, planned) = session.progress();
    let elapsed = chrome::viewed_elapsed(app);
    let start = run
        .started
        .or_else(|| app.monitor.finishes.first().map(|finish| finish.at));
    let finishes: Vec<(usize, Status, Duration)> = match start {
        Some(start) if own && !app.monitor.finishes.is_empty() => {
            let index: HashMap<&str, usize> = (project.tests.iter().enumerate())
                .map(|(at, test)| (test.id.as_str(), at))
                .collect();
            (app.monitor.finishes.iter())
                .filter_map(|finish| {
                    let test = *index.get(finish.id.as_str())?;
                    let at = finish.at.saturating_duration_since(start);
                    Some((test, finish.status, at))
                })
                .collect()
        }
        _ => vec![],
    };
    // The first test's would count the time Robot took to start.
    let gaps = (finishes.windows(2))
        .map(|pair| (pair[1].0, pair[1].2.saturating_sub(pair[0].2)))
        .collect();
    let last = finishes.last().map_or(Duration::ZERO, |(_, _, at)| *at);
    let span = if run.active() {
        session.elapsed(now)
    } else {
        elapsed.unwrap_or_default().max(last)
    };
    let mut groups: Vec<Group> = vec![];
    let mut by_path: HashMap<&std::path::Path, usize> = HashMap::new();
    for (at, &test) in tests.iter().enumerate() {
        let test = &project.tests[test];
        let group = *by_path.entry(test.path.as_path()).or_insert_with(|| {
            groups.push(Group {
                label: lists::suite_label(&test.suite_name).to_owned(),
                tests: vec![],
            });
            groups.len() - 1
        });
        groups[group].tests.push(at);
    }
    Data {
        tests,
        statuses,
        running: session.running_test(),
        pass,
        fail,
        skip,
        planned,
        elapsed,
        active: run.active(),
        launching: run.phase == RunPhase::Launching,
        merging: run.active()
            && (run.last_plan.as_ref())
                .is_some_and(|plan| matches!(plan.kind, PlanKind::Merge { .. })),
        verdict: session.viewed_verdict(),
        own,
        finishes,
        gaps,
        span,
        groups,
    }
}

pub fn render(frame: &mut Frame<'_>, app: &mut App, body: Rect) {
    if body.is_empty() {
        return;
    }
    let data = gather(app);
    let (band, compact, rest) = layout::bands(body);
    summary::render(frame, app, &data, band, compact);
    if rest.height < 3 {
        return;
    }
    let cards = if app.monitor.zoomed {
        vec![(app.monitor.focus.unwrap_or(Card::Map), rest)]
    } else {
        layout::arrange(&data, rest)
    };
    for (card, area) in cards {
        let region = draw_card(frame, app, &data, card, area);
        if app.monitor.focus == Some(region.card) {
            app.monitor.offset = region.offset;
        }
        app.regions.monitor.push(region);
    }
}

/// `line` cut to `width` cells.
fn fit(line: Line<'static>, width: usize) -> Line<'static> {
    if line.width() <= width {
        return line;
    }
    let mut spans = vec![];
    let mut used = 0;
    for span in line.spans {
        let room = width - used;
        if room == 0 {
            break;
        }
        if span.width() <= room {
            used += span.width();
            spans.push(span);
        } else {
            let style = span.style;
            spans.push(Span::styled(chrome::truncate(&span.content, room), style));
            break;
        }
    }
    Line::from(spans)
}
/// `text` in exactly `width` cells: cut, or padded on the right.
fn cell(text: &str, width: usize) -> String {
    let text = chrome::truncate(text, width);
    let pad = width.saturating_sub(Span::raw(text.as_str()).width());
    format!("{text}{}", " ".repeat(pad))
}

// ---- cards ----

/// The first line to show of `total` in `height` rows, from `offset`, with
/// line `target` in view.
fn scrolled(offset: usize, target: Option<usize>, height: usize, total: usize) -> usize {
    let mut offset = offset;
    if let Some(line) = target {
        offset = offset.clamp((line + 1).saturating_sub(height), line);
    }
    offset.min(total.saturating_sub(height))
}

fn draw_card(frame: &mut Frame<'_>, app: &App, data: &Data, card: Card, area: Rect) -> CardRegion {
    let focused = app.monitor.focus == Some(card);
    let border = theme::border(focused);
    let zoomed = app.monitor.zoomed;
    let inner = chrome::pane(focused).inner(area);
    // The map and the chart keep a column free on both sides; a list's rows
    // carry their own, for the cursor.
    let content = match card {
        Card::Map | Card::Pace => chrome::content(inner),
        _ => inner,
    };
    let height = usize::from(content.height);
    let shape = map::choose(data, usize::from(content.width), height, zoomed);
    let grid = match card {
        Card::Map => map::grid(data, shape, usize::from(content.width)),
        Card::Pace => Grid::default(),
        _ => Grid::list(lists::tests(app, data, card), content.width),
    };
    let project = app.session.project();
    let selected = (app.monitor.selected.as_ref()).and_then(|id| {
        let path = (card == Card::Suites)
            .then(|| project.tests.iter().find(|test| test.id == *id))
            .flatten()
            .map(|test| &test.path);
        (grid.tests.iter()).position(|&test| match path {
            // A suite's row stands for all of its tests.
            Some(path) => project.tests[test].path == *path,
            None => project.tests[test].id == *id,
        })
    });
    let total = grid.lines.len();
    let running = || lists::running_entry(app, data, card, &grid);
    let offset = match (focused, selected) {
        (true, Some(at)) => scrolled(app.monitor.offset, Some(grid.line_of(at)), height, total),
        // The map and the suites follow the run; the lists have the news on top.
        _ => running().map_or(0, |at| {
            let line = grid.line_of(at).saturating_sub(height / 2);
            scrolled(line, None, height, total)
        }),
    };

    let (name, badge) = match card {
        Card::Map => ("Tests", Some(data.tests.len().to_string())),
        Card::Failures => ("Failures", (total > 0).then(|| total.to_string())),
        Card::Pace => ("Pace", data.pace()),
        Card::Suites => ("Suites", Some(data.groups.len().to_string())),
        Card::Slowest => ("Slowest", None),
        Card::Latest => ("Latest results", None),
    };
    let mut title = vec![Span::styled(
        format!(" {name} "),
        if focused {
            theme::accent()
        } else {
            theme::bold(theme::FG)
        },
    )];
    if let Some(badge) = badge {
        title.push(Span::styled(format!("{badge} "), theme::info()));
    }
    let mut block = chrome::pane(focused).title(chrome::lead(Line::from(title), border));
    let room = usize::from(area.width).saturating_sub(4);
    let bottom = match card {
        Card::Map => selected
            .filter(|_| focused)
            .map(|at| map::caption(app, data, grid.tests[at], room))
            .or_else(|| map::legend(room)),
        Card::Pace => pace::caption(data, usize::from(content.width), room),
        _ => None,
    };
    if let Some(bottom) = bottom {
        block = block.title_bottom(chrome::lead(bottom, border));
    }
    frame.render_widget(block, area);

    if !content.is_empty() {
        let width = usize::from(content.width);
        let shown = offset..total.min(offset + height);
        let lines: Vec<Line> = match card {
            Card::Map => map::lines(data, shape, width, &grid, shown, selected),
            Card::Pace => pace::lines(data, width, height),
            _ => shown
                .map(|at| {
                    let line = lists::line(app, data, card, at, grid.tests[at], width);
                    let cursor = (selected == Some(at)).then_some(focused);
                    theme::row(line, width, cursor, None)
                })
                .collect(),
        };
        if lines.is_empty() {
            chrome::empty(frame, content, lists::empty(data, card), None);
        } else {
            frame.render_widget(Paragraph::new(lines), content);
        }
        chrome::scrollbar(frame, inner, offset, height, total, focused);
    }
    CardRegion {
        card,
        area,
        content,
        offset,
        grid,
        current: selected,
    }
}

#[cfg(test)]
mod tests;
