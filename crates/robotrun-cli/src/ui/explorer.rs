//! The persistent workspace: the explorer card on the left and the tabbed
//! detail card (Source · Output · Results) on the right.
use super::theme::{self, Icons};
use crate::{
    app::{App, Node, NodeKind, Pane, plural},
    execution::results::Status,
    model::{normalize, split_code},
};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
};
use std::ops::Range;

pub fn render(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    if area.width < 78 {
        if app.inspector_focus {
            detail(frame, app, area);
        } else {
            tree(frame, app, area);
        }
    } else {
        let columns = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(42), Constraint::Percentage(58)])
            .split(area);
        tree(frame, app, columns[0]);
        detail(frame, app, columns[1]);
    }
}

pub fn card(focused: bool) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(theme::border_type(focused))
        .border_style(theme::border(focused))
}

/// Tabs live in the card's top border, so switching panes never shifts layout.
/// Run state lives in the header alone, so tabs carry no status badges.
fn tabs(app: &App) -> Line<'static> {
    let focused = app.inspector_focus;
    let mut spans = vec![Span::raw(" ")];
    for pane in Pane::ALL {
        let label = format!("{} {}", pane.key(), pane.label());
        spans.push(match (app.pane == pane, focused) {
            // The active tab is a band only while its card has focus.
            (true, true) => theme::pill(label, theme::accent_color()),
            (true, false) => Span::styled(
                format!(" {label} "),
                theme::bold(theme::FG).add_modifier(Modifier::UNDERLINED),
            ),
            (false, _) => Span::styled(format!(" {label} "), theme::muted()),
        });
        spans.push(Span::raw(" "));
    }
    Line::from(spans)
}

fn detail(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let focused = app.inspector_focus;
    let context = match app.pane {
        Pane::Inspector => String::new(),
        Pane::Execution if app.logs.is_empty() => String::new(),
        Pane::Execution => format!(
            "{} lines · {}{} ",
            app.logs.len(),
            if app.follow_output {
                "following"
            } else {
                "paused"
            },
            super::execution::exit_label(app)
                .map(|exit| format!(" · {exit}"))
                .unwrap_or_default()
        ),
        Pane::Results if app.results.is_empty() => String::new(),
        Pane::Results => format!(
            "{} of {} ",
            app.result_cursor.min(app.results.len() - 1) + 1,
            app.results.len()
        ),
    };
    let mut block = card(focused).title(tabs(app));
    if area.width >= 64 && !context.is_empty() {
        block = block.title(Line::styled(context, theme::muted()).right_aligned());
    }
    if area.width >= 56 {
        block = block.title_bottom(
            Line::from(vec![
                theme::keycap("[ ]"),
                Span::styled(" switch tab ", theme::muted()),
            ])
            .right_aligned(),
        );
    }
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let inner = Rect {
        x: inner.x + 1,
        width: inner.width.saturating_sub(2),
        ..inner
    };
    match app.pane {
        Pane::Inspector => inspector(frame, app, inner),
        Pane::Execution => super::execution::render(frame, app, inner),
        Pane::Results => super::execution::results(frame, app, inner),
    }
}

/// Status of every test for this frame: one lookup per test, not per row.
fn statuses(app: &App) -> Vec<Option<Status>> {
    if app.results.is_empty() && app.live.is_empty() {
        return vec![None; app.project.tests.len()];
    }
    (0..app.project.tests.len())
        .map(|i| app.status_of(i))
        .collect()
}

/// One explorer row: `left` never elides, `label` elides from its end, and
/// `badge` stays flush right.
struct Row<'a> {
    left: Vec<Span<'a>>,
    label: Vec<Span<'a>>,
    badge: Vec<Span<'a>>,
}

/// Everything a row needs that is the same for every row in the frame.
struct RowContext {
    icons: &'static Icons,
    statuses: Vec<Option<Status>>,
    running: Option<usize>,
    spinner: &'static str,
    /// The name filter, normalized, for highlighting matches.
    search: String,
}

fn tree(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let focused = !app.inspector_focus;
    let icons = theme::icons(app.config.icons);
    let total = app.project.tests.len();
    let mut block = card(focused).title(Line::from(vec![
        Span::raw(" "),
        Span::styled("Explorer", theme::title(focused)),
        Span::raw(" "),
    ]));
    if area.width >= 30 {
        let mut count = if app.matching.len() == total {
            vec![
                Span::styled(total.to_string(), theme::subtle()),
                Span::styled(format!(" test{} ", plural(total)), theme::muted()),
            ]
        } else {
            vec![
                Span::styled(app.matching.len().to_string(), theme::bold(theme::YELLOW)),
                Span::styled(format!(" of {total} match "), theme::muted()),
            ]
        };
        if !app.selected.is_empty() && area.width >= 44 {
            count.splice(
                0..0,
                [
                    Span::styled(app.selected.len().to_string(), theme::accent()),
                    Span::styled(" selected · ", theme::muted()),
                ],
            );
        }
        block = block.title(Line::from(count).right_aligned());
    }
    let inner = block.inner(area);
    let height = inner.height as usize;
    let overflow = app.visible.len() > height && height > 0;
    let position = overflow.then(|| format!(" {}/{} ", app.cursor + 1, app.visible.len()));
    if let Some(position) = &position {
        block = block.title_bottom(Line::styled(position.clone(), theme::muted()).right_aligned());
    }
    // Where the cursor sits, even after its parents scroll out of view.
    let room = (area.width as usize)
        .saturating_sub(position.as_ref().map_or(0, |p| p.chars().count()) + 6);
    if let Some(trail) = breadcrumb(app, room) {
        block = block.title_bottom(trail);
    }
    frame.render_widget(block, area);
    if height == 0 {
        return;
    }
    if app.cursor < app.tree_offset {
        app.tree_offset = app.cursor;
    }
    if app.cursor >= app.tree_offset.saturating_add(height) {
        app.tree_offset = app.cursor + 1 - height;
    }
    app.tree_offset = app
        .tree_offset
        .min(app.visible.len().saturating_sub(height));
    if app.visible.is_empty() {
        frame.render_widget(
            Paragraph::new(vec![
                Line::raw(""),
                Line::styled(" No tests match the active filters.", theme::subtle()),
                Line::raw(""),
                Line::from(vec![
                    Span::raw(" "),
                    theme::keycap("f"),
                    Span::styled(" edit filters", theme::muted()),
                ]),
            ])
            .wrap(Wrap { trim: false }),
            inner,
        );
        return;
    }
    let context = RowContext {
        icons,
        statuses: statuses(app),
        running: app.running_test(),
        spinner: theme::spinner(app.elapsed_now()),
        search: normalize(&app.filter.search),
    };
    let width = inner.width as usize;
    let mut lines = Vec::with_capacity(height);
    for row in app.tree_offset..(app.tree_offset + height).min(app.visible.len()) {
        let node = &app.nodes[app.visible[row]];
        let cursor = row == app.cursor;
        let mut built = tree_row(app, node, app.rails[row], &context);
        let flash = (node.kind == NodeKind::Test)
            .then(|| app.flash(&app.project.tests[node.tests[0]].id))
            .flatten();
        // A bright edge marks the cursor even where background colors are unavailable.
        let edge = if cursor && focused {
            Span::styled("▌", theme::fg(theme::accent_color()))
        } else {
            Span::raw(" ")
        };
        built.left.insert(0, edge);
        let line = fit_row(built, width, cursor);
        // The unfocused tree keeps its cursor visible through weight alone.
        lines.push(theme::row(
            line,
            width,
            cursor && focused,
            theme::flash_band(flash),
        ));
    }
    frame.render_widget(Paragraph::new(lines), inner);
    if overflow {
        scrollbar(
            frame,
            area,
            app.tree_offset,
            height,
            app.visible.len(),
            focused,
        );
    }
}

/// A thumb drawn over the card's right border, sized to the visible share.
fn scrollbar(
    frame: &mut Frame<'_>,
    area: Rect,
    offset: usize,
    height: usize,
    total: usize,
    focused: bool,
) {
    let track = area.height.saturating_sub(2) as usize;
    if track == 0 || total <= height {
        return;
    }
    let thumb = (track * height / total).clamp(1, track);
    let start = (offset * (track - thumb) + (total - height) / 2) / (total - height);
    let x = area.right() - 1;
    // The focused border is already heavy, so its thumb is a solid bar.
    let (symbol, style) = if focused {
        ("█", theme::fg(theme::accent_color()))
    } else {
        ("┃", theme::subtle())
    };
    let buffer = frame.buffer_mut();
    for y in start..start + thumb {
        buffer[(x, area.y + 1 + y as u16)]
            .set_symbol(symbol)
            .set_style(style);
    }
}

/// `Parent › Child ›` for the cursor's ancestors, trimmed from the left.
fn breadcrumb(app: &App, room: usize) -> Option<Line<'static>> {
    let node = app.current_node()?;
    if node.depth == 0 || room < 12 {
        return None;
    }
    let mut trail = vec![];
    let mut depth = node.depth;
    for &i in app.visible[..app.cursor].iter().rev() {
        let ancestor = &app.nodes[i];
        if ancestor.depth < depth {
            trail.push(ancestor.label.trim_end_matches('/'));
            depth = ancestor.depth;
            if depth == 0 {
                break;
            }
        }
    }
    trail.reverse();
    let mut text = format!(" {} › ", trail.join(" › "));
    let width = Span::raw(text.as_str()).width();
    if width > room {
        let skip = text.chars().count() - room.saturating_sub(2);
        text = format!(" …{}", text.chars().skip(skip).collect::<String>());
    }
    Some(Line::styled(text, theme::muted()))
}

fn tree_row<'a>(app: &'a App, node: &'a Node, rails: u128, context: &RowContext) -> Row<'a> {
    let icons = context.icons;
    let selected = app.selected_in(node);
    let (check, check_style) = if selected == node.tests.len() {
        (icons.checked, theme::accent())
    } else if selected > 0 {
        (icons.partial, theme::fg(theme::accent_color()))
    } else {
        (icons.unchecked, theme::dim())
    };
    let mut left = vec![Span::styled(check, check_style), Span::raw(" ")];
    // Rails join each row to its parent; roots stand alone.
    let depth = node.depth.min(126);
    for level in 1..depth {
        left.push(Span::styled(
            if rails & (1 << level) != 0 {
                "│ "
            } else {
                "  "
            },
            theme::dim(),
        ));
    }
    if depth > 0 {
        left.push(Span::styled(
            if rails & (1 << depth) != 0 {
                "├ "
            } else {
                "└ "
            },
            theme::dim(),
        ));
    }
    let mut badge = vec![];
    let label = &node.label;
    let (code_style, title_style, mark) = match node.kind {
        NodeKind::Test => {
            let test = node.tests[0];
            let id = &app.project.tests[test].id;
            let status = context.statuses[test];
            let running = context.running == Some(test);
            let (glyph, style) = if running {
                (context.spinner, theme::bold(theme::accent_color()))
            } else if let Some(status) = status {
                (
                    icons.status(status),
                    theme::bold(theme::status_color(status)),
                )
            } else if app.active && app.planned.contains(id) {
                (icons.queued, theme::muted())
            } else {
                (icons.idle, theme::dim())
            };
            left.push(Span::styled(glyph, style));
            left.push(Span::raw(" "));
            // A result colors the whole test (code and name) the same way for
            // every status, so passes and skips read as clearly as failures.
            let (code, title) = match status {
                _ if running => (theme::fg(theme::AQUA), theme::bold(theme::FG)),
                Some(status) => {
                    let style = theme::fg(theme::status_color(status));
                    (style, style)
                }
                None => (theme::fg(theme::AQUA), theme::text()),
            };
            (code, title, find_folded(label, &context.search))
        }
        kind => {
            let open = app.expanded.contains(&node.key);
            left.push(Span::styled(
                if open {
                    icons.expanded
                } else {
                    icons.collapsed
                },
                theme::muted(),
            ));
            left.push(Span::raw(" "));
            let (icon, color) = if kind == NodeKind::Directory {
                (
                    if open {
                        icons.folder_open
                    } else {
                        icons.folder
                    },
                    theme::BLUE,
                )
            } else {
                (icons.suite, theme::AQUA)
            };
            if !icon.is_empty() {
                left.push(Span::styled(icon, theme::fg(color)));
                left.push(Span::raw(" "));
            }
            badge = group_badge(node, context, open);
            let title = if kind == NodeKind::Directory || node.code_end > 0 {
                theme::bold(if kind == NodeKind::Directory {
                    color
                } else {
                    theme::FG
                })
            } else {
                theme::fg(color)
            };
            (theme::bold(color), title, None)
        }
    };
    // The code column: the part repeated from the parent recedes.
    if node.code_column > 0 {
        segment(
            &mut left,
            label,
            0..node.code_shared,
            theme::dim(),
            mark.as_ref(),
        );
        segment(
            &mut left,
            label,
            node.code_shared..node.code_end,
            code_style,
            mark.as_ref(),
        );
        left.push(Span::raw(" ".repeat(node.code_column - node.code_end + 1)));
    }
    let mut title = vec![];
    segment(
        &mut title,
        label,
        node.title_start..label.len(),
        title_style,
        mark.as_ref(),
    );
    // When `r` runs the selection, what it would leave out recedes, so the
    // chosen tests stand out as the run.
    if app.selection_scoped() && selected == 0 {
        for span in left.iter_mut().chain(&mut title).chain(&mut badge) {
            span.style = span.style.add_modifier(Modifier::DIM);
        }
    }
    Row {
        left,
        label: title,
        badge,
    }
}

/// Push `label[range]` styled `style`, emphasising where it overlaps `mark`.
fn segment<'a>(
    spans: &mut Vec<Span<'a>>,
    label: &'a str,
    range: Range<usize>,
    style: Style,
    mark: Option<&Range<usize>>,
) {
    if range.is_empty() {
        return;
    }
    let (from, to) = mark.map_or((range.end, range.end), |m| {
        (
            m.start.clamp(range.start, range.end),
            m.end.clamp(range.start, range.end),
        )
    });
    let marked = style
        .fg(theme::YELLOW)
        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
    for (part, style) in [
        (range.start..from, style),
        (from..to, marked),
        (to..range.end, style),
    ] {
        if !part.is_empty() {
            spans.push(Span::styled(&label[part], style));
        }
    }
}

/// Byte range of the first match of an already-normalized `needle` in
/// `text`, compared the way the name filter compares: case-folded, ignoring
/// whitespace and underscores.
fn find_folded(text: &str, needle: &str) -> Option<Range<usize>> {
    if needle.is_empty() {
        return None;
    }
    let needle: Vec<char> = needle.chars().collect();
    let mut folded = vec![];
    for (at, c) in text.char_indices() {
        if c.is_whitespace() || c == '_' {
            continue;
        }
        let end = at + c.len_utf8();
        for f in normalize(c.encode_utf8(&mut [0; 4])).chars() {
            folded.push((f, at, end));
        }
    }
    let start = folded
        .windows(needle.len())
        .position(|window| window.iter().map(|(c, ..)| *c).eq(needle.iter().copied()))?;
    Some(folded[start].1..folded[start + needle.len() - 1].2)
}

/// Pass, fail and skip counts of the last run, so a collapsed group still
/// shows how it went. An open group's tests show their own statuses, so it
/// shows its size, like a group that never ran.
fn group_badge(node: &Node, context: &RowContext, open: bool) -> Vec<Span<'static>> {
    let icons = context.icons;
    let (mut pass, mut fail, mut skip) = (0, 0, 0);
    for &test in &node.tests {
        match context.statuses[test] {
            Some(Status::Pass) => pass += 1,
            Some(Status::Fail) => fail += 1,
            Some(Status::Skip) => skip += 1,
            None => {}
        }
    }
    let total = node.tests.len();
    let mut spans = vec![];
    if context
        .running
        .is_some_and(|test| node.tests.contains(&test))
    {
        spans.push(Span::styled(
            format!("{} ", context.spinner),
            theme::fg(theme::accent_color()),
        ));
    }
    if open || pass + fail + skip == 0 {
        spans.push(Span::styled(total.to_string(), theme::muted()));
        return spans;
    }
    for (count, glyph, style) in [
        (pass, icons.pass, theme::fg(theme::GREEN)),
        (fail, icons.fail, theme::bold(theme::RED)),
        (skip, icons.skip, theme::fg(theme::YELLOW)),
        (total - pass - fail - skip, icons.idle, theme::muted()),
    ] {
        if count > 0 {
            if spans.last().is_some_and(|s| !s.content.ends_with(' ')) {
                spans.push(Span::raw(" "));
            }
            spans.push(Span::styled(format!("{glyph}{count}"), style));
        }
    }
    spans
}

/// Lay out `left · label … badge` in `width` cells, eliding the label first.
fn fit_row(row: Row<'_>, width: usize, bold: bool) -> Line<'_> {
    let left: usize = row.left.iter().map(Span::width).sum();
    let badge: usize = row.badge.iter().map(Span::width).sum();
    let room = width.saturating_sub(left + badge + usize::from(badge > 0) + 1);
    let mut label = row.label;
    let full: usize = label.iter().map(Span::width).sum();
    if full > room {
        let mut kept = vec![];
        let mut used = 0;
        'spans: for span in label {
            let mut text = String::new();
            for c in span.content.chars() {
                let w = Span::raw(c.to_string()).width();
                if used + w + 1 > room {
                    if !text.is_empty() {
                        kept.push(Span::styled(text, span.style));
                    }
                    break 'spans;
                }
                text.push(c);
                used += w;
            }
            kept.push(Span::styled(text, span.style));
        }
        if room > 0 {
            let style = kept.last().map_or_else(Style::default, |s: &Span| s.style);
            kept.push(Span::styled("…", style));
        }
        label = kept;
    }
    let shown: usize = label.iter().map(Span::width).sum();
    let gap = width.saturating_sub(left + shown + badge + 1);
    let mut spans = row.left;
    spans.extend(label);
    if badge > 0 {
        spans.push(Span::raw(" ".repeat(gap)));
        spans.extend(row.badge);
        spans.push(Span::raw(" "));
    }
    let mut line = Line::from(spans);
    if bold {
        line = line.patch_style(Modifier::BOLD);
    }
    line
}

fn rule(label: &str, width: u16) -> Line<'static> {
    let used = label.chars().count() + 4;
    Line::from(vec![
        Span::styled("── ", theme::dim()),
        Span::styled(label.to_owned(), theme::muted()),
        Span::styled(
            format!(" {}", "─".repeat((width as usize).saturating_sub(used))),
            theme::dim(),
        ),
    ])
}

fn inspector(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let icons = theme::icons(app.config.icons);
    let Some(test) = app.current_test() else {
        group_summary(frame, app, area);
        return;
    };
    let mut lines = vec![
        Line::raw(""),
        heading(&test.name, None, theme::FG),
        Line::from(vec![
            Span::styled(format!("{} ", icons.suite), theme::fg(theme::AQUA)),
            Span::styled(test.suite_name.as_str(), theme::fg(theme::AQUA)),
        ]),
        Line::from(vec![
            Span::styled(format!("{} ", icons.file), theme::muted()),
            Span::styled(
                format!(
                    "{}:{}–{}",
                    app.relative(&test.path).display(),
                    test.start_line,
                    test.end_line
                ),
                theme::muted(),
            ),
        ]),
        Line::raw(""),
    ];
    let index = app
        .project
        .tests
        .iter()
        .position(|t| t.id == test.id)
        .unwrap_or_default();
    if let Some(status) = app.status_of(index) {
        let provisional = !app.result_by_id.contains_key(&test.id);
        let mut spans = vec![
            theme::pill(
                format!("{} {}", icons.status(status), theme::status_label(status)),
                theme::status_color(status),
            ),
            Span::styled(
                if provisional {
                    "  live, from console"
                } else {
                    "  last run"
                },
                theme::muted(),
            ),
        ];
        if !app.active {
            spans.push(Span::raw("   "));
            spans.push(theme::keycap("t"));
            spans.push(Span::styled(" rerun", theme::muted()));
        }
        lines.push(Line::from(spans));
        if let Some(&result) = app.result_by_id.get(&test.id) {
            for line in app.results[result].message.lines() {
                lines.push(Line::styled(
                    format!("  {line}"),
                    theme::fg(theme::status_color(status)),
                ));
            }
        }
        lines.push(Line::raw(""));
    } else if app.running_test() == Some(index) {
        lines.push(Line::from(vec![theme::pill(
            format!("{} RUNNING", theme::spinner(app.elapsed_now())),
            theme::accent_color(),
        )]));
        lines.push(Line::raw(""));
    }
    if !test.documentation.is_empty() {
        for line in test.documentation.lines() {
            lines.push(Line::styled(line, theme::subtle()));
        }
        lines.push(Line::raw(""));
    }
    let mut tags = vec![Span::styled(format!("{:<10}", "Tags"), theme::muted())];
    if test.tags.is_empty() {
        tags.push(Span::styled("none", theme::dim()));
    }
    for tag in &test.tags {
        tags.push(Span::styled(
            format!(" {}{tag} ", icons.tag),
            theme::fg(theme::PURPLE),
        ));
        tags.push(Span::raw(" "));
    }
    lines.push(Line::from(tags));
    for (label, setting) in [
        ("Setup", &test.setup),
        ("Teardown", &test.teardown),
        ("Timeout", &test.timeout),
        ("Template", &test.template),
    ] {
        if let Some(value) = setting {
            lines.push(Line::from(vec![
                Span::styled(format!("{label:<10}"), theme::muted()),
                Span::styled(value.as_str(), theme::text()),
            ]));
        }
    }
    if test.dynamic_metadata {
        lines.push(Line::styled(
            "⚠ Contains unresolved or unsupported static metadata",
            theme::fg(theme::YELLOW),
        ));
    }
    lines.push(Line::raw(""));
    lines.push(rule("Source", area.width));
    let gutter = (test.end_line.max(1).ilog10() + 1).max(3) as usize;
    for (offset, line) in test.source.lines().enumerate() {
        let mut spans = vec![Span::styled(
            format!("{:>gutter$} │ ", test.start_line + offset),
            theme::dim(),
        )];
        spans.extend(highlight(line));
        lines.push(Line::from(spans));
    }
    frame.render_widget(
        Paragraph::new(lines).scroll((app.inspector_scroll.min(u16::MAX as usize) as u16, 0)),
        area,
    );
}

/// Directory or suite under the cursor: what it holds and how it last ran.
fn group_summary(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let icons = theme::icons(app.config.icons);
    let mut lines = vec![Line::raw("")];
    if let Some(node) = app.current_node() {
        let (kind, icon, color) = match node.kind {
            NodeKind::Directory => ("Directory", icons.folder_open, theme::BLUE),
            _ => ("Suite", icons.suite, theme::AQUA),
        };
        lines.push(heading(&node.label, Some(icon), color));
        let mut about = vec![Span::styled(kind, theme::muted())];
        if node.kind == NodeKind::Suite
            && let Some(&test) = node.tests.first()
        {
            about.push(Span::styled(
                format!(
                    "  {} {}",
                    icons.file,
                    app.relative(&app.project.tests[test].path).display()
                ),
                theme::muted(),
            ));
        }
        lines.push(Line::from(about));
        lines.push(Line::raw(""));
        let total = node.tests.len();
        let selected = app.selected_in(node);
        lines.push(Line::from(vec![
            Span::styled(format!("{total}"), theme::bold(theme::FG)),
            Span::styled(format!(" test{}   ", plural(total)), theme::muted()),
            Span::styled(format!("{selected}"), theme::bold(theme::accent_color())),
            Span::styled(" selected", theme::muted()),
        ]));
        let (mut pass, mut fail, mut skip) = (0, 0, 0);
        for &test in &node.tests {
            match app.status_of(test) {
                Some(Status::Pass) => pass += 1,
                Some(Status::Fail) => fail += 1,
                Some(Status::Skip) => skip += 1,
                None => {}
            }
        }
        if pass + fail + skip > 0 {
            lines.push(Line::raw(""));
            lines.push(Line::styled("Last run", theme::muted()));
            lines.push(Line::from(vec![
                Span::styled(
                    format!("{} {pass} passed   ", icons.pass),
                    theme::fg(theme::GREEN),
                ),
                Span::styled(
                    format!("{} {fail} failed   ", icons.fail),
                    theme::fg(theme::RED),
                ),
                Span::styled(
                    format!("{} {skip} skipped", icons.skip),
                    theme::fg(theme::YELLOW),
                ),
            ]));
            for &test in node
                .tests
                .iter()
                .filter(|&&t| app.status_of(t) == Some(Status::Fail))
                .take(8)
            {
                lines.push(Line::from(vec![
                    Span::styled(format!("  {} ", icons.fail), theme::fg(theme::RED)),
                    Span::styled(app.project.tests[test].name.as_str(), theme::text()),
                ]));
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
            theme::keycap("→"),
            Span::styled(" expand", theme::muted()),
        ]));
    } else {
        lines.push(Line::styled(
            "Choose a test to inspect its source",
            theme::accent(),
        ));
        lines.push(Line::raw(""));
        lines.push(Line::styled(
            "Source inspection is static and read-only.",
            theme::muted(),
        ));
    }
    if !app.project.warnings.is_empty() {
        lines.push(Line::raw(""));
        lines.push(Line::styled("⚠ Discovery notes", theme::fg(theme::YELLOW)));
        for warning in &app.project.warnings {
            lines.push(Line::styled(format!("  • {warning}"), theme::muted()));
        }
    }
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((app.inspector_scroll.min(u16::MAX as usize) as u16, 0)),
        area,
    );
}

/// A test or group name; a leading test-case code becomes a badge.
fn heading(name: &str, icon: Option<&'static str>, color: Color) -> Line<'static> {
    let mut spans = vec![];
    if let Some(icon) = icon.filter(|icon| !icon.is_empty()) {
        spans.push(Span::styled(format!("{icon} "), theme::fg(color)));
    }
    let title = match split_code(name) {
        Some((end, start)) => {
            spans.push(theme::pill(&name[..end], theme::AQUA));
            spans.push(Span::raw(" "));
            &name[start..]
        }
        None => name,
    };
    spans.push(Span::styled(title.to_owned(), theme::bold(color)));
    Line::from(spans)
}

/// Deliberately lexical: metadata comes from the source parser, never the highlighter.
fn highlight(source: &str) -> Vec<Span<'_>> {
    let trimmed = source.trim_start();
    if trimmed.starts_with('#') {
        return vec![Span::styled(source, theme::muted())];
    }
    if trimmed.starts_with("***") {
        return vec![Span::styled(source, theme::accent())];
    }
    let mut spans = vec![];
    let mut at = 0;
    let mut first_cell = true;
    while at < source.len() {
        let rest = &source[at..];
        if rest.starts_with('#') && (at == 0 || source.as_bytes()[at - 1].is_ascii_whitespace()) {
            spans.push(Span::styled(rest, theme::muted()));
            break;
        }
        if ["${", "@{", "&{", "%{"]
            .iter()
            .any(|prefix| rest.starts_with(prefix))
            && let Some(end) = rest.find('}')
        {
            spans.push(Span::styled(
                &rest[..=end],
                Style::default().fg(theme::PURPLE),
            ));
            at += end + 1;
            continue;
        }
        if rest.starts_with('[')
            && let Some(end) = rest.find(']')
        {
            spans.push(Span::styled(
                &rest[..=end],
                Style::default().fg(theme::AQUA),
            ));
            at += end + 1;
            first_cell = false;
            continue;
        }
        let ch = rest.chars().next().expect("nonempty source remainder");
        if ch.is_whitespace() {
            let end = rest
                .find(|c: char| !c.is_whitespace())
                .unwrap_or(rest.len());
            spans.push(Span::raw(&rest[..end]));
            at += end;
            continue;
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '$' || c == '@' || c == '&' || c == '%')
            .filter(|&end| end > 0)
            .unwrap_or(ch.len_utf8());
        // A cell uses two spaces or a tab; preserve ordinary spaces within keyword names.
        let end = if first_cell {
            rest.find("  ")
                .into_iter()
                .chain(rest.find('\t'))
                .min()
                .unwrap_or(rest.len())
                .min(rest.find("${").unwrap_or(rest.len()))
        } else {
            end
        };
        let end = end.max(ch.len_utf8());
        spans.push(Span::styled(
            &rest[..end],
            Style::default().fg(if first_cell { theme::BLUE } else { theme::FG }),
        ));
        first_cell = false;
        at += end;
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, model::Project};
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn search_matches_map_back_to_the_original_label() {
        let find = |text, needle: &str| find_folded(text, &normalize(needle)).map(|r| &text[r]);
        assert_eq!(
            find("T01-TC02 Invalid Password", "invalid"),
            Some("Invalid")
        );
        assert_eq!(find("T01-TC02 Invalid Password", "dpass"), Some("d Pass"));
        assert_eq!(find("Straße_Check", "SSEC"), Some("ße_C"));
        assert_eq!(find("T01-TC02", "tc02"), Some("TC02"));
        assert_eq!(find("Valid", "missing"), None);
        assert_eq!(find("Valid", ""), None);
    }

    fn demo() -> App {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo");
        App::new(
            crate::discovery::discover(&root, true).unwrap(),
            Config::default(),
            true,
        )
    }
    fn draw(app: &mut App, width: u16, height: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| tree(frame, app, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
            .collect()
    }

    /// Foreground and modifiers of the first cell of `word` in the tree.
    fn cell_of(app: &mut App, word: &str) -> (ratatui::style::Color, Modifier) {
        let mut terminal = Terminal::new(TestBackend::new(70, 16)).unwrap();
        terminal
            .draw(|frame| tree(frame, app, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        for y in 0..16 {
            let row: String = (0..70).map(|x| buffer[(x, y)].symbol()).collect();
            if let Some(at) = row.find(word) {
                let x = row[..at].chars().count() as u16;
                return (buffer[(x, y)].fg, buffer[(x, y)].modifier);
            }
        }
        panic!("{word} not drawn");
    }

    #[test]
    fn every_result_colors_its_test_name() {
        let mut app = demo();
        for (name, status) in [
            ("T01-TC01 Valid Login", Status::Pass),
            ("T01-TC02 Invalid Password", Status::Fail),
            ("T01-TC04 Session Expired", Status::Skip),
        ] {
            let id = app
                .project
                .tests
                .iter()
                .find(|t| t.name == name)
                .unwrap()
                .id
                .clone();
            app.live.insert(id, status);
        }
        app.cursor = 0;
        for (word, color) in [
            ("Valid Login", theme::GREEN),
            ("Invalid Password", theme::RED),
            ("Session Expired", theme::YELLOW),
        ] {
            assert_eq!(cell_of(&mut app, word).0, color, "{word}");
        }
        assert_ne!(cell_of(&mut app, "Required Fields").0, theme::GREEN);
    }

    #[test]
    fn a_selection_run_dims_what_it_leaves_out() {
        let mut app = demo();
        app.cursor = 0;
        assert!(
            !cell_of(&mut app, "Session Expired")
                .1
                .contains(Modifier::DIM)
        );
        let pair = [
            "T01-TC01 Valid Login",
            "T02-TC02 Email Addresses Are Checked",
        ];
        for name in pair {
            let id = app
                .project
                .tests
                .iter()
                .find(|t| t.name == name)
                .unwrap()
                .id
                .clone();
            app.selected.insert(id);
        }
        app.scope = crate::execution::planner::Scope::SelectedMatching;
        assert!(
            !cell_of(&mut app, "Email Addresses")
                .1
                .contains(Modifier::DIM)
        );
        assert!(
            !cell_of(&mut app, "Data Validation")
                .1
                .contains(Modifier::DIM)
        );
        assert!(
            cell_of(&mut app, "Session Expired")
                .1
                .contains(Modifier::DIM)
        );
        assert!(
            cell_of(&mut app, "System Integration")
                .1
                .contains(Modifier::DIM)
        );
        // Running the whole project ignores the selection, so nothing recedes.
        app.scope = crate::execution::planner::Scope::Project;
        assert!(
            !cell_of(&mut app, "Session Expired")
                .1
                .contains(Modifier::DIM)
        );
    }

    #[test]
    fn demo_families_render_as_a_tree_with_codes() {
        let mut app = demo();
        let rows = draw(&mut app, 60, 16);
        let text = rows.join("\n");
        assert!(rows[1].contains("▾ ≡ T01 Authentication"), "{text}");
        assert!(rows[2].contains("├ · T01-TC01 Valid Login"), "{text}");
        assert!(rows[5].contains("└ · T01-TC04 Session Expired"), "{text}");
        assert!(rows[6].contains("▾ ≡ T02 Data Validation"), "{text}");
        assert!(
            rows[1].trim_end_matches(['│', '┃', ' ']).ends_with('4'),
            "group size badge"
        );
    }

    #[test]
    fn long_trees_show_a_scrollbar_and_the_cursor_trail() {
        let mut app = demo();
        app.cursor = 9; // T02-TC03, below the first screen
        let rows = draw(&mut app, 50, 8);
        let text = rows.join("\n");
        assert!(rows.iter().any(|row| row.ends_with('┃')), "{text}");
        assert!(rows[7].contains("T02 Data Validation ›"), "{text}");
        assert!(rows[7].contains("10/14"), "{text}");
    }

    #[test]
    fn search_matches_are_emphasised_in_the_tree() {
        let mut app = demo();
        app.filter.search = "password".into();
        app.refresh_filter();
        let mut terminal = Terminal::new(TestBackend::new(60, 8)).unwrap();
        terminal
            .draw(|frame| tree(frame, &mut app, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let row: String = (0..60).map(|x| buffer[(x, 2)].symbol()).collect();
        let at = row.find("Password").unwrap();
        let column = row[..at].chars().count() as u16;
        let cell = &buffer[(column, 2)];
        assert!(cell.modifier.contains(Modifier::UNDERLINED), "{row}");
        assert_eq!(cell.fg, theme::YELLOW);
        let title: String = (0..60).map(|x| buffer[(x, 0)].symbol()).collect();
        assert!(title.contains("1 of 11 match"), "{title}");
    }

    #[test]
    fn deep_and_tiny_trees_never_panic() {
        let mut app = App::new(Project::default(), Config::default(), true);
        for (width, height) in [(1, 1), (8, 3), (30, 4)] {
            draw(&mut app, width, height);
        }
        let mut app = demo();
        for (width, height) in [(4, 3), (12, 5), (22, 6), (200, 40)] {
            draw(&mut app, width, height);
        }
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
            let spans = highlight(source);
            assert_eq!(
                spans.iter().map(|s| s.content.as_ref()).collect::<String>(),
                source
            );
        }
    }
}
