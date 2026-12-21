//! The Source tab (design §1, §4): what the source does not show, the viewed
//! run's result for the test, then the source with line numbers.
//!
//! Phase 2b: the source agent owns this file. Contract:
//! - `render(frame, app, area)` draws inside the detail frame that
//!   `chrome::detail` owns (`area` is its inner area; keep a 1-column
//!   margin on each side). Tabs and badges are not drawn here.
//! - Scroll is `app.source_scroll` (keys in `app.rs`: `j/k PgUp PgDn g G`);
//!   clamp it here, draw only visible lines, never read files (the source is
//!   `Test::source`, already in memory). `chrome::scrollbar` on overflow.
//! - Highlighting (core `syntax.rs`, `tui.syntax_highlighting`) belongs
//!   here: only the snippet's lines up to the last visible one are tokenized,
//!   carrying the `LineState` from the snippet's first line.
//! - Never repeat the header's run state, the explorer's selection count,
//!   the footer's keys or documentation and `[Tags]` the source already shows.
use super::{chrome, layout::padded, theme};
use crate::app::{App, plural};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use robotrun_core::{
    execution::results::{Status, TestResult},
    model::Test,
    syntax::{LineState, Section, TokenKind, tokenize},
    tree::{Node, NodeKind},
};
use std::time::Duration;

/// Spaces between a line number and the source text.
const GUTTER_GAP: &str = "  ";
/// A tab in source, drawn as spaces (a tab cell has no width of its own).
const TAB: &str = "    ";
/// The most rows a result banner takes.
const BANNER_ROWS: usize = 3;
/// The narrowest message column beside the status pill; narrower panes put
/// the message below it.
const MESSAGE_MIN: usize = 16;
/// Failed tests a group summary lists before "… N more".
const FAILED_LISTED: usize = 8;

pub fn render(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    if area.is_empty() {
        return;
    }
    let content = padded(area);
    let width = usize::from(content.width);
    let height = usize::from(area.height);
    let view = match app.current_node() {
        Some(node) if node.kind == NodeKind::Test => {
            test_view(app, node.tests[0], width, height, app.source_scroll)
        }
        Some(node) if node.kind == NodeKind::Suite => {
            suite_view(app, node, width, height, app.source_scroll)
        }
        Some(node) => {
            let lines = group_lines(app, node, width);
            View::of(lines, height, app.source_scroll)
        }
        None => {
            chrome::empty(
                frame,
                area,
                "No test under the cursor",
                Some(("f", "edit filters")),
            );
            return;
        }
    };
    app.source_scroll = view.scroll;
    frame.render_widget(Paragraph::new(view.lines), content);
    chrome::scrollbar(
        frame,
        area,
        view.scroll,
        height,
        view.total,
        app.detail_focus,
    );
}

/// What one frame of the tab shows: the visible lines, the clamped scroll
/// and how many lines there are in all.
struct View {
    lines: Vec<Line<'static>>,
    scroll: usize,
    total: usize,
}
impl View {
    fn of(lines: Vec<Line<'static>>, height: usize, scroll: usize) -> Self {
        let total = lines.len();
        let scroll = scroll.min(total.saturating_sub(height));
        let lines = lines.into_iter().skip(scroll).take(height).collect();
        Self {
            lines,
            scroll,
            total,
        }
    }
}

/// `text` broken at spaces into lines of at most `width` cells.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = vec![];
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split(' ') {
            let needed = Span::raw(line.as_str()).width() + usize::from(!line.is_empty());
            if !line.is_empty() && needed + Span::raw(word).width() > width {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        lines.push(line);
    }
    lines
}

// ---- a test: meta, banner, source ----

fn test_view(app: &App, index: usize, width: usize, height: usize, scroll: usize) -> View {
    let test = &app.session.project().tests[index];
    let mut head = meta(app, test, width);
    if let Some(result) = app.session.test_result(index) {
        let icons = theme::icons(app.tui.icons);
        head.extend(banner(result, icons.status(result.status), width));
    }
    head.push(Line::raw(""));
    if test.source.trim().is_empty() {
        // Without source text, the name still says which test this is.
        head.push(fit(
            Line::styled(test.name.clone(), theme::bold(theme::FG)),
            width,
        ));
    }
    let count = test.source.lines().count();
    let total = head.len() + count;
    let scroll = scroll.min(total.saturating_sub(height));
    let end = (scroll + height).min(total);
    let mut lines: Vec<Line<'static>> =
        (head.into_iter()).skip(scroll).take(end - scroll).collect();
    // Source rows on screen: `first..last` of the snippet.
    let first = scroll.saturating_sub(total - count);
    let last = end.saturating_sub(total - count);
    if first < last {
        let gutter = digits(test.start_line + count.saturating_sub(1)).max(3);
        let mut state = app.tui.syntax_highlighting.then(|| snippet_state(test));
        for (offset, text) in test.source.lines().enumerate().take(last) {
            let line = source_line(
                test.start_line + offset,
                gutter,
                text,
                state.as_mut(),
                width,
            );
            if offset >= first {
                lines.push(line);
            }
        }
    }
    View {
        lines,
        scroll,
        total,
    }
}

fn digits(number: usize) -> usize {
    number.max(1).ilog10() as usize + 1
}

/// The tokenizer state at a test's first line. A template inherited from the
/// suite makes the body data rows, so the state is primed with one.
fn snippet_state(test: &Test) -> LineState {
    let mut state = LineState::in_section(Section::Settings);
    if test.template.is_some() && !has_setting(&test.source, "template") {
        tokenize("Test Template    Inherited", &mut state);
    }
    tokenize("*** Test Cases ***", &mut state);
    state
}

/// Whether the test's own source sets `[name]` (case, spaces and `_` ignored).
fn has_setting(source: &str, name: &str) -> bool {
    let wanted = format!("[{name}]");
    source.lines().any(|line| {
        let cell = line.trim_start_matches([' ', '\t', '|']);
        let end = [cell.find("  "), cell.find('\t'), cell.find(" |")]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(cell.len());
        let normalized: String = (cell[..end].chars())
            .filter(|c| !matches!(c, ' ' | '_'))
            .flat_map(char::to_lowercase)
            .collect();
        normalized == wanted
    })
}

/// The suite path and location, then only what the source does not show:
/// inherited tags and settings.
fn meta(app: &App, test: &Test, width: usize) -> Vec<Line<'static>> {
    let project = app.session.project();
    let icons = theme::icons(app.tui.icons);
    let mut path = vec![];
    let parts: Vec<&str> = (test.suite_name.split('.'))
        .filter(|part| !part.is_empty())
        .collect();
    for (at, part) in parts.iter().enumerate() {
        if at > 0 {
            path.push(Span::styled(" › ", theme::dim()));
        }
        let style = if at + 1 == parts.len() {
            theme::bold(theme::FG)
        } else {
            theme::fg(theme::BLUE)
        };
        path.push(Span::styled((*part).to_owned(), style));
    }
    let location = Span::styled(
        format!(
            "{}:{}",
            project.relative(&test.path).display(),
            test.start_line
        ),
        theme::info(),
    );
    let mut lines = vec![];
    let path = Line::from(path);
    if path.width() + 3 + location.width() <= width {
        let mut line = path;
        line.spans.push(Span::styled(" · ", theme::dim()));
        line.spans.push(location);
        lines.push(line);
    } else {
        // Narrow: the location keeps a row of its own rather than being cut.
        lines.push(fit(path, width));
        lines.push(fit(Line::from(location), width));
    }

    let highlight = app.tui.syntax_highlighting;
    let mut rows: Vec<(&str, Vec<Span<'static>>)> = vec![];
    let inherited: Vec<&String> = (test.tags.iter())
        .filter(|tag| !test.explicit_tags.contains(tag))
        .collect();
    if !inherited.is_empty() {
        let chips = (inherited.into_iter())
            .map(|tag| Span::styled(format!("{} {tag}", icons.tag), tag_style()))
            .collect();
        rows.push(("tags", chips));
    }
    for (label, setting) in [
        ("setup", &test.setup),
        ("teardown", &test.teardown),
        ("timeout", &test.timeout),
        ("template", &test.template),
    ] {
        if let Some(value) = setting
            && !has_setting(&test.source, label)
        {
            let spans = match label {
                "timeout" => vec![Span::styled(value.clone(), theme::text())],
                _ => call(value, highlight),
            };
            rows.push((label, spans));
        }
    }
    let column = (rows.iter())
        .map(|(label, _)| "inherited ".len() + label.len() + 2)
        .max()
        .unwrap_or_default();
    for (name, spans) in rows {
        let text = format!("inherited {name}");
        let label = Span::styled(format!("{text:<column$}"), theme::muted());
        if name == "tags" {
            lines.extend(chips(label, spans, column, width));
        } else {
            let mut line = vec![label];
            line.extend(spans);
            lines.push(fit(Line::from(line), width));
        }
    }
    if test.dynamic_metadata {
        lines.push(fit(
            Line::styled(
                format!(
                    "{} metadata uses variables or unsupported syntax",
                    icons.warning
                ),
                theme::muted(),
            ),
            width,
        ));
    }
    lines
}

fn tag_style() -> Style {
    theme::fg(theme::GREEN).add_modifier(Modifier::ITALIC)
}

/// Tag chips after `label`, two spaces apart, wrapping under the first chip.
fn chips(
    label: Span<'static>,
    chips: Vec<Span<'static>>,
    column: usize,
    width: usize,
) -> Vec<Line<'static>> {
    let mut lines = vec![];
    let mut line = vec![label];
    let mut used = column;
    for chip in chips {
        let gap = usize::from(used > column) * 2;
        if used > column && used + gap + chip.width() > width {
            lines.push(fit(Line::from(std::mem::take(&mut line)), width));
            line.push(Span::raw(" ".repeat(column)));
            used = column;
        } else if gap > 0 {
            line.push(Span::raw("  "));
            used += gap;
        }
        used += chip.width();
        line.push(chip);
    }
    lines.push(fit(Line::from(line), width));
    lines
}

/// A setting's value (`Log    Preparing …`) styled as the keyword call it is.
fn call(value: &str, highlight: bool) -> Vec<Span<'static>> {
    if !highlight {
        return vec![Span::styled(clean(value), theme::text())];
    }
    let line = format!("{TAB}{value}");
    let mut state = LineState::in_section(Section::TestCases);
    (tokenize(&line, &mut state).into_iter())
        .filter(|token| token.range.start >= TAB.len())
        .map(|token| Span::styled(clean(&line[token.range]), token_style(token.kind)))
        .collect()
}

/// The viewed run's result: `✗ FAIL  0.03s  message`, the message wrapped
/// beside the pill (below it on a narrow pane); at most `BANNER_ROWS` rows.
/// A pass shows no message. Keys live in the footer, never here.
fn banner(result: &TestResult, glyph: &str, width: usize) -> Vec<Line<'static>> {
    let status = result.status;
    let mut head = vec![theme::pill(
        format!("{glyph} {}", theme::status_label(status)),
        theme::status_color(status),
    )];
    if let Some(elapsed) = result.elapsed {
        head.push(Span::styled(
            format!("  {}", seconds(elapsed)),
            theme::fg(theme::INFO),
        ));
    }
    let head_width: usize = head.iter().map(Span::width).sum();
    let plain = robotrun_core::execution::results::plain_message(&result.message);
    let message = match status {
        Status::Pass => "",
        _ => plain.trim(),
    };
    let beside = width >= head_width + 2 + MESSAGE_MIN;
    let column = if beside { head_width + 2 } else { 1 };
    let room = width.saturating_sub(column).max(1);
    let mut texts: Vec<String> = if message.is_empty() {
        vec![]
    } else {
        wrap(message, room)
    };
    let budget = BANNER_ROWS - usize::from(!beside);
    if texts.len() > budget {
        texts.truncate(budget);
        if let Some(last) = texts.last_mut() {
            *last = ellipsis(last, room);
        }
    }
    let message_style = theme::fg(theme::status_color(status)).add_modifier(Modifier::ITALIC);
    let mut lines = vec![];
    let mut first = head;
    let mut texts = texts.into_iter();
    if beside && let Some(text) = texts.next() {
        first.push(Span::raw("  "));
        first.push(Span::styled(text, message_style));
    }
    lines.push(Line::from(first));
    for text in texts {
        lines.push(Line::from(vec![
            Span::raw(" ".repeat(column)),
            Span::styled(text, message_style),
        ]));
    }
    lines.into_iter().map(|line| fit(line, width)).collect()
}

/// `text` cut to `room` cells and marked `…` (it continues past the banner).
fn ellipsis(text: &str, room: usize) -> String {
    let cut = chrome::truncate(text, room.saturating_sub(1));
    if cut.ends_with('…') || room == 0 {
        cut
    } else {
        format!("{cut}…")
    }
}

/// A test's duration as the tree shows it: `0.03s`, then `1m 05s`.
fn seconds(elapsed: Duration) -> String {
    if elapsed.as_secs() < 60 {
        format!("{:.2}s", elapsed.as_secs_f64())
    } else {
        chrome::duration(elapsed)
    }
}

/// One source row: a right-aligned dim line number, then the text,
/// highlighted when `state` is given (and advanced past it), cut to `width`.
fn source_line(
    number: usize,
    gutter: usize,
    text: &str,
    state: Option<&mut LineState>,
    width: usize,
) -> Line<'static> {
    let mut spans = vec![Span::styled(
        format!("{number:>gutter$}{GUTTER_GAP}"),
        theme::dim(),
    )];
    match state {
        Some(state) => {
            for token in tokenize(text, state) {
                let text = clean(&text[token.range]);
                if !text.is_empty() {
                    spans.push(Span::styled(text, token_style(token.kind)));
                }
            }
        }
        None => spans.push(Span::styled(clean(text), theme::text())),
    }
    fit(Line::from(spans), width)
}

/// Design §4, in the palette's hues as an editor's colorscheme draws Robot
/// files: definitions blue, keyword calls aqua, settings and sections
/// purple, variables yellow, control flow red, comments grey.
fn token_style(kind: TokenKind) -> Style {
    match kind {
        TokenKind::SectionHeader => theme::bold(theme::MAGENTA),
        TokenKind::Name => theme::bold(theme::BLUE),
        TokenKind::Keyword => theme::fg(theme::CYAN),
        TokenKind::Setting => theme::fg(theme::MAGENTA),
        TokenKind::Argument => theme::text(),
        TokenKind::Variable => theme::fg(theme::variable_color()),
        TokenKind::Comment => theme::dim().add_modifier(Modifier::ITALIC),
        TokenKind::Control => theme::bold(theme::RED),
        TokenKind::Continuation => theme::muted(),
        TokenKind::Tag => tag_style(),
        TokenKind::Separator => Style::default(),
    }
}

/// Source text as cells: tabs as spaces, no byte-order mark.
fn clean(text: &str) -> String {
    text.replace('\t', TAB).replace('\u{feff}', "")
}

/// `line` cut to `width` cells, ending in a muted `…` when cut.
fn fit(line: Line<'static>, width: usize) -> Line<'static> {
    if line.width() <= width {
        return line;
    }
    let style = line.style;
    let mut spans = vec![];
    let mut used = 0;
    for span in line.spans {
        let cells = span.width();
        if used + cells < width {
            used += cells;
            spans.push(span);
            continue;
        }
        let mut text = String::new();
        for c in span.content.chars() {
            let cells = Span::raw(c.encode_utf8(&mut [0; 4]) as &str).width();
            if used + cells + 1 > width {
                break;
            }
            text.push(c);
            used += cells;
        }
        if !text.is_empty() {
            spans.push(Span::styled(text, span.style));
        }
        break;
    }
    if width > 0 {
        spans.push(Span::styled("…", theme::muted()));
    }
    Line::from(spans).style(style)
}

// ---- a suite: every test's source ----

/// A suite file: its name, path and counts, then each of its tests as the
/// file has it (line numbers, highlighting), the viewed run's status glyph
/// on each test's first row and its failure or skip message below it.
/// Only the tests on screen are laid out and highlighted.
fn suite_view(app: &App, node: &Node, width: usize, height: usize, scroll: usize) -> View {
    let session = &app.session;
    let project = session.project();
    let icons = theme::icons(app.tui.icons);
    let mut head = group_head(app, node, width);
    head.extend(notes(app, width));
    head.push(Line::raw(""));
    let mut tests = node.tests.clone();
    tests.sort_by_key(|&test| (project.tests[test].start_line, test));
    let last_line = (tests.iter())
        .map(|&test| {
            let test = &project.tests[test];
            test.start_line + test.source.lines().count().saturating_sub(1)
        })
        .max()
        .unwrap_or(1);
    let gutter = digits(last_line).max(3);
    // The status column: a glyph and a space.
    const STATUS: usize = 2;
    let message = |test: usize| -> Option<(Status, String)> {
        let result = session.test_result(test)?;
        let plain = robotrun_core::execution::results::plain_message(&result.message);
        let text = plain.trim();
        (result.status != Status::Pass && !text.is_empty()).then(|| {
            (
                result.status,
                text.lines().next().unwrap_or(text).to_owned(),
            )
        })
    };
    let rows = |at: usize, test: usize| -> usize {
        let source = project.tests[test].source.lines().count().max(1);
        source + usize::from(message(test).is_some()) + usize::from(at + 1 < tests.len())
    };
    let total = head.len()
        + (tests.iter().enumerate())
            .map(|(at, &t)| rows(at, t))
            .sum::<usize>();
    let scroll = scroll.min(total.saturating_sub(height));
    let end = scroll + height;
    let mut lines: Vec<Line<'static>> = head;
    for (at, &index) in tests.iter().enumerate() {
        let first = lines.len();
        let count = rows(at, index);
        if first >= end {
            break;
        }
        if first + count <= scroll {
            // Off screen above: placeholders keep the row count right.
            lines.extend(std::iter::repeat_n(Line::default(), count));
            continue;
        }
        let test = &project.tests[index];
        let status = session.status_of(index);
        let glyph = match status {
            Some(status) => Span::styled(
                format!("{} ", icons.status(status)),
                theme::bold(theme::status_color(status)),
            ),
            None => Span::raw("  "),
        };
        let blank = || Span::raw(" ".repeat(STATUS));
        let room = width.saturating_sub(STATUS);
        if test.source.trim().is_empty() {
            let mut line = vec![glyph.clone()];
            line.push(Span::styled(
                format!("{:>gutter$}{GUTTER_GAP}", test.start_line),
                theme::dim(),
            ));
            line.push(Span::styled(
                test.name.clone(),
                token_style(TokenKind::Name),
            ));
            lines.push(fit(Line::from(line), width));
        } else {
            let mut state = app.tui.syntax_highlighting.then(|| snippet_state(test));
            for (offset, text) in test.source.lines().enumerate() {
                let mut line =
                    source_line(test.start_line + offset, gutter, text, state.as_mut(), room);
                line.spans
                    .insert(0, if offset == 0 { glyph.clone() } else { blank() });
                lines.push(line);
            }
        }
        if let Some((status, text)) = message(index) {
            let indent = STATUS + gutter + GUTTER_GAP.len();
            lines.push(fit(
                Line::from(vec![
                    Span::raw(" ".repeat(indent)),
                    Span::styled(
                        text,
                        theme::fg(theme::status_color(status)).add_modifier(Modifier::ITALIC),
                    ),
                ]),
                width,
            ));
        }
        if at + 1 < tests.len() {
            lines.push(Line::raw(""));
        }
    }
    let lines = lines.into_iter().skip(scroll).take(height).collect();
    View {
        lines,
        scroll,
        total,
    }
}

/// A group's name, then `suite · path · 4 tests  ✓ 2  ✗ 1`.
fn group_head(app: &App, node: &Node, width: usize) -> Vec<Line<'static>> {
    let session = &app.session;
    let project = session.project();
    let title_style = match node.kind {
        NodeKind::Directory => theme::bold(theme::BLUE),
        _ => theme::special(),
    };
    let mut lines = vec![fit(Line::styled(node.label.clone(), title_style), width)];
    let kind = match node.kind {
        NodeKind::Directory => "directory",
        _ => "suite",
    };
    let total = node.tests.len();
    let mut about = vec![Span::styled(kind, theme::muted())];
    if node.kind == NodeKind::Suite
        && let Some(&test) = node.tests.first()
    {
        about.push(Span::styled(" · ", theme::dim()));
        about.push(Span::styled(
            project
                .relative(&project.tests[test].path)
                .display()
                .to_string(),
            theme::info(),
        ));
    }
    about.push(Span::styled(" · ", theme::dim()));
    about.push(Span::styled(total.to_string(), theme::info()));
    about.push(Span::styled(
        format!(" test{}", plural(total)),
        theme::muted(),
    ));
    let mut counts = (0, 0, 0);
    for &test in &node.tests {
        match session.status_of(test) {
            Some(Status::Pass) => counts.0 += 1,
            Some(Status::Fail) => counts.1 += 1,
            Some(Status::Skip) => counts.2 += 1,
            None => {}
        }
    }
    let counts = chrome::counts(app, counts, false);
    if !counts.is_empty() {
        about.push(Span::raw("   "));
        about.extend(counts);
    }
    lines.push(fit(Line::from(about), width));
    lines
}

// ---- a directory ----

/// What the group holds and which of its tests failed in the viewed run.
fn group_lines(app: &App, node: &Node, width: usize) -> Vec<Line<'static>> {
    let session = &app.session;
    let project = session.project();
    let icons = theme::icons(app.tui.icons);
    let mut lines = group_head(app, node, width);
    let failed: Vec<usize> = (node.tests.iter().copied())
        .filter(|&test| session.status_of(test) == Some(Status::Fail))
        .collect();
    if !failed.is_empty() {
        lines.push(Line::raw(""));
        lines.push(Line::styled("Failed in the viewed run", theme::muted()));
        for &test in failed.iter().take(FAILED_LISTED) {
            lines.push(fit(
                Line::from(vec![
                    Span::styled(format!("{} ", icons.fail), theme::fg(theme::FAIL)),
                    Span::styled(project.tests[test].name.clone(), theme::text()),
                ]),
                width,
            ));
        }
        if failed.len() > FAILED_LISTED {
            lines.push(Line::styled(
                format!("… {} more", failed.len() - FAILED_LISTED),
                theme::dim(),
            ));
        }
    }
    lines.extend(notes(app, width));
    lines
}

/// Discovery's notes, then why the environment runs use may not run (the
/// header's chip only marks it), after a blank row; nothing without notes.
fn notes(app: &App, width: usize) -> Vec<Line<'static>> {
    let session = &app.session;
    let icons = theme::icons(app.tui.icons);
    let warnings: Vec<&str> = (session.project().warnings.iter().map(String::as_str))
        .chain(session.environment_warning())
        .collect();
    let mut lines = vec![];
    if !warnings.is_empty() {
        lines.push(Line::raw(""));
        lines.push(Line::styled(
            format!("{} Discovery notes", icons.warning),
            theme::fg(theme::KEY),
        ));
        for warning in warnings {
            for text in wrap(warning, width.saturating_sub(2)) {
                lines.push(fit(
                    Line::styled(format!("  {text}"), theme::muted()),
                    width,
                ));
            }
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{disk, finish, results, row};
    use ratatui::{Terminal, backend::TestBackend, buffer::Buffer, style::Color};

    const SUITE: &str = "\
*** Settings ***
Test Tags       inherited
Test Setup      Log    Suite setup
Test Teardown   Log    Suite teardown

*** Test Cases ***
Plain Test
    [Documentation]    Says hello.
    [Tags]    own
    Log    hello

Own Setup
    [Setup]    No Operation
    # a comment
    ${x}=    Set Variable    1
    FOR    ${i}    IN RANGE    2
        Log    ${i}
    END
    Log    one
    ...    two
";

    /// The sample suite with the cursor on `label`.
    fn app_on(label: &str) -> (tempfile::TempDir, App) {
        let (directory, mut app) = disk(&[("suite.robot", SUITE)]);
        app.cursor = row(&app, label).unwrap();
        (directory, app)
    }
    fn draw(app: &mut App, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| render(frame, app, frame.area()))
            .unwrap();
        terminal.backend().buffer().clone()
    }
    fn text(buffer: &Buffer) -> Vec<String> {
        crate::testing::rows(buffer)
    }
    /// The cell where `needle` first appears (rows of one-cell characters).
    fn cell<'a>(buffer: &'a Buffer, needle: &str) -> &'a ratatui::buffer::Cell {
        let rows = text(buffer);
        let (y, at) = (rows.iter().enumerate())
            .find_map(|(y, row)| row.find(needle).map(|at| (y, at)))
            .unwrap_or_else(|| panic!("{needle:?} not on screen:\n{}", rows.join("\n")));
        let x = rows[y][..at].chars().count();
        &buffer[(x as u16, y as u16)]
    }
    fn failing(status: Status, message: &str) -> TestResult {
        TestResult {
            message: message.into(),
            elapsed: Some(Duration::from_millis(30)),
            ..crate::testing::result("S.T", status)
        }
    }
    /// `test`'s result in the session's own run.
    fn result_for(app: &mut App, test: &str, status: Status, message: &str) {
        let project = app.session.project();
        let test = project.tests.iter().find(|t| t.name == test).unwrap();
        let result = TestResult {
            name: test.name.clone(),
            long_name: format!("{}.{}", test.suite_name, test.name),
            ..failing(status, message)
        };
        finish(app, results(vec![result]));
    }

    #[test]
    fn highlighting_preserves_unicode_source() {
        for source in [
            "    Log    ${value}    héllo",
            "    [Tags]    smoke",
            "# comment",
            "*** Test Cases ***",
            "    😀",
        ] {
            for highlight in [true, false] {
                let mut state = LineState::in_section(Section::TestCases);
                let state = highlight.then_some(&mut state);
                let line = source_line(7, 3, source, state, 80);
                let text: String = line.spans[1..].iter().map(|s| s.content.as_ref()).collect();
                assert_eq!(text, source);
                assert_eq!(line.spans[0].content, "  7  ");
            }
        }
    }

    #[test]
    fn banners_wrap_at_spaces_within_the_width() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("a\nb", 10), ["a", "b"]);
        assert_eq!(wrap("unbreakable", 4), ["unbreakable"]);
    }

    #[test]
    fn meta_shows_inherited_tags_but_not_explicit_ones_or_documentation() {
        let (_directory, mut app) = app_on("Plain Test");
        let screen = text(&draw(&mut app, 70, 20)).join("\n");
        assert!(screen.contains("› Suite · suite.robot:7"), "{screen}");
        assert!(screen.contains("inherited tags"), "{screen}");
        assert!(screen.contains("# inherited"), "{screen}");
        assert!(
            !screen.contains("# own"),
            "explicit tags stay in the source\n{screen}"
        );
        assert_eq!(screen.matches(" own").count(), 1, "{screen}");
        assert_eq!(
            screen.matches("Says hello.").count(),
            1,
            "documentation is shown once, in the source\n{screen}"
        );
    }

    #[test]
    fn inherited_setup_shows_only_when_the_body_has_none() {
        let (_directory, mut app) = app_on("Plain Test");
        let screen = text(&draw(&mut app, 70, 20)).join("\n");
        assert!(
            screen.contains("inherited setup     Log    Suite setup"),
            "{screen}"
        );
        assert!(screen.contains("inherited teardown  Log    Suite teardown"));

        let (_directory, mut app) = app_on("Own Setup");
        let screen = text(&draw(&mut app, 70, 20)).join("\n");
        assert!(!screen.contains("inherited setup"), "{screen}");
        assert!(!screen.contains("Suite setup"), "{screen}");
        assert!(screen.contains("inherited teardown"), "{screen}");
        assert!(has_setting("    [ Setup ]    x", "setup"));
        assert!(has_setting("| [Tear_Down] | x", "teardown"));
        assert!(!has_setting("    [Documentation]    see [Setup]", "setup"));
    }

    #[test]
    fn banners_show_the_status_duration_and_message() {
        let fail = banner(&failing(Status::Fail, "denied != accepted"), "✗", 60);
        assert_eq!(fail.len(), 1);
        let row = fail[0].to_string();
        assert_eq!(row, " ✗ FAIL   0.03s  denied != accepted");
        // Keys are the footer's: no hint in the pane.
        assert!(!row.contains("Enter"), "{row}");
        let pill = &fail[0].spans[0].style;
        assert_eq!(pill.fg, Some(Color::Red));
        assert!(pill.add_modifier.contains(Modifier::REVERSED));

        let pass = banner(&failing(Status::Pass, "merged note"), "✓", 60);
        assert_eq!(pass.len(), 1);
        assert_eq!(
            pass[0].to_string(),
            " ✓ PASS   0.03s",
            "a pass has no message"
        );
        assert_eq!(pass[0].spans[0].style.fg, Some(Color::Green));

        let skip = banner(&failing(Status::Skip, "not today"), "↷", 60);
        assert_eq!(skip[0].to_string(), " ↷ SKIP   0.03s  not today");
        assert_eq!(skip[0].spans[0].style.fg, Some(Color::Yellow));
    }

    #[test]
    fn banner_messages_wrap_to_three_rows_at_most() {
        let long = failing(Status::Fail, &"word ".repeat(60));
        let lines = banner(&long, "✗", 40);
        assert_eq!(lines.len(), 3, "{lines:?}");
        for line in &lines {
            assert!(line.width() <= 40, "{line:?}");
        }
        let last = lines[2].to_string();
        assert!(last.contains('…'), "{last}");
        // Continuation rows line up under the message.
        let column = " ".repeat(" ✗ FAIL   0.03s  ".chars().count());
        assert!(lines[1].to_string().starts_with(&column), "{lines:?}");
        // A narrow pane puts the message below the pill.
        let lines = banner(&long, "✗", 20);
        assert!(lines.len() <= 3);
        assert_eq!(lines[0].to_string().trim_end(), " ✗ FAIL   0.03s");
        assert!(lines[1].to_string().starts_with(" word"), "{lines:?}");
        // A short message fits beside the pill on one row.
        let short = failing(Status::Fail, "a b c d e f g");
        assert_eq!(banner(&short, "✗", 34).len(), 1);
    }

    #[test]
    fn the_banner_follows_the_viewed_runs_result() {
        let (_directory, mut app) = app_on("Plain Test");
        let screen = text(&draw(&mut app, 70, 20)).join("\n");
        for absent in ["FAIL", "PASS", "SKIP", "history"] {
            assert!(!screen.contains(absent), "no result, no banner\n{screen}");
        }
        result_for(&mut app, "Plain Test", Status::Fail, "boom happened");
        let rows = text(&draw(&mut app, 70, 20));
        let screen = rows.join("\n");
        assert!(screen.contains("✗ FAIL   0.03s  boom happened"), "{screen}");
        // The banner sits between the meta block and the source.
        let at = |needle| rows.iter().position(|r| r.contains(needle)).unwrap();
        assert!(at("inherited tags") < at("FAIL"), "{screen}");
        assert!(at("FAIL") < at("Plain Test"), "{screen}");
    }

    #[test]
    fn tokens_take_their_design_styles() {
        let (_directory, mut app) = app_on("Own Setup");
        let buffer = draw(&mut app, 70, 20);
        let style = |needle| {
            let cell = cell(&buffer, needle);
            (cell.fg, cell.modifier)
        };
        let bold = Modifier::BOLD;
        let none = Modifier::empty();
        assert_eq!(style("Own Setup"), (Color::Blue, bold), "names");
        assert_eq!(style("[Setup]"), (Color::Magenta, none), "settings");
        assert_eq!(
            style("No Operation"),
            (Color::Reset, none),
            "setting values"
        );
        assert_eq!(style("Set Variable"), (Color::Cyan, none), "keywords");
        assert_eq!(
            style("# a comment"),
            (Color::DarkGray, Modifier::DIM | Modifier::ITALIC),
            "comments"
        );
        let variable = theme::variable_color();
        assert_eq!(style("${x}="), (variable, none), "variables");
        assert_eq!(style("${i}    IN"), (variable, none));
        assert_eq!(style("FOR"), (Color::Red, bold), "control words");
        assert_eq!(style("IN RANGE"), (Color::Red, bold));
        assert_eq!(style("END"), (Color::Red, bold));
        assert_eq!(style("..."), (Color::DarkGray, none), "continuation");
        assert_eq!(style("two"), (Color::Reset, none), "arguments");

        let (_directory, mut app) = app_on("Plain Test");
        let buffer = draw(&mut app, 70, 20);
        let rows = text(&buffer);
        let y = rows.iter().position(|r| r.contains("[Tags]")).unwrap();
        let x = rows[y].find(" own").unwrap() + 1;
        let own = &buffer[(x as u16, y as u16)];
        assert_eq!(own.fg, Color::Green, "tags");
        assert!(own.modifier.contains(Modifier::ITALIC), "tags");
        let gap = &buffer[(x as u16 - 1, y as u16)];
        assert!(!gap.modifier.contains(Modifier::ITALIC), "separators");
        let chip = cell(&buffer, "# inherited");
        assert_eq!(chip.fg, Color::Green, "tag chips");
        let header = token_style(TokenKind::SectionHeader);
        assert!(
            header.add_modifier.contains(Modifier::BOLD),
            "section headers"
        );
        assert_eq!(token_style(TokenKind::Separator), Style::default());
    }

    #[test]
    fn an_inherited_template_makes_body_rows_data() {
        let suite = "*** Settings ***\nTest Template    Should Be Equal\n\n\
                     *** Test Cases ***\nTemplated\n    alpha    alpha\n";
        let (_directory, mut app) = disk(&[("suite.robot", suite)]);
        app.cursor = row(&app, "Templated").unwrap();
        let buffer = draw(&mut app, 60, 10);
        let screen = text(&buffer).join("\n");
        assert!(
            screen.contains("inherited template  Should Be Equal"),
            "{screen}"
        );
        let data = cell(&buffer, "alpha");
        assert_eq!((data.fg, data.modifier), (Color::Reset, Modifier::empty()));
    }

    #[test]
    fn highlighting_off_draws_plain_text() {
        let (_directory, mut app) = app_on("Own Setup");
        app.tui.syntax_highlighting = false;
        let buffer = draw(&mut app, 70, 20);
        let rows = text(&buffer);
        let first = rows.iter().position(|r| r.contains("Own Setup")).unwrap();
        for (y, _) in rows.iter().enumerate().skip(first) {
            for x in 7..70 {
                let cell = &buffer[(x, y as u16)];
                assert_eq!(cell.fg, Color::Reset, "({x}, {y})");
                assert_eq!(cell.modifier, Modifier::empty(), "({x}, {y})");
            }
        }
        // The inherited teardown is plain too.
        let teardown = cell(&buffer, "Log    Suite teardown");
        assert_eq!(teardown.modifier, Modifier::empty());
    }

    #[test]
    fn the_gutter_numbers_source_lines_from_the_tests_first_line() {
        let (_directory, mut app) = app_on("Own Setup");
        let buffer = draw(&mut app, 70, 20);
        let rows = text(&buffer);
        let first = rows.iter().position(|r| r.contains("Own Setup")).unwrap();
        let expected = [
            "  12  Own Setup",
            "  13      [Setup]    No Operation",
            "  14      # a comment",
            "  15      ${x}=    Set Variable    1",
            "  16      FOR    ${i}    IN RANGE    2",
            "  17          Log    ${i}",
            "  18      END",
            "  19      Log    one",
            "  20      ...    two",
        ];
        for (at, line) in expected.into_iter().enumerate() {
            assert_eq!(rows[first + at].trim_end(), line);
        }
        let number = &buffer[(3, first as u16)];
        assert_eq!(number.fg, Color::DarkGray);
        assert!(number.modifier.contains(Modifier::DIM));
        // Wider numbers widen the gutter.
        assert_eq!(digits(9), 1);
        assert_eq!(digits(1000), 4);
    }

    #[test]
    fn tabs_and_wide_characters_keep_their_width_and_overflow_ends_in_an_ellipsis() {
        let mut state = LineState::in_section(Section::TestCases);
        let line = source_line(3, 3, "\tLog\t😀 héllo", Some(&mut state), 80);
        assert_eq!(line.to_string(), "  3      Log    😀 héllo");
        assert_eq!(line.width(), 5 + 4 + 3 + 4 + 2 + 6);
        let wide = "    Log    😀😀😀😀 漢字漢字";
        for width in 6..40 {
            let mut state = LineState::in_section(Section::TestCases);
            let line = source_line(3, 3, wide, Some(&mut state), width);
            assert!(line.width() <= width, "{width}: {line:?}");
            assert_eq!(line.to_string().ends_with('…'), width < 5 + 28, "{width}");
        }
        let plain = source_line(3, 3, "\tx", None, 80);
        assert_eq!(plain.to_string(), "  3      x");
        assert_eq!(fit(Line::raw("abcdef"), 4).to_string(), "abc…");
        assert_eq!(fit(Line::raw("ab😀"), 3).to_string(), "ab…");
        assert_eq!(fit(Line::raw("abc"), 3).to_string(), "abc");
    }

    #[test]
    fn scrolling_is_clamped_to_the_last_screenful() {
        let (_directory, mut app) = app_on("Own Setup");
        app.source_scroll = 1000;
        let rows = text(&draw(&mut app, 70, 5));
        // Meta (path, tags, teardown), a blank row, nine source lines.
        assert_eq!(app.source_scroll, 4 + 9 - 5);
        assert!(rows[4].contains("...    two"), "{rows:#?}");
        app.source_scroll = 2;
        let rows = text(&draw(&mut app, 70, 5));
        assert_eq!(app.source_scroll, 2);
        assert!(rows[0].contains("inherited teardown"), "{rows:#?}");
        assert!(rows[2].contains("Own Setup"), "{rows:#?}");
        // A suite row scrolls its tests the same way: title, summary, a
        // blank row, Plain Test (4 rows), a gap, Own Setup (9 rows).
        app.cursor = row(&app, "Suite").unwrap();
        app.source_scroll = 1000;
        let rows = text(&draw(&mut app, 70, 1));
        assert_eq!(app.source_scroll, 16);
        assert!(rows[0].contains("...    two"), "{rows:#?}");
    }

    #[test]
    fn groups_list_their_failures_without_repeating_the_selection_count() {
        let (_directory, mut app) = app_on("Own Setup");
        result_for(&mut app, "Own Setup", Status::Fail, "boom");
        app.cursor = row(&app, "Suite").unwrap();
        let screen = text(&draw(&mut app, 70, 20)).join("\n");
        assert!(screen.contains("suite · suite.robot · 2 tests"), "{screen}");
        // The suite's counts, then each test's source with its status and message.
        assert!(screen.contains("2 tests   ✗ 1"), "{screen}");
        assert!(screen.contains("Plain Test"), "{screen}");
        assert!(screen.contains(" ✗  12  Own Setup"), "{screen}");
        assert!(screen.contains("        boom"), "{screen}");
        assert!(screen.contains("boom"), "{screen}");
        assert!(!screen.contains("selected"), "{screen}");
    }

    #[test]
    fn groups_say_why_the_environment_in_use_may_not_run() {
        let (_directory, mut app) = app_on("Suite");
        let screen = text(&draw(&mut app, 70, 12)).join("\n");
        assert!(!screen.contains("Discovery notes"), "{screen}");
        let warning = "Robot Framework version check failed (exit 127): not found";
        crate::testing::event(
            &mut app,
            robotrun_core::protocol::CoreEvent::EnvironmentChecked {
                warning: Some(warning.into()),
            },
        );
        let screen = text(&draw(&mut app, 70, 12)).join("\n");
        assert!(screen.contains("Discovery notes"), "{screen}");
        assert!(screen.contains("(exit 127)"), "{screen}");
    }

    #[test]
    fn tiny_areas_never_panic() {
        let (_directory, mut app) = app_on("Own Setup");
        let message = "long message ".repeat(30);
        result_for(&mut app, "Own Setup", Status::Fail, &message);
        for label in ["Own Setup", "Suite"] {
            app.cursor = row(&app, label).unwrap();
            for width in 1..12 {
                for height in 1..6 {
                    app.source_scroll = usize::from(width * height);
                    draw(&mut app, width, height);
                }
            }
        }
        let result = failing(Status::Fail, &"x ".repeat(100));
        for width in 0..40 {
            let lines = banner(&result, "✗", width);
            assert!(lines.len() <= BANNER_ROWS, "{width}: {lines:?}");
            for line in &lines {
                assert!(line.width() <= width, "{width}: {line:?}");
            }
        }
        // Nothing under the cursor: the empty state.
        app.cursor = usize::MAX;
        draw(&mut app, 30, 3);
    }
}
