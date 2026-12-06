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
//!   here; this version prints plain text.
//! - Never repeat the header's run state, the explorer's selection count or
//!   documentation and `[Tags]` the source already shows.
use super::{chrome, layout::padded, theme};
use crate::app::{App, plural};
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::Paragraph,
};
use robotrun_core::{execution::results::Status, model::Test, tree::NodeKind};

pub fn render(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    if area.is_empty() {
        return;
    }
    let content = padded(area);
    let lines = match app.current_test() {
        Some(test) => test_lines(app, test, usize::from(content.width)),
        None => match group_lines(app) {
            Some(lines) => lines,
            None => {
                chrome::empty(
                    frame,
                    area,
                    "No test under the cursor",
                    Some(("f", "edit filters")),
                );
                return;
            }
        },
    };
    let height = usize::from(area.height);
    let total = lines.len();
    app.source_scroll = app.source_scroll.min(total.saturating_sub(height));
    let visible: Vec<Line> = lines
        .into_iter()
        .skip(app.source_scroll)
        .take(height)
        .collect();
    frame.render_widget(Paragraph::new(visible), content);
    chrome::scrollbar(
        frame,
        area,
        app.source_scroll,
        height,
        total,
        app.detail_focus,
    );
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

/// One source line: a right-aligned line number, then the text (tabs as spaces).
fn source_line(number: usize, gutter: usize, text: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{number:>gutter$}  "), theme::dim()),
        Span::styled(text.replace('\t', "    "), theme::text()),
    ])
}

fn test_lines(app: &App, test: &Test, width: usize) -> Vec<Line<'static>> {
    let session = &app.session;
    let project = session.project();
    let icons = theme::icons(app.tui.icons);
    let mut lines = vec![Line::from(vec![
        Span::styled(test.suite_name.replace('.', " › "), theme::muted()),
        Span::styled(
            format!(
                " · {}:{}",
                project.relative(&test.path).display(),
                test.start_line
            ),
            theme::dim(),
        ),
    ])];
    // Only what the source does not show: inherited tags and settings.
    let inherited: Vec<&String> = (test.tags.iter())
        .filter(|tag| !test.explicit_tags.contains(tag))
        .collect();
    if !inherited.is_empty() {
        let mut spans = vec![Span::styled("inherited tags ", theme::muted())];
        for tag in inherited {
            spans.push(Span::raw(" "));
            spans.push(Span::styled(
                format!("{}{tag}", icons.tag),
                theme::text().add_modifier(ratatui::style::Modifier::UNDERLINED),
            ));
        }
        lines.push(Line::from(spans));
    }
    let source = test.source.to_lowercase();
    for (label, setting, marker) in [
        ("setup", &test.setup, "[setup]"),
        ("teardown", &test.teardown, "[teardown]"),
        ("timeout", &test.timeout, "[timeout]"),
        ("template", &test.template, "[template]"),
    ] {
        if let Some(value) = setting
            && !source.contains(marker)
        {
            lines.push(Line::from(vec![
                Span::styled(format!("inherited {label} "), theme::muted()),
                Span::styled(value.clone(), theme::text()),
            ]));
        }
    }
    if test.dynamic_metadata {
        lines.push(Line::styled(
            format!(
                "{} metadata uses variables or unsupported syntax",
                icons.warning
            ),
            theme::muted(),
        ));
    }
    let index = project.tests.iter().position(|t| t.id == test.id);
    if let Some(index) = index {
        lines.extend(banner(app, index, width));
    }
    lines.push(Line::raw(""));
    if test.source.trim().is_empty() {
        // Without source text, the name still says which test this is.
        lines.push(Line::styled(test.name.clone(), theme::bold(theme::FG)));
    }
    let gutter = (test.end_line.max(1).ilog10() + 1).max(3) as usize;
    for (offset, line) in test.source.lines().enumerate() {
        lines.push(source_line(test.start_line + offset, gutter, line));
    }
    lines
}

/// The viewed run's result for the test: status, duration and up to three
/// lines of its message; or the running marker.
fn banner(app: &App, index: usize, width: usize) -> Vec<Line<'static>> {
    let session = &app.session;
    let icons = theme::icons(app.tui.icons);
    if session.running_test() == Some(index) {
        return vec![Line::from(vec![Span::styled(
            format!(
                "{} running",
                theme::spinner(session.elapsed(app.clock.now()))
            ),
            theme::accent(),
        )])];
    }
    let Some(status) = session.status_of(index) else {
        return vec![];
    };
    let color = theme::status_color(status);
    let result = session.test_result(index);
    let mut head = vec![Span::styled(
        format!("{} {}", icons.status(status), theme::status_label(status)),
        theme::bold(color),
    )];
    if let Some(elapsed) = result.and_then(|result| result.elapsed) {
        head.push(Span::styled(
            format!("  {:.2}s", elapsed.as_secs_f64()),
            theme::muted(),
        ));
    }
    // Enter opens the viewed run in History; the session's own run has no entry yet.
    let hint: Vec<Span<'static>> = if session.viewed().is_some() {
        vec![
            theme::keycap("Enter"),
            Span::styled(" history", theme::muted()),
        ]
    } else {
        vec![]
    };
    let used: usize = head.iter().map(Span::width).sum();
    let message = result
        .map(|result| result.message.trim())
        .unwrap_or_default();
    let message = if message.is_empty() && result.is_none() {
        "from the console; final once output.xml is read"
    } else {
        message
    };
    let indent = used + 2;
    let mut wrapped = wrap(message, width.saturating_sub(indent).max(10));
    if wrapped.len() > 3 {
        wrapped.truncate(3);
        wrapped[2].push('…');
    }
    let text_style = match status {
        Status::Pass => theme::muted(),
        _ => theme::fg(color),
    };
    let mut lines = vec![];
    for (at, text) in wrapped.into_iter().enumerate() {
        let mut spans = if at == 0 {
            let mut spans = head.clone();
            spans.push(Span::raw("  "));
            spans
        } else {
            vec![Span::raw(" ".repeat(indent))]
        };
        spans.push(Span::styled(text, text_style));
        lines.push(Line::from(spans));
    }
    // The hint sits flush right on the banner's last line, or below it.
    if let Some(last) = lines.last_mut()
        && !hint.is_empty()
    {
        let room = width.saturating_sub(last.width());
        let hint_width: usize = hint.iter().map(Span::width).sum();
        if room > hint_width + 2 {
            last.spans.push(Span::raw(" ".repeat(room - hint_width)));
            last.spans.extend(hint);
        } else {
            let mut spans = vec![Span::raw(" ".repeat(width.saturating_sub(hint_width)))];
            spans.extend(hint);
            lines.push(Line::from(spans));
        }
    }
    lines
}

/// Directory or suite under the cursor: what it holds and which tests failed.
fn group_lines(app: &App) -> Option<Vec<Line<'static>>> {
    let session = &app.session;
    let project = session.project();
    let icons = theme::icons(app.tui.icons);
    let node = app.current_node()?;
    let kind = match node.kind {
        NodeKind::Directory => "Directory",
        _ => "Suite",
    };
    let mut lines = vec![Line::from(vec![
        Span::styled(node.label.clone(), theme::bold(theme::FG)),
        Span::styled(format!("  {}", kind.to_lowercase()), theme::muted()),
    ])];
    if node.kind == NodeKind::Suite
        && let Some(&test) = node.tests.first()
    {
        lines.push(Line::styled(
            project
                .relative(&project.tests[test].path)
                .display()
                .to_string(),
            theme::dim(),
        ));
    }
    let total = node.tests.len();
    let selected = session.selected_in(node);
    let mut about = vec![Span::styled(
        format!("{total} test{}", plural(total)),
        theme::text(),
    )];
    if selected > 0 {
        about.push(Span::styled(
            format!(" · {selected} selected"),
            theme::muted(),
        ));
    }
    lines.push(Line::from(about));
    let failed: Vec<usize> = (node.tests.iter().copied())
        .filter(|&test| session.status_of(test) == Some(Status::Fail))
        .collect();
    if !failed.is_empty() {
        lines.push(Line::raw(""));
        lines.push(Line::styled("Failed in the viewed run", theme::muted()));
        for &test in failed.iter().take(8) {
            lines.push(Line::from(vec![
                Span::styled(format!("{} ", icons.fail), theme::fg(theme::FAIL)),
                Span::styled(project.tests[test].name.clone(), theme::text()),
            ]));
        }
        if failed.len() > 8 {
            lines.push(Line::styled(
                format!("… {} more", failed.len() - 8),
                theme::dim(),
            ));
        }
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(vec![
        theme::keycap("t"),
        Span::styled(
            format!(" run this {}   ", kind.to_lowercase()),
            theme::muted(),
        ),
        theme::keycap("Space"),
        Span::styled(" select   ", theme::muted()),
        theme::keycap("l"),
        Span::styled(" expand", theme::muted()),
    ]));
    if !project.warnings.is_empty() {
        lines.push(Line::raw(""));
        lines.push(Line::styled(
            format!("{} Discovery notes", icons.warning),
            theme::muted(),
        ));
        for warning in &project.warnings {
            lines.push(Line::styled(format!("  {warning}"), theme::dim()));
        }
    }
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlighting_preserves_unicode_source() {
        for source in [
            "    Log    ${value}    héllo",
            "    [Tags]    smoke",
            "# comment",
            "*** Test Cases ***",
            "    😀",
        ] {
            let line = source_line(7, 3, source);
            let text: String = line.spans[1..].iter().map(|s| s.content.as_ref()).collect();
            assert_eq!(text, source);
            assert_eq!(line.spans[0].content, "  7  ");
        }
    }

    #[test]
    fn banners_wrap_at_spaces_within_the_width() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("a\nb", 10), ["a", "b"]);
        assert_eq!(wrap("unbreakable", 4), ["unbreakable"]);
    }
}
