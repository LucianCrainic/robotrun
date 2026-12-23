//! The band above the cards: the verdict, what the run is, the test running
//! now, the counts and a gauge across the screen. The big percentage sits on
//! the right, flush with the gauge's end, so its digits push nothing around.
use super::{Data, fit};
use crate::{
    app::{App, plural},
    ui::{chrome, theme},
};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use robotrun_core::session::Verdict;
use std::time::Duration;

/// `46s`, `1m 05s`: a time that changes with every frame, without tenths.
pub(super) fn whole(time: Duration) -> String {
    if time.as_secs() < 60 {
        format!("{}s", time.as_secs())
    } else {
        chrome::duration(time)
    }
}

/// The verdict, and its hue.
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

/// What the run is: how much of it, its scope or which rerun, and whether
/// failures will be rerun.
fn subtitle(app: &App, data: &Data) -> Vec<Span<'static>> {
    let session = &app.session;
    let label = session.run_label();
    if data.merging {
        return vec![Span::styled(label.to_owned(), theme::fg(theme::SPECIAL))];
    }
    let idle = data.verdict == Verdict::Idle && !data.active;
    let total = data.total();
    let mut spans = vec![if total > 0 && !idle {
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
    let mut push = |text: String, style: Style| {
        spans.push(Span::styled(" · ", theme::dim()));
        spans.push(Span::styled(text, style));
    };
    let attempt = session.rerun_attempt();
    let reruns = session.rerun_failed();
    if attempt > 0 && data.own {
        let of = reruns.max(attempt);
        push(
            format!("rerun {attempt} of {of} of the failures"),
            theme::bold(theme::SKIP),
        );
        return spans;
    }
    if !label.is_empty() && data.own && !idle {
        push(label.to_owned(), theme::fg(theme::SPECIAL));
    }
    if reruns > 0 {
        push(
            format!("failures rerun automatically up to {reruns}×"),
            theme::muted(),
        );
    }
    spans
}

/// The test running now, else what to do next.
fn now(app: &App, data: &Data) -> Line<'static> {
    if let Some(test) = data.running {
        let test = &app.session.project().tests[test];
        // Since the previous test finished, or the run started.
        let since = (data.finishes.last()).map_or(Duration::ZERO, |(_, _, at)| *at);
        let suite = super::lists::suite_label(&test.suite_name);
        return Line::from(vec![
            Span::styled(theme::spinner(data.elapsed()), theme::accent()),
            Span::raw(" "),
            Span::styled(test.name.clone(), theme::bold(theme::FG)),
            Span::styled(
                format!("  {}", whole(data.elapsed().saturating_sub(since))),
                theme::info(),
            ),
            Span::styled(format!("  {suite}"), theme::muted()),
        ]);
    }
    let dim = |text: &'static str| Span::styled(text, theme::dim());
    if data.active {
        return Line::from(dim(if data.merging {
            "rebot is merging the run and its reruns…"
        } else if data.launching && data.done() == 0 {
            "Robot Framework is loading the suites…"
        } else {
            "Between tests…"
        }));
    }
    let mut spans = vec![theme::keycap("r"), dim(" starts a run")];
    if data.fail > 0 {
        spans = vec![theme::keycap("F"), dim(" reruns the failures · ")];
        spans.extend([theme::keycap("j/k"), dim(" "), theme::keycap("Enter")]);
        spans.push(dim(" open a test"));
    }
    Line::from(spans)
}

pub(super) fn render(frame: &mut Frame<'_>, app: &App, data: &Data, area: Rect, compact: bool) {
    // A column free on each side: the edges the gauge and the digits share.
    let area = chrome::content(area);
    let width = usize::from(area.width);
    if width == 0 {
        return;
    }
    let total = data.total();
    let percent = (total > 0 && !data.merging && (data.active || data.verdict != Verdict::Idle))
        .then(|| data.done() * 100 / total);
    let (title, hue) = title(data);
    let title = Line::styled(title, theme::bold(hue));
    let (left, right): (Vec<Line>, Vec<String>) = if compact {
        let percent = percent.map(|percent| format!("{percent}%"));
        (vec![title, now(app, data)], percent.into_iter().collect())
    } else {
        (
            vec![title, Line::from(subtitle(app, data)), now(app, data)],
            percent.map(big).into_iter().flatten().collect(),
        )
    };
    let mut rows: Vec<Line> = (left.into_iter().enumerate())
        .map(|(at, line)| match right.get(at) {
            Some(number) => {
                let taken = Span::raw(number.as_str()).width();
                // The text ends clear of three digits, whatever they are now.
                let reserve = if compact { taken } else { big_width(3) };
                let mut line = fit(line, width.saturating_sub(reserve + 2));
                let pad = width.saturating_sub(line.width() + taken);
                line.spans.push(Span::raw(" ".repeat(pad)));
                line.spans
                    .push(Span::styled(number.clone(), theme::bold(hue)));
                line
            }
            None => fit(line, width),
        })
        .collect();
    rows.push(if data.verdict == Verdict::Idle && !data.active {
        Line::default()
    } else {
        counts(app, data, width)
    });
    rows.push(Line::from(if data.active || data.done() > 0 {
        chrome::gauge_spans(
            (data.pass, data.fail, data.skip),
            total,
            width,
            // The leading edge pulses only while the run is alive.
            if data.active {
                data.elapsed()
            } else {
                Duration::from_millis(400)
            },
        )
    } else {
        vec![Span::styled("─".repeat(width), theme::dim())]
    }));
    rows.truncate(usize::from(area.height));
    frame.render_widget(Paragraph::new(rows), area);
}

/// `Passed 8    Failed 2    …`: every number in a column wide enough for the
/// largest it can become. Where the names do not fit there are glyphs, then
/// the least important numbers go.
fn counts(app: &App, data: &Data, width: usize) -> Line<'static> {
    let digits = data.total().to_string().len();
    let icons = theme::icons(app.tui.icons);
    let left = data.total().saturating_sub(data.done());
    let fail = if data.fail > 0 {
        theme::bold(theme::FAIL)
    } else {
        theme::fg(theme::FAIL)
    };
    struct Tile {
        name: &'static str,
        short: &'static str,
        value: String,
        style: Style,
        width: usize,
        /// Higher goes first when there is no room.
        spare: u8,
    }
    let tile = |name, short, value: String, style, width, spare| Tile {
        name,
        short,
        value,
        style,
        width,
        spare,
    };
    let count = |name, short, value: usize, style, spare| {
        tile(name, short, value.to_string(), style, digits, spare)
    };
    let mut tiles = vec![
        count("Passed", icons.pass, data.pass, theme::bold(theme::PASS), 0),
        count("Failed", icons.fail, data.fail, fail, 0),
        count("Skipped", icons.skip, data.skip, theme::fg(theme::SKIP), 3),
        count("Remaining", "left", left, theme::bold(theme::FG), 4),
    ];
    // `59m 59s`: the widest a time gets.
    const TIME: usize = 7;
    const PACE: usize = "1200/min".len();
    if let Some(elapsed) = data.elapsed {
        tiles.push(if data.active {
            tile("Elapsed", "", whole(elapsed), theme::info(), TIME, 1)
        } else {
            let elapsed = chrome::duration(elapsed);
            tile("Duration", "", elapsed, theme::info(), TIME, 1)
        });
    }
    // Both stay for as long as the run does, known or not: a number that
    // comes or goes would change how the others fit.
    if data.active {
        let eta = data.eta().map_or("—".into(), whole);
        tiles.push(tile("ETA", "ETA", eta, theme::info(), TIME, 2));
    }
    let pace = data.pace();
    if data.active || pace.is_some() {
        let pace = pace.unwrap_or("—".into());
        tiles.push(tile("Pace", "", pace, theme::info(), PACE, 5));
    }
    let line = |tiles: &[Tile], short: bool| {
        let mut spans = vec![];
        for (at, tile) in tiles.iter().enumerate() {
            let name = if short { tile.short } else { tile.name };
            if at > 0 {
                spans.push(Span::raw(if short { "  " } else { "   " }));
            }
            if !name.is_empty() {
                let style = if short && at < 3 {
                    tile.style
                } else {
                    theme::muted()
                };
                spans.push(Span::styled(format!("{name} "), style));
            }
            let width = tile.width;
            spans.push(Span::styled(format!("{:<width$}", tile.value), tile.style));
        }
        Line::from(spans)
    };
    if line(&tiles, false).width() <= width {
        return line(&tiles, false);
    }
    while tiles.len() > 1 && line(&tiles, true).width() > width {
        let spare = tiles.iter().map(|tile| tile.spare).max().unwrap_or(0);
        if let Some(at) = tiles.iter().position(|tile| tile.spare == spare) {
            tiles.remove(at);
        }
    }
    fit(line(&tiles, true), width)
}

/// A percentage three rows high. Every digit fills the same 4 × 3 cells to
/// the edge, as a seven-segment display does.
pub(super) fn big(percent: usize) -> [String; 3] {
    let mut rows = [String::new(), String::new(), String::new()];
    for c in percent.to_string().chars() {
        let glyph = match c {
            '0' => ["█▀▀█", "█  █", "█▄▄█"],
            '1' => [" ▀█ ", "  █ ", " ▄█▄"],
            '2' => ["▀▀▀█", "█▀▀▀", "█▄▄▄"],
            '3' => ["▀▀▀█", " ▀▀█", "▄▄▄█"],
            '4' => ["█  █", "▀▀▀█", "   █"],
            '5' => ["█▀▀▀", "▀▀▀█", "▄▄▄█"],
            '6' => ["█▀▀▀", "█▀▀█", "█▄▄█"],
            '7' => ["▀▀▀█", "   █", "   █"],
            '8' => ["█▀▀█", "█▀▀█", "█▄▄█"],
            _ => ["█▀▀█", "▀▀▀█", "▄▄▄█"],
        };
        for (row, part) in rows.iter_mut().zip(glyph) {
            row.push_str(part);
            row.push(' ');
        }
    }
    for (row, sign) in rows.iter_mut().zip([" ", " ", "%"]) {
        row.push_str(sign);
    }
    rows
}
/// The columns `big` takes for a number of `digits` digits.
pub(super) fn big_width(digits: usize) -> usize {
    digits * 5 + 1
}
