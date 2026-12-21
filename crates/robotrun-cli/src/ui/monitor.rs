//! Monitor mode (`M`): the viewed run as a full-screen dashboard, to keep an
//! eye on a long run from across the room, as the desktop app's monitor.
//!
//! Below the header: a summary band (a big percentage, the verdict, the
//! counts, elapsed time, the estimate and the pace), a gauge across the
//! screen, then cards: a heat map of every planned test, what is running
//! now, the failures as they land, the pace over time, a per-suite
//! breakdown, the slowest tests and the latest results. Wide terminals put
//! the cards in two columns; narrow ones stack them under the heat map and
//! keep the most important ones.
use super::{chrome, theme};
use crate::app::{App, plural};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};
use robotrun_core::{
    execution::{PlanKind, results::Status},
    session::{RunPhase, Verdict},
};
use std::{collections::HashMap, time::Duration};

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
    elapsed: Duration,
    active: bool,
    launching: bool,
    /// The active run merges a run and its automatic reruns (no tests run).
    merging: bool,
    verdict: Verdict,
    /// (project test, status, time since the run started), oldest first:
    /// the active or last run's finishes as the TUI saw them arrive.
    finishes: Vec<(usize, Status, Duration)>,
    /// The time the run's finishes span.
    span: Duration,
    /// Suites (by file) of `tests`: label and the positions in `tests`.
    groups: Vec<(String, Vec<usize>)>,
}
impl Data {
    fn done(&self) -> usize {
        self.pass + self.fail + self.skip
    }
    fn total(&self) -> usize {
        self.planned.max(self.done())
    }
    /// The estimate of the time left, from the pace so far.
    fn eta(&self) -> Option<Duration> {
        let (done, left) = (self.done(), self.total().saturating_sub(self.done()));
        (self.active && done > 0 && left > 0 && self.elapsed >= Duration::from_secs(1))
            .then(|| self.elapsed.mul_f64(left as f64 / done as f64))
    }
    /// Tests finished per minute.
    fn per_minute(&self) -> Option<f64> {
        (self.elapsed >= Duration::from_secs(1) && self.done() > 0)
            .then(|| self.done() as f64 * 60.0 / self.elapsed.as_secs_f64())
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
    let elapsed = session.elapsed(now);
    let index: HashMap<&str, usize> = (project.tests.iter().enumerate())
        .map(|(at, test)| (test.id.as_str(), at))
        .collect();
    let start = run
        .started
        .or_else(|| app.monitor.finishes.first().map(|finish| finish.at));
    let finishes: Vec<(usize, Status, Duration)> = match start {
        Some(start) if own => (app.monitor.finishes.iter())
            .filter_map(|finish| {
                let test = *index.get(finish.id.as_str())?;
                Some((
                    test,
                    finish.status,
                    finish.at.saturating_duration_since(start),
                ))
            })
            .collect(),
        _ => vec![],
    };
    let last = finishes.last().map_or(Duration::ZERO, |(_, _, at)| *at);
    let span = if run.active() {
        elapsed
    } else {
        elapsed.max(last)
    };
    let mut groups: Vec<(String, Vec<usize>)> = vec![];
    let mut by_path: HashMap<&std::path::Path, usize> = HashMap::new();
    for (at, &test) in tests.iter().enumerate() {
        let test = &project.tests[test];
        let group = *by_path.entry(test.path.as_path()).or_insert_with(|| {
            let label = (test.suite_name.rsplit('.').next())
                .unwrap_or(&test.suite_name)
                .to_owned();
            groups.push((label, vec![]));
            groups.len() - 1
        });
        groups[group].1.push(at);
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
        finishes,
        span,
        groups,
    }
}

pub fn render(frame: &mut Frame<'_>, app: &App, body: Rect) {
    if body.is_empty() {
        return;
    }
    let data = gather(app);
    let compact = body.height < 18 || body.width < 60;
    let band = if compact { 3 } else { 5 }.min(body.height);
    let summary_area = Rect {
        height: band,
        ..body
    };
    summary(frame, app, &data, summary_area, compact);
    // A blank row between the band and the cards when there is room.
    let gap = u16::from(!compact && body.height > band + 8);
    let rest = Rect {
        y: body.y + band + gap,
        height: body.height.saturating_sub(band + gap),
        ..body
    };
    if rest.height < 3 {
        return;
    }
    for (card, area) in arrange(app, &data, rest) {
        draw_card(frame, app, &data, card, area);
    }
}

// ---- summary ----

/// The verdict as a title, and its hue.
fn title(data: &Data) -> (String, Color) {
    if data.merging {
        return ("Merging reruns…".into(), theme::accent_color());
    }
    if data.launching && data.done() == 0 {
        return ("Starting…".into(), theme::accent_color());
    }
    if data.active {
        let text = if data.fail > 0 {
            format!("Running · {} failure{}", data.fail, plural(data.fail))
        } else {
            "Running".into()
        };
        return (text, theme::accent_color());
    }
    match data.verdict {
        Verdict::Passed => ("All tests passed".into(), theme::PASS),
        Verdict::Failed => (
            format!("{} test{} failed", data.fail, plural(data.fail)),
            theme::FAIL,
        ),
        Verdict::Cancelled => ("Run cancelled".into(), theme::SKIP),
        Verdict::ExecutionError => ("Execution error".into(), theme::FAIL),
        Verdict::Running | Verdict::Idle => ("Waiting for a run".into(), theme::MUTED),
    }
}

/// What the run is: its scope or rerun, and the reruns to come.
fn subtitle(app: &App, data: &Data) -> Vec<Span<'static>> {
    let session = &app.session;
    let total = data.total();
    if data.merging {
        return vec![Span::styled(
            session.run_label().to_owned(),
            theme::fg(theme::SPECIAL),
        )];
    }
    let mut spans = vec![if total > 0 && data.verdict != Verdict::Idle {
        Span::styled(
            format!("{} of {total} test{}", data.done(), plural(total)),
            theme::text(),
        )
    } else {
        let tests = data.tests.len();
        Span::styled(
            format!("{tests} test{} · no run yet", plural(tests)),
            theme::muted(),
        )
    }];
    let attempt = session.rerun_attempt();
    let label = session.run_label();
    let own = own_run(app);
    if attempt > 0 && own {
        spans.push(Span::styled(" · ", theme::dim()));
        spans.push(Span::styled(
            format!(
                "rerun {attempt} of {} of the failures",
                session.rerun_failed().max(attempt)
            ),
            theme::bold(theme::SKIP),
        ));
    } else if !label.is_empty() && own && data.verdict != Verdict::Idle {
        spans.push(Span::styled(" · ", theme::dim()));
        spans.push(Span::styled(label.to_owned(), theme::fg(theme::SPECIAL)));
    }
    spans
}

/// The reruns setting, or what to do next.
fn hint(app: &App, data: &Data) -> Line<'static> {
    let reruns = app.session.rerun_failed();
    let mut spans = vec![];
    if reruns > 0 {
        spans.push(Span::styled(
            format!("failures rerun automatically up to {reruns}×"),
            theme::muted(),
        ));
    } else {
        spans.push(Span::styled("failures are not rerun", theme::dim()));
    }
    spans.push(Span::styled(" · ", theme::dim()));
    spans.push(theme::keycap("A"));
    spans.push(Span::styled(" changes", theme::dim()));
    if !data.active && data.fail > 0 {
        spans.push(Span::styled(" · ", theme::dim()));
        spans.push(theme::keycap("F"));
        spans.push(Span::styled(" reruns failures", theme::dim()));
    }
    Line::from(spans)
}

fn summary(frame: &mut Frame<'_>, app: &App, data: &Data, area: Rect, compact: bool) {
    let total = data.total();
    let percent = (total > 0 && !data.merging).then(|| data.done() * 100 / total);
    let (title, hue) = title(data);
    let width = usize::from(area.width);
    let mut rows: Vec<Line<'static>> = vec![];
    if compact {
        let mut spans = vec![Span::styled(
            percent.map_or(" —  ".into(), |percent| format!(" {percent}% ")),
            theme::bold(hue),
        )];
        spans.push(Span::styled(format!(" {title}"), theme::bold(hue)));
        spans.push(Span::styled(" · ", theme::dim()));
        spans.extend(subtitle(app, data));
        rows.push(fit(Line::from(spans), width));
    } else {
        let digits = big(&percent.map_or("--".into(), |percent| format!("{percent}%")));
        let side = [
            Line::styled(title, theme::bold(hue)),
            Line::from(subtitle(app, data)),
            hint(app, data),
        ];
        for (digits, side) in digits.into_iter().zip(side) {
            let mut spans = vec![
                Span::raw(" "),
                Span::styled(digits, theme::bold(hue)),
                Span::raw("   "),
            ];
            spans.extend(side.spans);
            rows.push(fit(Line::from(spans), width));
        }
    }
    rows.push(kpis(data, width));
    let gauge = width.saturating_sub(2);
    if gauge > 0 {
        let mut spans = vec![Span::raw(" ")];
        // The leading edge pulses only while the run is alive.
        let pulse = if data.active {
            data.elapsed
        } else {
            Duration::from_millis(400)
        };
        spans.extend(chrome::gauge_spans(
            (data.pass, data.fail, data.skip),
            total,
            gauge,
            pulse,
        ));
        rows.push(Line::from(spans));
    }
    let rows: Vec<Line> = rows.into_iter().take(usize::from(area.height)).collect();
    frame.render_widget(Paragraph::new(rows), area);
}

/// `Passed 8   Failed 2   …`: the run's numbers, the least important left
/// out first when they do not fit.
fn kpis(data: &Data, width: usize) -> Line<'static> {
    let left = data.total().saturating_sub(data.done());
    let elapsed = chrome::duration(data.elapsed);
    let mut tiles: Vec<(&str, String, Style)> = vec![
        ("Passed", data.pass.to_string(), theme::bold(theme::PASS)),
        (
            "Failed",
            data.fail.to_string(),
            if data.fail > 0 {
                theme::bold(theme::FAIL)
            } else {
                theme::fg(theme::FAIL)
            },
        ),
        ("Skipped", data.skip.to_string(), theme::fg(theme::SKIP)),
        ("Remaining", left.to_string(), theme::bold(theme::FG)),
        (
            if data.active { "Elapsed" } else { "Duration" },
            elapsed,
            theme::info(),
        ),
    ];
    if data.active {
        let eta = data.eta().map_or("—".into(), chrome::duration);
        tiles.push(("ETA", eta, theme::info()));
    }
    if let Some(pace) = data.per_minute() {
        tiles.push(("Pace", format!("{pace:.1}/min"), theme::info()));
    }
    let line = |tiles: &[(&str, String, Style)]| {
        let mut spans = vec![Span::raw(" ")];
        for (at, (label, value, style)) in tiles.iter().enumerate() {
            if at > 0 {
                spans.push(Span::raw("   "));
            }
            spans.push(Span::styled(format!("{label} "), theme::muted()));
            spans.push(Span::styled(value.clone(), *style));
        }
        Line::from(spans)
    };
    while tiles.len() > 1 && line(&tiles).width() > width {
        tiles.pop();
    }
    fit(line(&tiles), width)
}

/// Digits three rows high, for the percentage.
fn big(text: &str) -> [String; 3] {
    let mut rows = [String::new(), String::new(), String::new()];
    for (at, c) in text.chars().enumerate() {
        let glyph: [&str; 3] = match c {
            '0' => ["█▀█", "█ █", "▀▀▀"],
            '1' => ["▀█ ", " █ ", "▀▀▀"],
            '2' => ["▀▀█", "█▀▀", "▀▀▀"],
            '3' => ["▀▀█", " ▀█", "▀▀▀"],
            '4' => ["█ █", "▀▀█", "  ▀"],
            '5' => ["█▀▀", "▀▀█", "▀▀▀"],
            '6' => ["█▀▀", "█▀█", "▀▀▀"],
            '7' => ["▀▀█", "  █", "  ▀"],
            '8' => ["█▀█", "█▀█", "▀▀▀"],
            '9' => ["█▀█", "▀▀█", "▀▀▀"],
            '%' => ["▀ ▄", "▄▀ ", "▀ ▄"],
            _ => ["   ", "▀▀▀", "   "],
        };
        for (row, part) in rows.iter_mut().zip(glyph) {
            if at > 0 {
                row.push(' ');
            }
            row.push_str(part);
        }
    }
    rows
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

// ---- cards ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Card {
    Map,
    Now,
    Failures,
    Pace,
    Suites,
    Slowest,
    Latest,
}

/// Where each card goes in `area`.
fn arrange(app: &App, data: &Data, area: Rect) -> Vec<(Card, Rect)> {
    let wide = area.width >= 100;
    if wide {
        let left_width = area.width * 3 / 5;
        let left = Rect {
            width: left_width,
            ..area
        };
        let right = Rect {
            x: area.x + left_width,
            width: area.width - left_width,
            ..area
        };
        let mut cards = stack(
            left,
            &[
                want(app, data, Card::Map, left.width),
                want(app, data, Card::Pace, left.width),
                want(app, data, Card::Suites, left.width),
            ],
            Card::Suites,
        );
        cards.extend(stack(
            right,
            &[
                want(app, data, Card::Now, right.width),
                want(app, data, Card::Failures, right.width),
                want(app, data, Card::Slowest, right.width),
                want(app, data, Card::Latest, right.width),
            ],
            Card::Latest,
        ));
        return cards;
    }
    // Narrow: the map on top, the cards below it.
    let (_, min, map) = want(app, data, Card::Map, area.width);
    let below = area.height.saturating_sub(min);
    if below < 4 {
        return vec![(Card::Map, area)];
    }
    let map = map.clamp(min, (area.height / 2).max(min));
    let mut cards = vec![(
        Card::Map,
        Rect {
            height: map,
            ..area
        },
    )];
    let rest = Rect {
        y: area.y + map,
        height: area.height - map,
        ..area
    };
    if rest.width >= 72 {
        let half = rest.width / 2;
        let left = Rect {
            width: half,
            ..rest
        };
        let right = Rect {
            x: rest.x + half,
            width: rest.width - half,
            ..rest
        };
        cards.extend(stack(
            left,
            &[
                want(app, data, Card::Now, left.width),
                want(app, data, Card::Failures, left.width),
                want(app, data, Card::Slowest, left.width),
            ],
            Card::Failures,
        ));
        cards.extend(stack(
            right,
            &[
                want(app, data, Card::Pace, right.width),
                want(app, data, Card::Latest, right.width),
                want(app, data, Card::Suites, right.width),
            ],
            Card::Latest,
        ));
    } else {
        cards.extend(stack(
            rest,
            &[
                want(app, data, Card::Now, rest.width),
                want(app, data, Card::Failures, rest.width),
                want(app, data, Card::Pace, rest.width),
                want(app, data, Card::Latest, rest.width),
            ],
            Card::Failures,
        ));
    }
    cards
}

/// Cards one above the other in `area`, in priority order: each that fits
/// gets its least height, then each in turn what it wants, and `grow` (else
/// the last) the rest.
fn stack(area: Rect, cards: &[(Card, u16, u16)], grow: Card) -> Vec<(Card, Rect)> {
    let mut chosen: Vec<(Card, u16, u16)> = vec![];
    let mut used = 0u16;
    for &(card, min, want) in cards {
        if used + min <= area.height {
            chosen.push((card, min, want.max(min)));
            used += min;
        }
    }
    let mut extra = area.height - used;
    let mut heights: Vec<u16> = chosen.iter().map(|(_, min, _)| *min).collect();
    for (height, (_, min, want)) in heights.iter_mut().zip(&chosen) {
        let more = (want - min).min(extra);
        *height += more;
        extra -= more;
    }
    let grown = (chosen.iter().position(|(card, _, _)| *card == grow))
        .or_else(|| chosen.len().checked_sub(1));
    if let Some(grown) = grown {
        heights[grown] += extra;
    }
    let mut y = area.y;
    (chosen.iter().zip(heights))
        .map(|((card, _, _), height)| {
            let rect = Rect { y, height, ..area };
            y += height;
            (*card, rect)
        })
        .collect()
}

/// A card's least and wanted heights (borders included) at `width`.
fn want(app: &App, data: &Data, card: Card, width: u16) -> (Card, u16, u16) {
    let inner = width.saturating_sub(4);
    let rows = |rows: usize| u16::try_from(rows).unwrap_or(u16::MAX).saturating_add(2);
    let (min, want) = match card {
        Card::Map => (3, rows(heat_rows(data, inner).unwrap_or(usize::MAX / 2))),
        Card::Now => (4, 4),
        Card::Failures => (3, rows(failures(app, data).len().clamp(1, 8))),
        Card::Pace => (5, 12),
        Card::Suites => (3, rows(data.groups.len().clamp(1, 10))),
        Card::Slowest => (3, rows(slowest(app, data).len().clamp(1, 5))),
        Card::Latest => (3, rows(latest(app, data).len().clamp(1, 12))),
    };
    (card, min, want.max(min))
}

fn draw_card(frame: &mut Frame<'_>, app: &App, data: &Data, card: Card, area: Rect) {
    let border = theme::muted();
    let (name, badge) = match card {
        Card::Map => ("Tests", Some(format!("{}", data.tests.len()))),
        Card::Now => ("Now running", None),
        Card::Failures => ("Failures", (data.fail > 0).then(|| data.fail.to_string())),
        Card::Pace => (
            "Pace",
            data.per_minute().map(|pace| format!("{pace:.1}/min")),
        ),
        Card::Suites => ("Suites", Some(data.groups.len().to_string())),
        Card::Slowest => ("Slowest", None),
        Card::Latest => ("Latest results", None),
    };
    let mut title = vec![Span::styled(format!(" {name} "), theme::bold(theme::FG))];
    if let Some(badge) = badge {
        title.push(Span::styled(format!("{badge} "), theme::info()));
    }
    let mut block: Block = chrome::pane(false).title(chrome::lead(Line::from(title), border));
    if card == Card::Map && area.width >= 50 {
        block = block.title_bottom(chrome::lead(legend(), border));
    }
    let inner = chrome::content(block.inner(area));
    frame.render_widget(block, area);
    if inner.is_empty() {
        return;
    }
    let width = usize::from(inner.width);
    let height = usize::from(inner.height);
    let lines = match card {
        Card::Map => heat_map(data, inner.width, height),
        Card::Now => now_running(app, data, width),
        Card::Failures => listed(failures(app, data), width, height, "No failures"),
        Card::Pace => pace(data, inner.width, height),
        Card::Suites => suites(app, data, width, height),
        Card::Slowest => listed(slowest(app, data), width, height, "No durations yet"),
        Card::Latest => listed(latest(app, data), width, height, "No results yet"),
    };
    frame.render_widget(Paragraph::new(lines), inner);
}

/// `■ pass ■ fail ■ skip □ queued ▣ running`
fn legend() -> Line<'static> {
    let mut spans = vec![Span::raw(" ")];
    for (glyph, label, style) in [
        (FILLED, "pass", theme::fg(theme::PASS)),
        (FILLED, "fail", theme::fg(theme::FAIL)),
        (FILLED, "skip", theme::fg(theme::SKIP)),
        (QUEUED, "queued", theme::dim()),
        (RUNNING, "running", theme::accent()),
    ] {
        spans.push(Span::styled(glyph, style));
        spans.push(Span::styled(format!(" {label}  "), theme::muted()));
    }
    Line::from(spans)
}

const FILLED: &str = "■";
const QUEUED: &str = "□";
const RUNNING: &str = "▣";

// ---- the heat map ----

/// How the map lays out its cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shape {
    /// One row per suite with its label (else one grid of every test).
    grouped: bool,
    /// Cells per test: 2 (`■ `) or 1 (`■`).
    cell: usize,
}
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

/// The width of the suite labels at `width`, or `None` when they do not fit.
fn label_width(data: &Data, width: usize) -> Option<usize> {
    let longest = (data.groups.iter())
        .map(|(label, _)| Span::raw(label.as_str()).width())
        .max()
        .unwrap_or(0);
    let label = longest.min(24).min(width / 3);
    (label >= 4 && width >= label + 1 + 4).then_some(label)
}
/// Rows a shape needs at `width`, if it can be drawn there at all.
fn shape_rows(data: &Data, shape: Shape, width: usize) -> Option<usize> {
    if shape.grouped {
        let label = label_width(data, width)?;
        let per_row = (width - label - 1) / shape.cell;
        (per_row > 0).then(|| {
            (data.groups.iter())
                .map(|(_, tests)| tests.len().div_ceil(per_row).max(1))
                .sum()
        })
    } else {
        let per_row = width / shape.cell;
        (per_row > 0).then(|| data.tests.len().div_ceil(per_row).max(1))
    }
}
/// The rows the preferred shape needs (the card's wanted height).
fn heat_rows(data: &Data, width: u16) -> Option<usize> {
    let width = usize::from(width);
    (SHAPES.iter()).find_map(|&shape| shape_rows(data, shape, width))
}

fn cell(data: &Data, at: usize, width: usize) -> Span<'static> {
    let test = data.tests[at];
    let pad = if width == 2 { " " } else { "" };
    if data.running == Some(test) {
        // Blinks with the spinner's clock, so the eye finds it.
        let on = (data.elapsed.as_millis() / 400).is_multiple_of(2);
        let style = if on {
            theme::accent()
        } else {
            theme::chip(theme::accent_color())
        };
        return Span::styled(format!("{RUNNING}{pad}"), style);
    }
    let (glyph, style) = match data.statuses[at] {
        Some(Status::Fail) => (FILLED, theme::bold(theme::FAIL)),
        Some(status) => (FILLED, theme::fg(theme::status_color(status))),
        None => (QUEUED, theme::dim()),
    };
    Span::styled(format!("{glyph}{pad}"), style)
}

fn heat_map(data: &Data, width: u16, height: usize) -> Vec<Line<'static>> {
    let width = usize::from(width);
    let shape = (SHAPES.iter().copied())
        .find(|&shape| shape_rows(data, shape, width).is_some_and(|rows| rows <= height))
        .unwrap_or(SHAPES[3]);
    let mut lines = vec![];
    if shape.grouped
        && let Some(label) = label_width(data, width)
    {
        let per_row = ((width - label - 1) / shape.cell).max(1);
        for (name, tests) in &data.groups {
            let failing = tests
                .iter()
                .any(|&at| data.statuses[at] == Some(Status::Fail));
            let style = if failing {
                theme::bold(theme::FAIL)
            } else {
                theme::muted()
            };
            for (row, chunk) in tests.chunks(per_row).enumerate() {
                let mut spans = vec![if row == 0 {
                    let name = chrome::truncate(name, label);
                    let pad = label.saturating_sub(Span::raw(name.as_str()).width());
                    Span::styled(format!("{name}{} ", " ".repeat(pad)), style)
                } else {
                    Span::raw(" ".repeat(label + 1))
                }];
                spans.extend(chunk.iter().map(|&at| cell(data, at, shape.cell)));
                lines.push(Line::from(spans));
            }
        }
    } else {
        let per_row = (width / shape.cell).max(1);
        let all: Vec<usize> = (0..data.tests.len()).collect();
        for chunk in all.chunks(per_row) {
            let spans: Vec<Span> = chunk.iter().map(|&at| cell(data, at, shape.cell)).collect();
            lines.push(Line::from(spans));
        }
    }
    if lines.len() > height && height > 0 {
        // What does not fit is counted on the last row, in place of the
        // cells it needs.
        lines.truncate(height);
        let cells = |line: &Line| line.spans.len().saturating_sub(usize::from(shape.grouped));
        let mut last = lines.pop().unwrap_or_default();
        let mut shown: usize = lines.iter().map(cells).sum::<usize>() + cells(&last);
        loop {
            let more = format!(" +{} more", data.tests.len() - shown);
            if last.width() + Span::raw(more.as_str()).width() <= width || cells(&last) == 0 {
                last.spans.push(Span::styled(more, theme::muted()));
                break;
            }
            last.spans.pop();
            shown -= 1;
        }
        lines.push(fit(last, width));
    }
    lines
}

// ---- now running ----

fn now_running(app: &App, data: &Data, width: usize) -> Vec<Line<'static>> {
    let project = app.session.project();
    if let Some(test) = data.running {
        let test = &project.tests[test];
        // Since the previous test finished, or the run started.
        let since = data
            .finishes
            .last()
            .map_or(Duration::ZERO, |(_, _, at)| *at);
        let running = data.elapsed.saturating_sub(since);
        let mut name = vec![
            Span::styled(theme::spinner(data.elapsed), theme::accent()),
            Span::raw(" "),
            Span::styled(test.name.clone(), theme::bold(theme::FG)),
        ];
        name.push(Span::styled(
            format!("  {}", chrome::duration(running)),
            theme::info(),
        ));
        return vec![
            fit(Line::from(name), width),
            fit(
                Line::styled(format!("  {}", test.suite_name), theme::muted()),
                width,
            ),
        ];
    }
    let text = if data.merging {
        "rebot is merging the run and its reruns…"
    } else if data.launching && data.done() == 0 {
        "Starting Robot Framework…"
    } else if data.active {
        "Between tests…"
    } else {
        "Nothing is running"
    };
    let mut lines = vec![Line::styled(text, theme::dim())];
    if !data.active {
        lines.push(fit(
            Line::from(vec![
                Span::styled("Esc", theme::key_style()),
                Span::styled(" back to the explorer to start a run", theme::dim()),
            ]),
            width,
        ));
    }
    lines
}

// ---- lists ----

/// One row of a list card: a glyph, a name, an aside.
struct Item {
    glyph: Span<'static>,
    name: String,
    aside: String,
    aside_style: Style,
}

fn listed(items: Vec<Item>, width: usize, height: usize, empty: &str) -> Vec<Line<'static>> {
    if items.is_empty() {
        return vec![Line::styled(empty.to_owned(), theme::dim())];
    }
    items
        .into_iter()
        .take(height)
        .map(|item| {
            let mut spans = vec![item.glyph, Span::raw(" ")];
            spans.push(Span::styled(item.name, theme::text()));
            if !item.aside.is_empty() {
                spans.push(Span::styled(format!("  {}", item.aside), item.aside_style));
            }
            fit(Line::from(spans), width)
        })
        .collect()
}

fn status_glyph(app: &App, status: Status) -> Span<'static> {
    let icons = theme::icons(app.tui.icons);
    let style = if status == Status::Fail {
        theme::bold(theme::FAIL)
    } else {
        theme::fg(theme::status_color(status))
    };
    Span::styled(icons.status(status), style)
}

/// The run's failures, newest first, with the first line of their message.
fn failures(app: &App, data: &Data) -> Vec<Item> {
    let session = &app.session;
    let project = session.project();
    let failed: Vec<usize> = if data.finishes.is_empty() {
        (data.tests.iter().zip(&data.statuses))
            .filter(|(_, status)| **status == Some(Status::Fail))
            .map(|(&test, _)| test)
            .collect()
    } else {
        (data.finishes.iter().rev())
            .filter(|(test, _, _)| session.status_of(*test) == Some(Status::Fail))
            .map(|(test, _, _)| *test)
            .collect()
    };
    failed
        .into_iter()
        .map(|test| {
            let message = session
                .test_result(test)
                .and_then(|result| {
                    let plain = robotrun_core::execution::results::plain_message(&result.message);
                    plain.lines().next().map(str::to_owned)
                })
                .filter(|message| !message.trim().is_empty());
            let tests = &project.tests[test];
            Item {
                glyph: status_glyph(app, Status::Fail),
                name: tests.name.clone(),
                aside: message.unwrap_or_else(|| tests.suite_name.clone()),
                aside_style: theme::muted(),
            }
        })
        .collect()
}

/// The newest results first.
fn latest(app: &App, data: &Data) -> Vec<Item> {
    let session = &app.session;
    let project = session.project();
    let finished: Vec<(usize, Status)> = if data.finishes.is_empty() {
        (data.tests.iter().zip(&data.statuses))
            .filter_map(|(&test, status)| Some((test, (*status)?)))
            .rev()
            .collect()
    } else {
        (data.finishes.iter().rev())
            .map(|(test, status, _)| (*test, session.status_of(*test).unwrap_or(*status)))
            .collect()
    };
    finished
        .into_iter()
        .map(|(test, status)| {
            let elapsed = session.test_result(test).and_then(|result| result.elapsed);
            Item {
                glyph: status_glyph(app, status),
                name: project.tests[test].name.clone(),
                aside: elapsed.map(chrome::duration).unwrap_or_default(),
                aside_style: theme::info(),
            }
        })
        .collect()
}

/// The five slowest tests: from output.xml, else from when each finished.
fn slowest(app: &App, data: &Data) -> Vec<Item> {
    let session = &app.session;
    let project = session.project();
    let mut timed: Vec<(usize, Duration, bool)> = (data.tests.iter())
        .filter_map(|&test| {
            let elapsed = session.test_result(test)?.elapsed?;
            Some((test, elapsed, true))
        })
        .collect();
    if timed.is_empty() {
        // The time between one test's end and the next: about how long it took.
        let mut previous = Duration::ZERO;
        for (test, _, at) in &data.finishes {
            timed.push((*test, at.saturating_sub(previous), false));
            previous = *at;
        }
    }
    timed.sort_by_key(|a| std::cmp::Reverse(a.1));
    timed
        .into_iter()
        .take(5)
        .map(|(test, elapsed, exact)| {
            let status = session.status_of(test);
            Item {
                glyph: status.map_or(Span::styled(QUEUED, theme::dim()), |status| {
                    status_glyph(app, status)
                }),
                name: project.tests[test].name.clone(),
                aside: format!(
                    "{}{}",
                    if exact { "" } else { "~" },
                    chrome::duration(elapsed)
                ),
                aside_style: theme::info(),
            }
        })
        .collect()
}

// ---- per suite ----

fn suites(app: &App, data: &Data, width: usize, height: usize) -> Vec<Line<'static>> {
    let icons = theme::icons(app.tui.icons);
    let label = (data.groups.iter())
        .map(|(label, _)| Span::raw(label.as_str()).width())
        .max()
        .unwrap_or(0)
        .min(width / 2)
        .max(1);
    let mut rows: Vec<(bool, Line<'static>)> = (data.groups.iter())
        .map(|(name, tests)| {
            let (mut pass, mut fail, mut skip) = (0, 0, 0);
            for &at in tests {
                match data.statuses[at] {
                    Some(Status::Pass) => pass += 1,
                    Some(Status::Fail) => fail += 1,
                    Some(Status::Skip) => skip += 1,
                    None => {}
                }
            }
            let done = pass + fail + skip;
            let name = chrome::truncate(name, label);
            let pad = label.saturating_sub(Span::raw(name.as_str()).width());
            let style = if fail > 0 {
                theme::bold(theme::FAIL)
            } else {
                theme::text()
            };
            let mut spans = vec![Span::styled(format!("{name}{} ", " ".repeat(pad)), style)];
            let numbers = format!("{done}/{}", tests.len());
            let gauge = width.saturating_sub(label + 1 + numbers.len() + 8).min(16);
            if gauge >= 4 {
                spans.extend(chrome::gauge_spans(
                    (pass, fail, skip),
                    tests.len(),
                    gauge,
                    Duration::ZERO,
                ));
                spans.push(Span::raw(" "));
            }
            spans.push(Span::styled(numbers, theme::info()));
            if fail > 0 {
                spans.push(Span::styled(
                    format!("  {} {fail}", icons.fail),
                    theme::bold(theme::FAIL),
                ));
            }
            (fail > 0, fit(Line::from(spans), width))
        })
        .collect();
    // Failing suites first when not all fit.
    if rows.len() > height {
        rows.sort_by_key(|(failing, _)| !failing);
    }
    rows.into_iter()
        .take(height)
        .map(|(_, line)| line)
        .collect()
}

// ---- pace ----

/// Eighths of a cell, bottom up.
const BARS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];

/// Tests finished per slice of the run, a column per slice, stacked by
/// status (failures at the bottom), with the time axis below.
fn pace(data: &Data, width: u16, height: usize) -> Vec<Line<'static>> {
    if data.finishes.is_empty() {
        return vec![Line::styled("No test has finished yet", theme::dim())];
    }
    let columns = usize::from(width).max(1);
    let chart = height.saturating_sub(1).max(1);
    let mut buckets = vec![[0usize; 3]; columns];
    let span = data.span.as_secs_f64();
    for (_, status, at) in &data.finishes {
        let column = if span <= 0.0 {
            columns - 1
        } else {
            ((at.as_secs_f64() / span) * columns as f64) as usize
        }
        .min(columns - 1);
        buckets[column][match status {
            Status::Fail => 0,
            Status::Skip => 1,
            Status::Pass => 2,
        }] += 1;
    }
    let most = (buckets.iter())
        .map(|bucket| bucket.iter().sum::<usize>())
        .max()
        .unwrap_or(1)
        .max(1);
    let eighths = chart * 8;
    // Per column: where each status's segment ends, in eighths from the bottom.
    let ends: Vec<[usize; 3]> = (buckets.iter())
        .map(|bucket| {
            let total: usize = bucket.iter().sum();
            let height = (total * eighths).div_ceil(most);
            let mut ends = [0; 3];
            let mut sum = 0;
            for (status, end) in ends.iter_mut().enumerate() {
                sum += bucket[status];
                *end = (sum * height).checked_div(total).unwrap_or(0);
            }
            ends[2] = height;
            ends
        })
        .collect();
    let colors = [theme::FAIL, theme::SKIP, theme::PASS];
    let mut lines = vec![];
    for row in (0..chart).rev() {
        let bottom = row * 8;
        let spans: Vec<Span> = (ends.iter())
            .map(|ends| {
                let filled = ends[2].saturating_sub(bottom).min(8);
                if filled == 0 {
                    return Span::raw(" ");
                }
                let segment = ends.iter().position(|end| bottom < *end).unwrap_or(2);
                Span::styled(BARS[filled], theme::fg(colors[segment]))
            })
            .collect();
        lines.push(Line::from(spans));
    }
    if height > 1 {
        let end = chrome::duration(data.span);
        let start = "0s";
        let pad = usize::from(width).saturating_sub(start.len() + end.len());
        lines.push(Line::styled(
            format!("{start}{}{end}", " ".repeat(pad)),
            theme::muted(),
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::View,
        testing::{
            SUITE_HEADER, app_for, console, draw, finish, press, result, results, root, rows,
            screen, start,
        },
        ui::render_tests::{SIZES, State, state},
    };
    use crossterm::event::KeyCode;
    use robotrun_core::{
        model::{Project, Suite, Test},
        protocol::Command,
    };

    /// `suites` suite files of `tests` tests each.
    fn many(suites: usize, tests: usize) -> (tempfile::TempDir, App) {
        let (directory, root) = root();
        let mut project = Project {
            root: root.clone(),
            ..Project::default()
        };
        for suite in 0..suites {
            let path = root.join(format!("suite_{suite}.robot"));
            let first = project.tests.len();
            for test in 0..tests {
                project.tests.push(Test {
                    id: format!("s{suite}t{test}"),
                    name: format!("Case {suite}.{test}"),
                    suite_name: format!("Project.Suite {suite}"),
                    path: path.clone(),
                    ..Test::default()
                });
            }
            project.suites.push(Suite {
                name: format!("Suite {suite}"),
                long_name: format!("Project.Suite {suite}"),
                path,
                tests: (first..project.tests.len()).collect(),
            });
        }
        (directory, app_for(project))
    }

    #[test]
    fn the_monitor_shows_the_run_at_a_glance_when_wide() {
        let (_directory, mut app) = state(State::MonitorRunning);
        let text = screen(&mut app, 120, 35);
        for expected in [
            "Running · 1 failure",
            "2 of 3 tests",
            "Passed 1",
            "Failed 1",
            "Remaining 1",
            "Now running",
            "Test 2",
            "Failures 1",
            "Pace",
            "Suites",
            "Slowest",
            "Latest results",
            "Suite ■ ■ ▣",
            "c cancel run",
        ] {
            assert!(text.contains(expected), "{expected:?}\n{text}");
        }
        // The big percentage: 2 of 3 is 66%.
        assert!(text.contains("█▀▀ █▀▀"), "{text}");
        let (_directory, mut app) = state(State::MonitorFinished);
        let text = screen(&mut app, 120, 35);
        for expected in [
            "1 test failed",
            "3 of 3 tests",
            "F rerun failed",
            "Duration",
        ] {
            assert!(text.contains(expected), "{expected:?}\n{text}");
        }
        assert!(!text.contains("ETA"), "no estimate once finished\n{text}");
    }

    #[test]
    fn the_running_cell_blinks_with_the_clock() {
        let (_directory, mut app) = state(State::MonitorRunning);
        let started = app.session.run().started.unwrap();
        let style_at = |app: &mut App| {
            let buffer = draw(app, 120, 35);
            let screen = rows(&buffer);
            let y = screen.iter().position(|row| row.contains('▣')).unwrap();
            let x = screen[y].chars().position(|c| c == '▣').unwrap();
            buffer[(x as u16, y as u16)].modifier
        };
        app.clock.instant = Some(started);
        let on = style_at(&mut app);
        app.clock.instant = Some(started + Duration::from_millis(400));
        let off = style_at(&mut app);
        assert_ne!(on, off);
    }

    #[test]
    fn a_large_suite_fits_the_map_at_every_size() {
        let (_directory, mut app) = many(24, 40);
        press(&mut app, KeyCode::Char('M'));
        start(&mut app, "Suite 3");
        let lines: Vec<String> = (0..20)
            .map(|test| format!("Case 3.{test}                 | PASS |"))
            .collect();
        console(
            &mut app,
            false,
            &["=====", "Project.Suite 3 :: docs", "====="],
        );
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        console(&mut app, false, &lines);
        for (width, height) in SIZES.into_iter().chain([(200, 60), (60, 40), (40, 14)]) {
            let text = screen(&mut app, width, height);
            if width >= 38 && height >= 12 {
                assert!(text.contains("MONITOR"), "{width}×{height}\n{text}");
                assert!(text.contains("Tests 40"), "{width}×{height}\n{text}");
            }
        }
        // Every planned test of the project, the whole project planned.
        command_all(&mut app);
        for (width, height) in [(120, 35), (80, 24), (38, 12)] {
            let text = screen(&mut app, width, height);
            assert!(text.contains("Tests 960"), "{width}×{height}\n{text}");
            // What does not fit is counted: the cells shown and the
            // count add up to every planned test.
            if height < 30 {
                let map: Vec<&str> = text
                    .lines()
                    .filter(|row| row.contains('□') && !row.contains("queued"))
                    .collect();
                let shown: usize = map.iter().map(|row| row.matches('□').count()).sum();
                let more = map.last().and_then(|row| {
                    let count = row.split(" +").nth(1)?.split(' ').next()?;
                    count.parse::<usize>().ok()
                });
                assert_eq!(shown + more.unwrap_or(0), 960, "{width}×{height}\n{text}");
                assert!(more.is_some(), "{width}×{height}\n{text}");
            }
        }
    }
    fn command_all(app: &mut App) {
        app.apply(vec![Command::ConfirmCancel], std::time::Instant::now());
        finish(app, results(vec![]));
        let commands = vec![Command::ReviewProject, Command::ConfirmRun];
        app.apply(commands, std::time::Instant::now());
        assert!(app.session.run().active());
        assert_eq!(app.session.run().planned.len(), 960);
    }

    #[test]
    fn an_automatic_rerun_says_which_one_it_is() {
        let (_directory, mut app) = crate::testing::small();
        app.apply(
            vec![Command::SetRerunFailed { attempts: 2 }],
            std::time::Instant::now(),
        );
        press(&mut app, KeyCode::Char('M'));
        start(&mut app, "sub/");
        console(&mut app, false, &SUITE_HEADER);
        finish(
            &mut app,
            results(vec![
                result("Project.Suite.Test 0", Status::Pass),
                result("Project.Suite.Test 1", Status::Fail),
                result("Project.Suite.Test 2", Status::Pass),
            ]),
        );
        assert_eq!(app.view, View::Monitor);
        assert_eq!(app.session.rerun_attempt(), 1);
        let text = screen(&mut app, 120, 35);
        assert!(text.contains("rerun 1 of 2 of the failures"), "{text}");
        assert!(text.contains("rerun 1/2"), "{text}");
        assert!(
            text.contains("failures rerun automatically up to 2×"),
            "{text}"
        );
        // The rerun plans the failure alone.
        assert!(text.contains("Tests 1"), "{text}");
    }

    #[test]
    fn big_digits_are_three_rows_of_equal_width() {
        for text in ["0%", "100%", "42%", "--"] {
            let rows = big(text);
            let width = Span::raw(rows[0].as_str()).width();
            assert!(
                rows.iter()
                    .all(|row| Span::raw(row.as_str()).width() == width)
            );
        }
    }
}
