//! The Output tab (design §2): Robot's console, newest at the bottom.
//!
//! Counts, progress and the verdict live in the header alone; this view
//! shows the console text and nothing that repeats them.
use super::{chrome, layout::padded, theme};
use crate::app::App;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};

pub fn render(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    if area.is_empty() {
        return;
    }
    let content = padded(area);
    let run = app.session.run();
    let active = run.active();
    if run.logs.is_empty() && run.pending.is_none() {
        if let Some(error) = &run.result_error {
            let lines: Vec<Line> = (error.lines())
                .map(|line| Line::styled(line, theme::fg(theme::FAIL)))
                .collect();
            frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), content);
        } else if active {
            let spinner = theme::spinner(app.session.elapsed(app.clock.now()));
            let text = format!("{spinner} Waiting for Robot Framework output…");
            chrome::empty(frame, area, &text, None);
        } else {
            chrome::empty(frame, area, "No output yet", Some(("r", "reviews a run")));
        }
        return;
    }
    if content.is_empty() {
        return;
    }
    let height = usize::from(content.height);
    let width = content.width;
    // The console as rows: every complete line, then the unfinished one
    // (the running test's name) with a spinner while the run lasts.
    let spinner = active.then(|| theme::spinner(app.session.elapsed(app.clock.now())));
    let pending = run
        .pending
        .as_ref()
        .map(|(stderr, text)| (*stderr, text.as_str()));
    let total = run.logs.len() + usize::from(pending.is_some());
    let line_at = |at: usize| -> (bool, &str) {
        match run.logs.get(at) {
            Some((stderr, text)) => (*stderr, text.as_str()),
            None => pending.expect("index within total"),
        }
    };
    let rows_of = |at: usize| -> Vec<Line<'static>> {
        let (stderr, source) = line_at(at);
        let running = (at >= run.logs.len() && !stderr)
            .then(|| running_line(source, usize::from(width)))
            .flatten();
        let mut rows: Vec<Line<'static>> = if let Some(rows) = running {
            rows
        } else if source.contains('\t') {
            let expanded = expand_tabs(source);
            (wrapped_console_lines(stderr, &expanded, width).into_iter())
                .map(owned)
                .collect()
        } else {
            (wrapped_console_lines(stderr, source.trim_end_matches(' '), width).into_iter())
                .map(owned)
                .collect()
        };
        if at >= run.logs.len()
            && let Some(spinner) = spinner
        {
            let last = rows.last_mut().expect("one row");
            if last.width() + 2 <= usize::from(width) {
                last.spans.push(Span::raw(" "));
                last.spans.push(Span::styled(spinner, theme::accent()));
            } else {
                rows.push(Line::styled(spinner, theme::accent()));
            }
        }
        rows
    };
    // Like a terminal's scrollback: the view never scrolls past the oldest
    // line. The deepest scroll keeps the first lines filling the viewport.
    let mut top_rows = 0;
    let mut first_screen = 0;
    while first_screen < total && top_rows < height {
        top_rows += rows_of(first_screen).len();
        first_screen += 1;
    }
    let max_scroll = total - first_screen;
    if app.follow_output {
        app.log_scroll = 0;
    } else {
        app.log_scroll = app.log_scroll.min(max_scroll);
    }
    let end = total - app.log_scroll;
    let run = app.session.run();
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
    for at in (0..end).rev() {
        let (stderr, source) = line_at(at);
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
        let mut wrapped = rows_of(at);
        // Suite verdicts and statistics repeat what the header and the test
        // lines already say; only each test's own marker keeps its color.
        if quiet {
            for span in wrapped.iter_mut().flat_map(|line| line.spans.iter_mut()) {
                span.style = theme::muted();
            }
        }
        let remaining = height.saturating_sub(lines.len());
        lines.extend(wrapped.into_iter().rev().take(remaining));
        if lines.len() >= height {
            break;
        }
    }
    lines.reverse();
    // At the top the oldest line is the first row, as in a terminal: if the
    // console is shorter than the pane, it starts at the top.
    frame.render_widget(Paragraph::new(lines), content);
    // Console lines rather than wrapped rows: a cheap, stable measure.
    let viewport = first_screen.max(1).min(total);
    let offset = end.saturating_sub(viewport);
    chrome::scrollbar(frame, area, offset, viewport, total, app.detail_focus);
}

/// The running test's unfinished line: `Name<padding>..F.`, Robot's
/// keyword markers after the padded name. The name stands out, each `.` is
/// a keyword that passed and each `F` one that failed; the padding shrinks
/// to fit the pane, and the markers move under the name when even that
/// does not. `None` when the line is not a test name with markers.
fn running_line(source: &str, width: usize) -> Option<Vec<Line<'static>>> {
    let trimmed = source.trim_end();
    let gap = trimmed.rfind("  ")?;
    let markers = trimmed[gap..].trim_start();
    let name = trimmed[..gap].trim_end();
    if name.is_empty() || markers.is_empty() || !markers.chars().all(|c| matches!(c, '.' | 'F')) {
        return None;
    }
    let marks: Vec<Span<'static>> = markers
        .chars()
        .map(|c| match c {
            'F' => Span::styled("F", theme::bold(theme::FAIL)),
            _ => Span::styled(".", theme::fg(theme::PASS)),
        })
        .collect();
    let name_span = Span::styled(name.to_owned(), theme::accent());
    let (name_width, marks_width) = (name_span.width(), markers.chars().count());
    let padding = trimmed.len() - name.len() - markers.len();
    if name_width + 1 + marks_width <= width {
        let pad = padding.min(width - name_width - marks_width).max(1);
        let mut line = vec![name_span, Span::raw(" ".repeat(pad))];
        line.extend(marks);
        return Some(vec![Line::from(line)]);
    }
    Some(vec![Line::from(name_span), Line::from(marks)])
}

/// Console tab stops, as a terminal sets them.
const TAB_STOP: usize = 8;

/// `text` with each tab replaced by the spaces up to the next tab stop.
fn expand_tabs(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + TAB_STOP);
    let mut column = 0;
    let mut buffer = [0; 4];
    for c in text.chars() {
        if c == '\t' {
            let spaces = TAB_STOP - column % TAB_STOP;
            out.extend(std::iter::repeat_n(' ', spaces));
            column += spaces;
        } else {
            out.push(c);
            column += Span::raw(&*c.encode_utf8(&mut buffer)).width();
        }
    }
    out
}

/// A line that no longer borrows the text it was laid out from.
fn owned(line: Line<'_>) -> Line<'static> {
    let spans: Vec<Span<'static>> = (line.spans.into_iter())
        .map(|span| Span::styled(span.content.into_owned(), span.style))
        .collect();
    Line::from(spans).style(line.style)
}

/// These colors annotate console text only. Progress and counters always come
/// from the reconciled XML results, never from matching these words.
fn console_line(stderr: bool, source: &str) -> Line<'_> {
    // Robot's `====` and `----` frames are structure, not content: a dim solid rule.
    if !stderr && is_rule(source.trim_end()) {
        return rule(source.trim_end().chars().count());
    }
    // Robot's closing `Output:  /path/output.xml`: where the files are.
    if !stderr
        && let Some((label, path)) = ["Output:", "Log:", "Report:", "XUnit:", "Debug:"]
            .into_iter()
            .find_map(|label| {
                let rest = source.strip_prefix(label)?;
                let path = rest.trim_start();
                (rest.len() > path.len() && !path.is_empty())
                    .then(|| (&source[..source.len() - path.len()], path))
            })
    {
        return Line::from(vec![
            Span::styled(label, theme::muted()),
            Span::styled(
                path,
                Style::default()
                    .fg(theme::BLUE)
                    .add_modifier(Modifier::UNDERLINED),
            ),
        ]);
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
            // Only Robot's own words: a `| FAIL |` marker, or a count such as
            // `1 failed`. A test named `Login Fails` or `Failed Retry` is text.
            let token = source[..start].trim_end().ends_with('|')
                && source[index..].trim_start().starts_with('|');
            let count = source[..start]
                .strip_suffix(' ')
                .is_some_and(|before| before.ends_with(|c: char| c.is_ascii_digit()));
            let color = match word {
                "PASS" if token => Some(theme::GREEN),
                "FAIL" if token => Some(theme::RED),
                "SKIP" if token => Some(theme::YELLOW),
                "passed" if count => Some(theme::GREEN),
                "failed" if count => Some(theme::RED),
                "skipped" if count => Some(theme::YELLOW),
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
        return rule(trimmed.len().min(width));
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

/// A console rule drawn as a solid line of `width` cells.
fn rule(width: usize) -> Line<'static> {
    Line::styled("─".repeat(width), theme::dim())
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
        // Console text borrows from source; a rule is drawn to fit, not wrapped.
        let content: &str = match &span.content {
            std::borrow::Cow::Borrowed(content) => content,
            std::borrow::Cow::Owned(_) => {
                used += span.width();
                row.push(span.clone());
                continue;
            }
        };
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{app_for, console, event, finish, small, start};
    use ratatui::{Terminal, backend::TestBackend, buffer::Buffer, style::Color};
    use robotrun_core::{
        execution::results::{RunResults, Status, TestResult},
        model::Project,
        protocol::CoreEvent,
    };
    use std::time::Duration;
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
        let results = results.map(|tests| RunResults {
            tests,
            ..Default::default()
        });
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
    /// A finished run with these results (or this error), the newest History entry.
    fn recorded(results: Result<Vec<TestResult>, String>) -> (TempDir, App) {
        let (directory, mut app) = running();
        finish(
            &mut app,
            results.map(|tests| RunResults {
                tests,
                ..Default::default()
            }),
        );
        (directory, app)
    }
    fn draw_history(app: &mut App, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| super::super::history::render(frame, app, frame.area()))
            .unwrap();
        terminal.backend().buffer().clone()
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
        let length = word.chars().count() as u16;
        if length > buffer.area.width {
            return None;
        }
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width.saturating_sub(length).saturating_add(1) {
                let text: String = (x..x + length).map(|x| buffer[(x, y)].symbol()).collect();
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
        for dx in 0..word.chars().count() as u16 {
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
            start: None,
            elapsed: None,
        }
    }

    #[test]
    fn the_running_tests_unfinished_line_shows_with_a_spinner_until_it_ends() {
        let (_directory, mut app) = running();
        console(&mut app, false, &["Alpha                         | PASS |"]);
        event(
            &mut app,
            CoreEvent::OutputPartial {
                stderr: false,
                line: "Beta                          ".into(),
            },
        );
        app.show_pane(crate::app::Pane::Output);
        let screen = crate::testing::screen(&mut app, 100, 12);
        let spinner = theme::spinner(app.session.elapsed(app.clock.now()));
        assert!(screen.contains(&format!("Beta {spinner}")), "{screen}");
        // The completed line replaces it.
        console(&mut app, false, &["Beta                          | FAIL |"]);
        assert!(app.session.run().pending.is_none());
        let screen = crate::testing::screen(&mut app, 100, 12);
        assert!(
            screen.contains("Beta                          | FAIL |"),
            "{screen}"
        );
        assert!(!screen.contains(&format!("Beta {spinner}")), "{screen}");
    }

    #[test]
    fn a_running_tests_keyword_markers_are_drawn_in_status_colors() {
        let line = format!("Two{}..F", " ".repeat(67));
        let rows = running_line(&line, 100).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].to_string(), line, "the padding stays when it fits");
        assert_eq!(rows[0].spans[0].style.fg, Some(theme::accent_color()));
        let marks: Vec<_> = rows[0].spans[2..].iter().map(|s| s.style.fg).collect();
        assert_eq!(
            marks,
            [Some(theme::PASS), Some(theme::PASS), Some(theme::FAIL)]
        );
        // A narrow pane shrinks the padding; a tiny one puts the markers below.
        let narrow = running_line(&line, 20).unwrap();
        assert_eq!(narrow[0].to_string(), format!("Two{}..F", " ".repeat(14)));
        assert_eq!(running_line(&line, 5).unwrap().len(), 2);
        // Only a name followed by markers counts.
        assert!(running_line("Two   ", 80).is_none());
        assert!(running_line("Two   hello", 80).is_none());
        assert!(running_line("...", 80).is_none());
    }

    #[test]
    fn scrolling_up_stops_at_the_oldest_line_and_new_lines_keep_the_view() {
        let (_directory, mut app) = running();
        let lines: Vec<String> = (0..40).map(|n| format!("line {n:02}")).collect();
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        console(&mut app, false, &lines);
        let draw = |app: &mut App| {
            let mut terminal = Terminal::new(TestBackend::new(40, 10)).unwrap();
            terminal
                .draw(|frame| render(frame, app, frame.area()))
                .unwrap();
            buffer_text(terminal.backend().buffer())
        };
        // Far past the top: the oldest line is the first row and the pane is full.
        app.follow_output = false;
        app.log_scroll = 1_000;
        let text = draw(&mut app);
        let rows: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .collect();
        assert_eq!(rows.first(), Some(&"line 00"), "{text}");
        assert_eq!(rows.len(), 10, "{text}");
        let deepest = app.log_scroll;
        assert_eq!(deepest, 30);
        // One step down from the top moves at once (no hidden overscroll).
        app.log_scroll -= 1;
        assert!(draw(&mut app).lines().next().unwrap().contains("line 01"));
        // New output arrives below without moving what is being read.
        console(&mut app, false, &["new 1", "new 2"]);
        assert!(draw(&mut app).lines().next().unwrap().contains("line 01"));
    }

    #[test]
    fn tabs_in_console_output_reach_the_next_tab_stop() {
        assert_eq!(
            expand_tabs("col1\tcol2\t\tcol3"),
            "col1    col2            col3"
        );
        assert_eq!(expand_tabs("\tx"), "        x");
        assert_eq!(expand_tabs("界\tx"), "界      x");
        let (_directory, mut app) = running();
        console(&mut app, false, &["col1\tcol2\t\tcol3", "Name\t| PASS |"]);
        app.show_pane(crate::app::Pane::Output);
        let screen = crate::testing::screen(&mut app, 100, 12);
        assert!(screen.contains("col1    col2            col3"), "{screen}");
        assert!(screen.contains("Name    | PASS |"), "{screen}");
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
            assert_eq!(console_line(true, line).to_string(), line);
            let shown = console_line(false, line).to_string();
            if is_rule(line) {
                // Robot's rules are drawn as one solid dim line of the same width.
                assert_eq!(shown, "─".repeat(line.len()));
            } else {
                assert_eq!(shown, line);
            }
            console(&mut app, false, &[line]);
        }
        let mut terminal = Terminal::new(TestBackend::new(72, 20)).unwrap();
        terminal
            .draw(|frame| render(frame, &mut app, frame.area()))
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
        let text = buffer_text(buffer);
        // Counts live in the header; no dashed rule survives.
        assert!(!text.contains("Final counts"), "{text}");
        assert!(!text.contains("----------"), "{text}");
    }

    #[test]
    fn status_words_in_test_names_and_messages_stay_plain_text() {
        let (_directory, mut app) = running();
        console(
            &mut app,
            false,
            &[
                "Login Failed Twice :: Fails when locked      | PASS |",
                "Skipped Passed failed FAIL                   | SKIP |",
            ],
        );
        let mut terminal = Terminal::new(TestBackend::new(72, 8)).unwrap();
        terminal
            .draw(|frame| render(frame, &mut app, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        for word in [
            "Login Failed Twice",
            "Fails when",
            "Skipped Passed failed FAIL",
        ] {
            let (x, y) = find(buffer, word).unwrap();
            for dx in 0..word.len() as u16 {
                let fg = buffer[(x + dx, y)].fg;
                assert!(
                    ![theme::RED, theme::GREEN, theme::YELLOW].contains(&fg),
                    "{word} at {dx} is {fg:?}"
                );
            }
        }
        assert_color(buffer, "PASS", theme::GREEN);
        assert_color(buffer, "SKIP", theme::YELLOW);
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
            .draw(|frame| render(frame, &mut app, frame.area()))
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
        assert_eq!(wrapped_console_lines(false, &rule, 30).len(), 1);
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
            .draw(|frame| render(frame, &mut app, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        assert_color(buffer, "PASS", theme::GREEN);
        let text = buffer_text(buffer);
        // Progress and counts are the header's; the console shows only itself.
        assert!(!text.contains("Final counts"), "{text}");
        assert!(!text.contains("PASS 1"));
        assert!(!text.contains("Previous result"));
        assert!(text.contains("A test name wider than the pane"));
    }

    #[test]
    fn narrow_results_stack_complete_status_labels_above_failure_details() {
        let (_directory, mut app) = recorded(Ok(vec![
            result("Alpha", Status::Pass, ""),
            result("Beta", Status::Fail, "Cannot connect to service."),
            result("Gamma", Status::Skip, "Maintenance"),
        ]));
        app.show_pane(crate::app::Pane::History);
        let buffer = draw_history(&mut app, 68, 25);
        // Each result's glyph and name carry its status color, grouped by suite.
        let icons = theme::icons(app.tui.icons);
        for (name, status) in [
            ("Alpha", Status::Pass),
            ("Beta", Status::Fail),
            ("Gamma", Status::Skip),
        ] {
            let color = theme::status_color(status);
            let (x, y) = assert_color(&buffer, name, color);
            assert_eq!(buffer[(x - 2, y)].symbol(), icons.status(status));
        }
        assert!(find(&buffer, "Project › Suite").is_some());
        let (_, row) = find(&buffer, "Beta").unwrap();
        let (_, message) = find(&buffer, "Cannot connect to service.").unwrap();
        assert_eq!(message, row + 1);
        assert_color(&buffer, "Cannot connect to service.", theme::RED);
        // The run's artifacts close the detail.
        assert!(buffer_text(&buffer).contains("report.html"));
    }

    #[test]
    fn narrow_results_allow_scrolling_the_complete_execution_error() {
        let (_directory, mut app) = recorded(Err(format!(
            "{}Final useful detail",
            "Context line\n".repeat(24)
        )));
        let buffer = draw_history(&mut app, 44, 16);
        assert!(!buffer_text(&buffer).contains("Final useful detail"));
        app.history.detail_scroll = 20;
        let buffer = draw_history(&mut app, 44, 16);
        assert_color(&buffer, "Final useful detail", theme::RED);
    }

    #[test]
    fn results_and_execution_adapt_to_short_and_narrow_panes() {
        let (_directory, mut app) = recorded(Ok(vec![result(
            "Selected test",
            Status::Fail,
            "A useful failure reason.",
        )]));
        for (width, height) in [(120, 30), (72, 25), (48, 16), (28, 10), (10, 4), (1, 1)] {
            let buffer = draw_history(&mut app, width, height);
            if width >= 28 && height >= 10 {
                assert!(buffer_text(&buffer).contains("Selected test"));
            }
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|frame| render(frame, &mut app, frame.area()))
                .unwrap();
        }
    }
}
