//! The explorer's rows (design §1–§3).
//!
//! Phase 2b: the tree agent owns this file. Contract:
//! - `render(frame, app, area)` draws inside the explorer frame that
//!   `chrome::explorer` owns: `area` is the frame's inner area (no padding;
//!   column 0 is the row gutter, where the unfocused cursor bar goes). The
//!   frame's title, selection count, scope and filters are not drawn here.
//! - Keep `app.tree_offset` so the cursor row is visible; draw only the
//!   visible rows; never read files.
//! - Columns: 0 gutter · 1 selection `●` (only on selected rows) · 2 running
//!   marker `▐` · 3 status glyph (aligned at every depth) · guides, chevron,
//!   label · right-aligned badge (group `done/total` or size, test duration).
//! - `chrome::scrollbar(frame, area, …)` draws on the frame's right border.
//! - Empty state through `chrome::empty`.
use super::{chrome, theme, theme::Icons};
use crate::app::App;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use robotrun_core::{
    execution::results::Status,
    model::normalize,
    tree::{Node, NodeKind},
};
use std::ops::Range;

pub fn render(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let focused = !app.detail_focus;
    let rows = app.session.tree().visible().len();
    let height = usize::from(area.height);
    if height == 0 || area.width == 0 {
        return;
    }
    if rows == 0 {
        chrome::empty(
            frame,
            area,
            "No tests match the filters",
            Some(("f", "edit filters")),
        );
        return;
    }
    if app.cursor < app.tree_offset {
        app.tree_offset = app.cursor;
    }
    if app.cursor >= app.tree_offset.saturating_add(height) {
        app.tree_offset = app.cursor + 1 - height;
    }
    app.tree_offset = app.tree_offset.min(rows.saturating_sub(height));
    let app = &*app;
    let session = &app.session;
    let tree = session.tree();
    let context = RowContext {
        icons: theme::icons(app.tui.icons),
        statuses: statuses(app),
        running: session.running_test(),
        spinner: theme::spinner(session.elapsed(app.clock.now())),
        search: normalize(&session.filter().search),
        durations: app.tui.show_durations,
    };
    let width = usize::from(area.width);
    let mut lines = Vec::with_capacity(height);
    for row in app.tree_offset..(app.tree_offset + height).min(rows) {
        let node = &tree.nodes()[tree.visible()[row]];
        let built = tree_row(app, node, tree.rails()[row], &context);
        let flash = (node.kind == NodeKind::Test)
            .then(|| app.flash(&session.project().tests[node.tests[0]].id))
            .flatten();
        let cursor = (row == app.cursor).then_some(focused);
        lines.push(theme::row(
            fit_row(built, width),
            width,
            cursor,
            theme::flash_band(flash),
        ));
    }
    frame.render_widget(Paragraph::new(lines), area);
    chrome::scrollbar(frame, area, app.tree_offset, height, rows, focused);
}

/// Status of every test for this frame: one lookup per test, not per row.
fn statuses(app: &App) -> Vec<Option<Status>> {
    let session = &app.session;
    (0..session.project().tests.len())
        .map(|i| session.status_of(i))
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
    durations: bool,
}

fn tree_row<'a>(app: &'a App, node: &'a Node, rails: u128, context: &RowContext) -> Row<'a> {
    let session = &app.session;
    let icons = context.icons;
    let selected = session.selected_in(node);
    let mark = if selected == 0 {
        Span::raw(" ")
    } else if selected == node.tests.len() {
        Span::styled(icons.selected, theme::accent())
    } else {
        // Part of the group is selected.
        Span::styled(icons.selected, theme::muted())
    };
    let running = context
        .running
        .is_some_and(|test| node.tests.contains(&test));
    let run = session.run();
    let mut left = vec![
        Span::raw(" "),
        mark,
        if running && node.kind == NodeKind::Test {
            Span::styled(icons.running, theme::accent())
        } else {
            Span::raw(" ")
        },
    ];
    let (glyph, glyph_style) = status_glyph(node, context, running, app);
    left.push(Span::styled(glyph, glyph_style));
    left.push(Span::raw(" "));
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
    let label = &node.label;
    let mut badge = vec![];
    let (code_style, title_style, found) = match node.kind {
        NodeKind::Test => {
            let test = node.tests[0];
            let status = context.statuses[test];
            // A result colors the whole test (code and name) the same way for
            // every status, so passes and skips read as clearly as failures.
            let (code, title) = match status {
                _ if running => (theme::text(), theme::bold(theme::FG)),
                Some(status) => {
                    let style = theme::fg(theme::status_color(status));
                    (style, style)
                }
                None => (theme::muted(), theme::text()),
            };
            if context.durations
                && let Some(elapsed) = session.test_result(test).and_then(|result| result.elapsed)
            {
                badge.push(Span::styled(
                    format!("{:.2}s", elapsed.as_secs_f64()),
                    theme::dim(),
                ));
            }
            (code, title, find_folded(label, &context.search))
        }
        kind => {
            let open = session.tree().expanded().contains(&node.key);
            left.push(Span::styled(
                if open {
                    icons.expanded
                } else {
                    icons.collapsed
                },
                theme::muted(),
            ));
            left.push(Span::raw(" "));
            let icon = match kind {
                NodeKind::Directory if open => icons.folder_open,
                NodeKind::Directory => icons.folder,
                _ => icons.suite,
            };
            if !icon.is_empty() {
                left.push(Span::styled(icon, theme::muted()));
                left.push(Span::raw(" "));
            }
            badge = group_badge(node, context, run.active());
            (theme::bold(theme::FG), theme::bold(theme::FG), None)
        }
    };
    // The code column: the part repeated from the parent recedes.
    if node.code_column > 0 {
        segment(
            &mut left,
            label,
            0..node.code_shared,
            theme::dim(),
            found.as_ref(),
        );
        segment(
            &mut left,
            label,
            node.code_shared..node.code_end,
            code_style,
            found.as_ref(),
        );
        left.push(Span::raw(" ".repeat(node.code_column - node.code_end + 1)));
    }
    let mut title = vec![];
    segment(
        &mut title,
        label,
        node.title_start..label.len(),
        title_style,
        found.as_ref(),
    );
    // What a run leaves out recedes: tests outside the active plan, and
    // while `r` runs the selection, what is not selected.
    let outside_plan = run.active()
        && node.kind == NodeKind::Test
        && !run
            .planned
            .contains(&session.project().tests[node.tests[0]].id);
    if (session.selection_scoped() && selected == 0) || outside_plan {
        for span in left.iter_mut().skip(1).chain(&mut title).chain(&mut badge) {
            span.style = span.style.add_modifier(Modifier::DIM);
        }
    }
    Row {
        left,
        label: title,
        badge,
    }
}

/// The status column: spinner while running, the status, queued, or idle.
/// A group shows its worst child status.
fn status_glyph(
    node: &Node,
    context: &RowContext,
    running: bool,
    app: &App,
) -> (&'static str, Style) {
    let icons = context.icons;
    if running {
        return (context.spinner, theme::accent());
    }
    let run = app.session.run();
    let mut worst = None;
    let mut queued = false;
    for &test in &node.tests {
        match (context.statuses[test], worst) {
            (Some(Status::Fail), _) => worst = Some(Status::Fail),
            (Some(Status::Skip), None | Some(Status::Pass)) => worst = Some(Status::Skip),
            (Some(Status::Pass), None) => worst = Some(Status::Pass),
            (None, _) if run.active() => {
                queued |= run.planned.contains(&app.session.project().tests[test].id);
            }
            _ => {}
        }
    }
    match worst {
        Some(status) => (
            icons.status(status),
            theme::bold(theme::status_color(status)),
        ),
        None if queued => (icons.queued, theme::muted()),
        None => (icons.idle, theme::dim()),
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
        .fg(theme::accent_color())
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

/// A group's size, or how much of it has a result (`done/total`) once it ran.
fn group_badge(node: &Node, context: &RowContext, active: bool) -> Vec<Span<'static>> {
    let total = node.tests.len();
    let done = (node.tests.iter())
        .filter(|&&test| context.statuses[test].is_some())
        .count();
    if done == 0 && !active {
        return vec![Span::styled(total.to_string(), theme::muted())];
    }
    vec![Span::styled(format!("{done}/{total}"), theme::dim())]
}

/// Lay out `left · label … badge` in `width` cells, eliding the label first.
fn fit_row(row: Row<'_>, width: usize) -> Line<'_> {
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
    Line::from(spans)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{app_for, demo, id_of, select, set_field, set_scope, statuses};
    use ratatui::{Terminal, backend::TestBackend};
    use robotrun_core::{execution::Scope, model::Project, protocol::FilterField};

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

    /// The explorer frame with the tree inside, as the workspace draws it.
    fn draw(app: &mut App, width: u16, height: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| chrome::explorer(frame, app, frame.area()))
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
            .draw(|frame| chrome::explorer(frame, app, frame.area()))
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
        statuses(
            &mut app,
            &[
                ("T01-TC01 Valid Login", Status::Pass),
                ("T01-TC02 Invalid Password", Status::Fail),
                ("T01-TC04 Session Expired", Status::Skip),
            ],
        );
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
            let id = id_of(&app, name);
            select(&mut app, &id);
        }
        set_scope(&mut app, Scope::SelectedMatching);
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
        set_scope(&mut app, Scope::Project);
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
        // Gutter, selection and running columns, then the status at column 3.
        assert!(
            rows[1].starts_with("│   · ▾ ≡ T01 Authentication"),
            "{text}"
        );
        assert!(rows[2].contains("   · ├ T01-TC01 Valid Login"), "{text}");
        assert!(
            rows[5].contains("   · └ T01-TC04 Session Expired"),
            "{text}"
        );
        assert!(rows[6].contains("· ▾ ≡ T02 Data Validation"), "{text}");
        assert!(
            rows[1].trim_end_matches(['│', '┃', ' ']).ends_with('4'),
            "group size badge"
        );
        // No checkbox column: only selected rows carry a mark.
        assert!(!text.contains('○') && !text.contains('●'), "{text}");
        let id = id_of(&app, "T01-TC01 Valid Login");
        select(&mut app, &id);
        let rows = draw(&mut app, 60, 16);
        assert!(rows[2].starts_with("│ ● · ├ T01-TC01"), "{}", rows[2]);
    }

    #[test]
    fn long_trees_show_a_scrollbar_and_the_cursor_trail() {
        let mut app = demo();
        app.cursor = 9; // T02-TC03, below the first screen
        let rows = draw(&mut app, 50, 8);
        let text = rows.join("\n");
        // The thumb sits on the right border; the cursor row stays visible.
        assert!(rows.iter().any(|row| row.ends_with('┃')), "{text}");
        assert!(text.contains("T02-TC03"), "{text}");
        assert_eq!(app.tree_offset, 4, "{text}");
    }

    #[test]
    fn search_matches_are_emphasised_in_the_tree() {
        let mut app = demo();
        set_field(&mut app, FilterField::Search, "password");
        let mut terminal = Terminal::new(TestBackend::new(60, 8)).unwrap();
        terminal
            .draw(|frame| chrome::explorer(frame, &mut app, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let row: String = (0..60).map(|x| buffer[(x, 2)].symbol()).collect();
        let at = row.find("Password").unwrap();
        let column = row[..at].chars().count() as u16;
        let cell = &buffer[(column, 2)];
        assert!(cell.modifier.contains(Modifier::UNDERLINED), "{row}");
        assert_eq!(cell.fg, theme::accent_color());
        // The active search is named in the explorer's bottom border.
        let bottom: String = (0..60).map(|x| buffer[(x, 7)].symbol()).collect();
        assert!(bottom.contains("search: password"), "{bottom}");
    }

    #[test]
    fn deep_and_tiny_trees_never_panic() {
        let mut app = app_for(Project::default());
        for (width, height) in [(1, 1), (8, 3), (30, 4)] {
            draw(&mut app, width, height);
        }
        let mut app = demo();
        for (width, height) in [(4, 3), (12, 5), (22, 6), (200, 40)] {
            draw(&mut app, width, height);
        }
    }
}
