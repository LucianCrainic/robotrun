//! Output and Results panes. Both render inside the tabbed detail card.
use super::theme;
use crate::app::{App, plural};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
};
use robotrun_core::execution::results::{Status, TestResult};
use std::time::{Duration, Instant};

/// Time spent by the active run, else the last run's duration.
fn elapsed(app: &App) -> Duration {
    app.session.elapsed(Instant::now())
}

pub fn render(frame: &mut Frame<'_>, app: &App, area: Rect) {
    if area.is_empty() {
        return;
    }
    let rows = Layout::vertical([
        Constraint::Length(summary_height(app, area)),
        Constraint::Min(1),
    ])
    .split(area);
    summary(frame, app, rows[0]);
    let inner = rows[1];
    if inner.is_empty() {
        return;
    }
    let run = app.session.run();
    if run.logs.is_empty() {
        let lines = if let Some(error) = &run.result_error {
            error
                .lines()
                .map(|line| Line::styled(line, theme::fg(theme::RED)))
                .collect()
        } else if run.active() {
            vec![
                Line::raw(""),
                Line::styled(
                    format!(
                        "{} Waiting for Robot Framework output…",
                        theme::spinner(elapsed(app))
                    ),
                    theme::subtle(),
                ),
            ]
        } else {
            vec![
                Line::raw(""),
                Line::styled("Ready when you are.", theme::subtle()),
                Line::raw(""),
                Line::from(vec![
                    theme::keycap("r"),
                    Span::styled(" run the selection   ", theme::muted()),
                    theme::keycap("t"),
                    Span::styled(" run the test under the cursor", theme::muted()),
                ]),
            ]
        };
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
        return;
    }

    // Only prepare enough source lines to fill the viewport. Wrapping makes
    // Robot's right-aligned status markers visible in a narrow side pane.
    let end = run
        .logs
        .len()
        .saturating_sub(if app.follow_output { 0 } else { app.log_scroll });
    // Walking upward, a statistics line opens a suite's footer and its verdict
    // closes it. Seed the state from lines below the viewport, so a suite
    // verdict on the last visible row is still recognized.
    let mut in_footer = run
        .logs
        .iter()
        .skip(end)
        .map(|(_, line)| line.trim_end())
        .find(|line| is_suite_statistics(line) || is_rule(line) || has_status_marker(line))
        .is_some_and(is_suite_statistics);
    let mut lines = Vec::new();
    for (stderr, source) in run.logs.iter().take(end).rev() {
        let trimmed = source.trim_end();
        let mut quiet = false;
        if is_suite_statistics(trimmed) {
            quiet = !stderr;
            in_footer = true;
        } else if has_status_marker(trimmed) {
            quiet = !stderr && in_footer;
            in_footer = false;
        } else if is_rule(trimmed) {
            in_footer = false;
        }
        let mut wrapped = wrapped_console_lines(*stderr, source, inner.width);
        // Suite verdicts and statistics repeat what the header and the test
        // lines already say; only each test's own marker keeps its color.
        if quiet {
            for span in wrapped.iter_mut().flat_map(|line| line.spans.iter_mut()) {
                span.style = theme::muted();
            }
        }
        let remaining = usize::from(inner.height).saturating_sub(lines.len());
        lines.extend(wrapped.into_iter().rev().take(remaining));
        if lines.len() >= usize::from(inner.height) {
            break;
        }
    }
    lines.reverse();
    frame.render_widget(Paragraph::new(lines), inner);
}

/// These colors annotate console text only. Progress and counters always come
/// from the reconciled XML results, never from matching these words.
fn console_line(stderr: bool, source: &str) -> Line<'_> {
    // Robot's `====` and `----` frames are structure, not content: recede them.
    if !stderr && is_rule(source.trim_end()) {
        return Line::styled(source, theme::dim());
    }
    let base = if stderr {
        Style::default().fg(theme::RED)
    } else {
        theme::text()
    };
    let mut spans = Vec::new();
    let mut plain_start = 0;
    let mut word_start = None;
    for (index, c) in source
        .char_indices()
        .chain(std::iter::once((source.len(), ' ')))
    {
        if c.is_ascii_alphabetic() {
            word_start.get_or_insert(index);
            continue;
        }
        if let Some(start) = word_start.take() {
            let word = &source[start..index];
            let token = source[..start].trim_end().ends_with('|')
                && source[index..].trim_start().starts_with('|');
            let color = match word {
                "PASS" if token => Some(theme::GREEN),
                "FAIL" if token => Some(theme::RED),
                "SKIP" if token => Some(theme::YELLOW),
                _ if word.eq_ignore_ascii_case("passed") => Some(theme::GREEN),
                _ if word.eq_ignore_ascii_case("failed") => Some(theme::RED),
                _ if word.eq_ignore_ascii_case("skipped") => Some(theme::YELLOW),
                _ => None,
            };
            if let Some(color) = color {
                if plain_start < start {
                    spans.push(Span::styled(&source[plain_start..start], base));
                }
                spans.push(Span::styled(
                    word,
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ));
                plain_start = index;
            }
        }
    }
    if plain_start < source.len() || spans.is_empty() {
        spans.push(Span::styled(&source[plain_start..], base));
    }
    Line::from(spans)
}

/// Robot pads test lines to its console width. In a narrower pane, shrink
/// that padding so `| PASS |` stays on the test's own row, and clip the
/// decorative `====` rules instead of wrapping them. The text is unchanged.
fn fit_console_line(stderr: bool, source: &str, width: usize) -> Line<'_> {
    let length = Span::raw(source).width();
    if length <= width || stderr {
        return console_line(stderr, source);
    }
    let trimmed = source.trim_end();
    if is_rule(trimmed) {
        let end = trimmed.len().min(width);
        return Line::styled(&source[..end], theme::dim());
    }
    let marker = ["| PASS |", "| FAIL |", "| SKIP |"]
        .into_iter()
        .find(|marker| trimmed.ends_with(marker));
    if let Some(marker) = marker {
        let at = trimmed.len() - marker.len();
        let name_end = trimmed[..at].trim_end().len();
        let padding = at - name_end;
        let keep = padding.saturating_sub(length - width).max(1);
        if keep < padding {
            let mut line = console_line(false, &source[..name_end + keep]);
            line.spans.extend(console_line(false, &source[at..]).spans);
            return line;
        }
    }
    console_line(stderr, source)
}

/// Robot's per-suite totals: `4 tests, 2 passed, 1 failed, 1 skipped`.
fn is_suite_statistics(line: &str) -> bool {
    let Some((count, rest)) = line.split_once(' ') else {
        return false;
    };
    !count.is_empty()
        && count.bytes().all(|b| b.is_ascii_digit())
        && (rest.starts_with("tests, ") || rest.starts_with("test, "))
        && rest.contains(" passed, ")
        && rest.contains(" failed")
}

fn has_status_marker(line: &str) -> bool {
    ["| PASS |", "| FAIL |", "| SKIP |"]
        .iter()
        .any(|marker| line.ends_with(marker))
}

fn is_rule(line: &str) -> bool {
    line.len() >= 10 && (line.chars().all(|c| c == '=') || line.chars().all(|c| c == '-'))
}

// Character wrapping keeps Robot's alignment spaces and every visible symbol.
// Ratatui provides grapheme boundaries and widths without another dependency.
fn wrapped_console_lines(stderr: bool, source: &str, width: u16) -> Vec<Line<'_>> {
    let line = fit_console_line(stderr, source, usize::from(width.max(1)));
    let mut lines = Vec::new();
    let mut row = Vec::new();
    let mut used = 0;
    for span in &line.spans {
        // console_line always borrows its text directly from source.
        let std::borrow::Cow::Borrowed(content) = &span.content else {
            unreachable!("console spans borrow source");
        };
        let content = *content;
        let mut segment_start = 0;
        let mut consumed = 0;
        for grapheme in span.styled_graphemes(Style::default()) {
            // Ratatui excludes control characters from the iterator. Locate the
            // next symbol so retained tabs remain in the original text slices.
            let start = consumed
                + content[consumed..]
                    .find(grapheme.symbol)
                    .expect("grapheme belongs to span");
            let symbol_width = Span::raw(grapheme.symbol).width();
            if used > 0 && used + symbol_width > usize::from(width.max(1)) {
                if segment_start < start {
                    row.push(Span::styled(&content[segment_start..start], span.style));
                }
                lines.push(Line::from(std::mem::take(&mut row)));
                used = 0;
                segment_start = start;
            }
            used += symbol_width;
            consumed = start + grapheme.symbol.len();
        }
        if segment_start < content.len() {
            row.push(Span::styled(&content[segment_start..], span.style));
        }
    }
    lines.push(Line::from(row));
    lines
}

/// Whether this session has a run to describe, finished or not.
pub fn has_run(app: &App) -> bool {
    let run = app.session.run();
    run.active() || run.last_plan.is_some() || !run.results.is_empty() || run.result_error.is_some()
}

/// The finished run's exit code, shown beside the console it came from.
pub fn exit_label(app: &App) -> Option<String> {
    let run = app.session.run();
    (!run.active() && run.last_plan.is_some()).then(|| {
        let code = run
            .exit_code
            .map(|code| code.to_string())
            .unwrap_or_else(|| "—".into());
        format!("exit {code}")
    })
}

/// What sits above Output and Results: live progress while running, or why
/// results are missing. A finished run says nothing here; the header has its
/// counts, the Output title its exit code.
fn summary_lines(app: &App, width: u16) -> Vec<Line<'static>> {
    let run = app.session.run();
    if run.active() {
        let (pass, fail, skip, planned) = app.session.progress();
        let done = pass + fail + skip;
        let facts = format!(" {done}/{}", planned.max(done));
        let width = width as usize;
        let facts_width = facts.chars().count();
        let bar = if width >= facts_width + 12 {
            let mut bar = progress_bar(app, width - facts_width);
            bar.spans.push(Span::styled(facts, theme::muted()));
            bar
        } else {
            progress_bar(app, width)
        };
        vec![
            bar,
            Line::styled("Final counts pending output.xml", theme::muted()),
        ]
    } else if run.result_error.is_some() {
        vec![Line::styled(
            "Results unavailable · see Results for details",
            theme::fg(theme::RED),
        )]
    } else {
        vec![]
    }
}

/// The summary's lines, then a rule; one line when space is short.
fn summary_height(app: &App, area: Rect) -> u16 {
    let lines = summary_lines(app, area.width).len() as u16;
    if lines == 0 {
        0
    } else if area.height >= 10 {
        lines + 1
    } else if area.height >= 4 {
        1
    } else {
        0
    }
}

/// The run's headline state: label, glyph and color.
pub fn execution_status(app: &App) -> (&'static str, &'static str, Color) {
    let icons = theme::icons(app.session.config().icons);
    let run = app.session.run();
    if run.active() {
        (
            "RUNNING",
            theme::spinner(elapsed(app)),
            theme::accent_color(),
        )
    } else if run.cancelled {
        ("CANCELLED", icons.skip, theme::YELLOW)
    } else if run.result_error.is_some() {
        ("EXECUTION ERROR", "!", theme::RED)
    } else if run.last_plan.is_none() && run.results.is_empty() {
        ("IDLE", icons.idle, theme::MUTED)
    } else if run.last_plan.is_some() && run.exit_code.is_none_or(|code| code > 250) {
        ("EXECUTION ERROR", "!", theme::RED)
    } else if run.results.iter().any(|r| r.status == Status::Fail) {
        ("FAILED", icons.fail, theme::RED)
    } else {
        ("PASSED", icons.pass, theme::GREEN)
    }
}

/// A stacked bar: green, red and yellow segments for done tests, dim for the rest.
fn progress_bar(app: &App, width: usize) -> Line<'static> {
    let (pass, fail, skip, total) = app.session.progress();
    if width == 0 {
        return Line::default();
    }
    let total = total.max(pass + fail + skip).max(1);
    let cells = |count: usize| (count * width).div_ceil(total).min(width);
    let mut used = 0;
    let mut spans = vec![];
    for (count, color) in [
        (pass, theme::GREEN),
        (fail, theme::RED),
        (skip, theme::YELLOW),
    ] {
        let n = cells(count).min(width - used);
        if n > 0 {
            spans.push(Span::styled("━".repeat(n), theme::fg(color)));
            used += n;
        }
    }
    if used < width {
        let rest = width - used;
        // While running, the leading edge pulses toward the next test.
        if app.session.run().active() {
            let pulse = (elapsed(app).as_millis() / 120) as usize % rest.max(1);
            spans.push(Span::styled("─".repeat(pulse), theme::dim()));
            spans.push(Span::styled("─", theme::fg(theme::accent_color())));
            spans.push(Span::styled("─".repeat(rest - pulse - 1), theme::dim()));
        } else {
            spans.push(Span::styled("─".repeat(rest), theme::dim()));
        }
    }
    Line::from(spans)
}

fn summary(frame: &mut Frame<'_>, app: &App, area: Rect) {
    if area.is_empty() {
        return;
    }
    let mut lines = summary_lines(app, area.width);
    let ruled = area.height as usize > lines.len();
    lines.truncate(area.height.into());
    let block = if ruled {
        Block::default()
            .borders(Borders::BOTTOM)
            .border_style(theme::dim())
    } else {
        Block::default()
    };
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

/// Each count in its own status color; zeros recede, so "9 passed" never
/// reads as a failure just because another test failed.
pub fn counts(app: &App, width: u16, compact: bool) -> Vec<Span<'static>> {
    let icons = theme::icons(app.session.config().icons);
    let (pass, fail, skip, _) = app.session.progress();
    let long = !compact && width >= 48;
    [
        (pass, icons.pass, "passed", theme::GREEN),
        (fail, icons.fail, "failed", theme::RED),
        (skip, icons.skip, "skipped", theme::YELLOW),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (count, glyph, word, color))| {
        let gap = match (index, long) {
            (0, _) => "",
            (_, true) => "   ",
            (_, false) => "  ",
        };
        let text = if long {
            format!("{gap}{glyph} {count} {word}")
        } else {
            format!("{gap}{glyph} {count}")
        };
        let style = match (count, color) {
            (0, _) => theme::dim(),
            (_, theme::RED) => theme::bold(color),
            _ => theme::fg(color),
        };
        Span::styled(text, style)
    })
    .collect()
}

pub fn results(frame: &mut Frame<'_>, app: &App, area: Rect) {
    if area.is_empty() {
        return;
    }
    let artifact_height = if area.height >= 18 { 2 } else { 0 };
    let rows = Layout::vertical([
        Constraint::Length(summary_height(app, area)),
        Constraint::Min(1),
        Constraint::Length(artifact_height),
    ])
    .split(area);
    summary(frame, app, rows[0]);
    let run = app.session.run();
    if run.results.is_empty() {
        let lines: Vec<Line> = if let Some(error) = &run.result_error {
            error
                .lines()
                .map(|line| Line::styled(line, theme::fg(theme::RED)))
                .collect()
        } else if run.active() {
            vec![
                Line::raw(""),
                Line::styled("Execution in progress.", theme::subtle()),
                Line::styled(
                    "Final results appear after output.xml is read.",
                    theme::muted(),
                ),
            ]
        } else {
            vec![
                Line::raw(""),
                Line::styled("No final results yet.", theme::subtle()),
                Line::styled("Run a selection from the explorer.", theme::muted()),
            ]
        };
        frame.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .scroll((app.result_scroll.min(u16::MAX as usize) as u16, 0)),
            rows[1],
        );
    } else {
        let cursor = app.result_cursor.min(run.results.len() - 1);
        if rows[1].width >= 90 {
            let columns = Layout::horizontal([
                Constraint::Percentage(45),
                Constraint::Length(3),
                Constraint::Min(1),
            ])
            .split(rows[1]);
            result_list(frame, app, cursor, columns[0]);
            let divider: Vec<_> = (0..columns[1].height)
                .map(|_| Line::styled(" │ ", theme::dim()))
                .collect();
            frame.render_widget(Paragraph::new(divider), columns[1]);
            result_details(frame, app, &run.results[cursor], columns[2]);
        } else if rows[1].height >= 8 {
            let list_height = (rows[1].height / 3).clamp(4, 9);
            let body = Layout::vertical([
                Constraint::Length(list_height),
                Constraint::Length(1),
                Constraint::Min(3),
            ])
            .split(rows[1]);
            result_list(frame, app, cursor, body[0]);
            frame.render_widget(
                Paragraph::new(Line::styled(
                    "─".repeat(body[1].width as usize),
                    theme::dim(),
                )),
                body[1],
            );
            result_details(frame, app, &run.results[cursor], body[2]);
        } else {
            result_list(frame, app, cursor, rows[1]);
        }
    }
    artifacts(frame, app, rows[2]);
}

fn result_list(frame: &mut Frame<'_>, app: &App, cursor: usize, area: Rect) {
    let session = &app.session;
    let icons = theme::icons(session.config().icons);
    let offset = cursor.saturating_sub(usize::from(area.height).saturating_sub(1));
    let width = area.width as usize;
    let lines: Vec<_> = session
        .run()
        .results
        .iter()
        .enumerate()
        .skip(offset)
        .take(usize::from(area.height))
        .map(|(index, test)| {
            let color = theme::status_color(test.status);
            let selected = index == cursor;
            let line = Line::from(vec![
                Span::styled(
                    if selected && app.inspector_focus {
                        "▌"
                    } else {
                        " "
                    },
                    theme::fg(theme::accent_color()),
                ),
                Span::styled(
                    format!("{} ", icons.status(test.status)),
                    theme::bold(color),
                ),
                Span::styled(
                    format!("{} ", theme::status_label(test.status)),
                    theme::bold(color),
                ),
                Span::styled(test.name.as_str(), theme::fg(color)),
            ]);
            let flash = session.result_test_id(index).and_then(|id| app.flash(id));
            theme::row(line, width, selected, theme::flash_band(flash))
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}

fn result_details(frame: &mut Frame<'_>, app: &App, result: &TestResult, area: Rect) {
    let run = app.session.run();
    let icons = theme::icons(app.session.config().icons);
    let color = theme::status_color(result.status);
    let mut lines = vec![
        Line::from(vec![
            theme::pill(
                format!(
                    "{} {}",
                    icons.status(result.status),
                    theme::status_label(result.status)
                ),
                color,
            ),
            Span::raw(" "),
            Span::styled(result.name.as_str(), theme::bold(theme::FG)),
        ]),
        Line::raw(""),
    ];
    if result.message.is_empty() {
        lines.push(Line::styled(
            match result.status {
                Status::Pass => "Test passed.",
                Status::Fail => "No failure message recorded.",
                Status::Skip => "No skip reason recorded.",
            },
            theme::muted(),
        ));
    } else {
        lines.extend(
            result
                .message
                .lines()
                .map(|line| Line::styled(line, theme::fg(color))),
        );
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled(result.long_name.as_str(), theme::muted()));
    if let Some(source) = &result.source {
        let source = app.session.project().relative(source);
        let path = result
            .line
            .map(|line| format!("{}:{line}", source.display()))
            .unwrap_or_else(|| source.display().to_string());
        lines.push(Line::styled(
            format!("{} {path}", icons.file),
            theme::muted(),
        ));
    }
    if !run.active() {
        lines.push(Line::raw(""));
        let mut hints = vec![
            theme::keycap("t"),
            Span::styled(" rerun this test", theme::muted()),
        ];
        let failed = run
            .results
            .iter()
            .filter(|r| r.status == Status::Fail)
            .count();
        if failed > 0 {
            hints.push(Span::raw("   "));
            hints.push(theme::keycap("F"));
            hints.push(Span::styled(
                format!(" rerun {failed} failure{}", plural(failed)),
                theme::muted(),
            ));
        }
        lines.push(Line::from(hints));
    }
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((app.result_scroll.min(u16::MAX as usize) as u16, 0)),
        area,
    );
}

fn artifacts(frame: &mut Frame<'_>, app: &App, area: Rect) {
    if area.is_empty() {
        return;
    }
    let icons = theme::icons(app.session.config().icons);
    let last_plan = app.session.run().last_plan.as_ref();
    let path = last_plan
        .map(|plan| plan.output_dir.display().to_string())
        .unwrap_or_else(|| "No execution artifacts yet".into());
    let mut spans = vec![
        Span::styled(format!("{} Artifacts  ", icons.file), theme::muted()),
        Span::styled(path, theme::subtle()),
    ];
    if area.width >= 90 && last_plan.is_some() {
        spans.push(Span::styled(
            "  output.xml · log.html · report.html",
            theme::dim(),
        ));
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).block(
            Block::default()
                .borders(Borders::TOP)
                .border_style(theme::dim()),
        ),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{app_for, console, event, small, start};
    use ratatui::{Terminal, backend::TestBackend, buffer::Buffer};
    use robotrun_core::{execution::results::RunResults, model::Project, protocol::CoreEvent};
    use tempfile::TempDir;

    fn app() -> App {
        app_for(Project::default())
    }
    /// An active run of three planned tests.
    fn running() -> (TempDir, App) {
        let (directory, mut app) = small();
        start(&mut app, "sub/");
        (directory, app)
    }
    /// Final results (or a reconciliation error) installed without a run.
    fn install(app: &mut App, results: Result<Vec<TestResult>, String>) {
        let results = results.map(|tests| RunResults { tests });
        let elapsed = Duration::ZERO;
        let cancelled = false;
        let code = Some(0);
        event(
            app,
            CoreEvent::Finished {
                code,
                cancelled,
                elapsed,
                results,
            },
        );
    }
    fn buffer_text(buffer: &Buffer) -> String {
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn find(buffer: &Buffer, word: &str) -> Option<(u16, u16)> {
        if word.len() > usize::from(buffer.area.width) {
            return None;
        }
        for y in 0..buffer.area.height {
            for x in 0..buffer
                .area
                .width
                .saturating_sub(word.len() as u16)
                .saturating_add(1)
            {
                let text: String = (x..x + word.len() as u16)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect();
                if text == word {
                    return Some((x, y));
                }
            }
        }
        None
    }
    fn assert_color(buffer: &Buffer, word: &str, color: Color) -> (u16, u16) {
        let (x, y) = find(buffer, word)
            .unwrap_or_else(|| panic!("Missing {word:?} in:\n{}", buffer_text(buffer)));
        for dx in 0..word.len() as u16 {
            assert_eq!(
                buffer[(x + dx, y)].fg,
                color,
                "{word} foreground at offset {dx}"
            );
        }
        (x, y)
    }
    fn result(name: &str, status: Status, message: &str) -> TestResult {
        TestResult {
            name: name.into(),
            long_name: format!("Project.Suite.{name}"),
            source: Some("/project/tests/suite.robot".into()),
            line: Some(12),
            status,
            message: message.into(),
        }
    }

    #[test]
    fn console_highlights_status_words_without_modifying_original_text() {
        let lines = [
            "Alpha ... | PASS |",
            "Beta ... | FAIL |",
            "Gamma ... | SKIP |",
            "Retries: 1 passed, 1 failed, 1 skipped",
            "  Arguments = 'PASS' | PASS |  ",
            "------------------------------------------",
            "Suite verdict :: doc | FAIL |",
            "3 tests, 1 passed, 1 failed, 1 skipped",
            "==========================================",
        ];
        let (_directory, mut app) = running();
        for line in lines {
            assert_eq!(console_line(false, line).to_string(), line);
            assert_eq!(console_line(true, line).to_string(), line);
            console(&mut app, false, &[line]);
        }
        let mut terminal = Terminal::new(TestBackend::new(72, 20)).unwrap();
        terminal
            .draw(|frame| render(frame, &app, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        for (word, color) in [
            ("PASS", theme::GREEN),
            ("FAIL", theme::RED),
            ("SKIP", theme::YELLOW),
            ("passed", theme::GREEN),
            ("failed", theme::RED),
            ("skipped", theme::YELLOW),
        ] {
            assert_color(buffer, word, color);
        }
        // A suite's verdict and totals recede behind its tests' own markers.
        for quiet in ["Suite verdict :: doc | FAIL |", "3 tests, 1 passed"] {
            assert_color(buffer, quiet, theme::MUTED);
        }
        assert!(buffer_text(buffer).contains("Final counts pending output.xml"));
    }

    #[test]
    fn suite_footers_are_recognized_from_below_the_viewport() {
        let mut app = app();
        for line in [
            "Alpha ... | FAIL |",
            "----------------------------------",
            "Suite :: doc | FAIL |",
            "1 test, 0 passed, 1 failed",
        ] {
            console(&mut app, false, &[line]);
        }
        // Scrolled so the statistics line sits just below the viewport.
        app.follow_output = false;
        app.log_scroll = 1;
        let mut terminal = Terminal::new(TestBackend::new(60, 12)).unwrap();
        terminal
            .draw(|frame| render(frame, &app, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        assert_color(buffer, "FAIL", theme::RED);
        assert_color(buffer, "Suite :: doc | FAIL |", theme::MUTED);
    }

    #[test]
    fn wrapped_console_preserves_unicode_graphemes_tabs_and_original_spacing() {
        let source = "  Unicode 🦀 e\u{301} 👨‍👩‍👧‍👦 | PASS |  tail";
        for width in [2, 7, 17, 44] {
            let lines = wrapped_console_lines(false, source, width);
            let rebuilt = lines.iter().map(ToString::to_string).collect::<String>();
            assert_eq!(rebuilt, source);
            assert!(
                lines.iter().all(|line| line.width() <= usize::from(width)),
                "width {width}: {:?}",
                lines
                    .iter()
                    .map(|line| (line.to_string(), line.width()))
                    .collect::<Vec<_>>()
            );
        }
        let with_tabs = "  α\t\t | PASS | tail ";
        let rebuilt = wrapped_console_lines(false, with_tabs, 7)
            .iter()
            .map(ToString::to_string)
            .collect::<String>();
        assert_eq!(rebuilt, with_tabs);
        let plain = console_line(false, "A test named PASS without a status marker");
        assert!(
            plain
                .spans
                .iter()
                .all(|span| span.style.fg == Some(theme::FG))
        );
    }

    #[test]
    fn narrow_console_shrinks_padding_and_clips_rules_to_keep_markers_inline() {
        let source = format!("Valid Login :: docs{}| PASS |", " ".repeat(40));
        let line = fit_console_line(false, &source, 40);
        assert_eq!(
            line.to_string(),
            format!("Valid Login :: docs{}| PASS |", " ".repeat(13))
        );
        assert_eq!(line.width(), 40);
        let rule = "=".repeat(78);
        assert_eq!(fit_console_line(false, &rule, 30).width(), 30);
        // Lines that already fit, and stderr, pass through untouched.
        assert_eq!(
            fit_console_line(false, "short | PASS |", 40).to_string(),
            "short | PASS |"
        );
        assert_eq!(fit_console_line(true, &source, 40).to_string(), source);
    }

    #[test]
    fn narrow_console_wraps_right_aligned_markers_and_keeps_counts_pending() {
        // The core clears earlier results when a run starts (ADR 0001 §3).
        let (_directory, mut app) = small();
        install(
            &mut app,
            Ok(vec![result("Previous result", Status::Pass, "")]),
        );
        start(&mut app, "sub/");
        console(
            &mut app,
            false,
            &["A test name wider than the pane .................................. | PASS |"],
        );
        let mut terminal = Terminal::new(TestBackend::new(44, 18)).unwrap();
        terminal
            .draw(|frame| render(frame, &app, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        assert_color(buffer, "PASS", theme::GREEN);
        let text = buffer_text(buffer);
        assert!(text.contains("Final counts pending output.xml"));
        assert!(!text.contains("PASS 1"));
        assert!(text.contains("A test name wider than the pane"));
    }

    #[test]
    fn narrow_results_stack_complete_status_labels_above_failure_details() {
        let mut app = app();
        app.inspector_focus = true;
        install(
            &mut app,
            Ok(vec![
                result("Alpha", Status::Pass, ""),
                result("Beta", Status::Fail, "Cannot connect to service."),
                result("Gamma", Status::Skip, "Maintenance"),
            ]),
        );
        app.result_cursor = 1;
        let mut terminal = Terminal::new(TestBackend::new(68, 25)).unwrap();
        terminal
            .draw(|frame| results(frame, &app, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        // List rows carry complete, colored status words. The cursor row
        // ("FAIL Beta") is a uniform accent band; its word still names the status.
        for (text, color) in [
            ("PASS Alpha", theme::GREEN),
            ("FAIL Beta", theme::accent_color()),
            ("SKIP Gamma", theme::YELLOW),
        ] {
            let (x, y) = find(buffer, text).unwrap();
            for offset in 0..4 {
                assert_eq!(buffer[(x + offset, y)].fg, color);
            }
        }
        let (_, list_y) = find(buffer, "FAIL Beta").unwrap();
        let (_, message_y) = find(buffer, "Cannot connect to service.").unwrap();
        assert!(message_y > list_y);
        let (x, y) = find(buffer, "Beta").unwrap();
        assert_eq!(buffer[(x, y)].fg, theme::accent_color());
        assert!(buffer[(x, y)].modifier.contains(Modifier::REVERSED));
        assert!(buffer_text(buffer).contains("/project/tests/suite.robot:12"));
    }

    #[test]
    fn narrow_results_allow_scrolling_the_complete_execution_error() {
        let mut app = app();
        install(
            &mut app,
            Err(format!(
                "{}Final useful detail",
                "Context line\n".repeat(24)
            )),
        );
        let mut terminal = Terminal::new(TestBackend::new(44, 16)).unwrap();
        terminal
            .draw(|frame| results(frame, &app, frame.area()))
            .unwrap();
        assert!(!buffer_text(terminal.backend().buffer()).contains("Final useful detail"));
        app.result_scroll = 20;
        terminal
            .draw(|frame| results(frame, &app, frame.area()))
            .unwrap();
        assert_color(
            terminal.backend().buffer(),
            "Final useful detail",
            theme::RED,
        );
    }

    #[test]
    fn results_and_execution_adapt_to_short_and_narrow_panes() {
        let mut app = app();
        install(
            &mut app,
            Ok(vec![result(
                "Selected test",
                Status::Fail,
                "A useful failure reason.",
            )]),
        );
        for (width, height) in [(120, 30), (72, 25), (48, 16), (28, 10), (10, 4), (1, 1)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|frame| results(frame, &app, frame.area()))
                .unwrap();
            if width >= 28 && height >= 10 {
                assert!(buffer_text(terminal.backend().buffer()).contains("Selected test"));
            }
            terminal
                .draw(|frame| render(frame, &app, frame.area()))
                .unwrap();
        }
    }
}
