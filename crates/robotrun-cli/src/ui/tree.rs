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
//!
//! Group rows summarise every test below them (worst status, `done/total`,
//! selection). Those sums come from [`Aggregates`]: one pass over the nodes,
//! cached between frames until the statuses, the plan, the selection or the
//! project change, so a root over 10 000 tests costs the same as a leaf.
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
    history::Loaded,
    model::normalize,
    session::{RunPhase, Session, Verdict},
    tree::{Node, NodeKind},
};
use std::{
    cell::RefCell,
    ops::Range,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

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
    app.regions.tree = Some(super::mouse::Rows {
        area,
        offset: app.tree_offset,
        total: rows,
    });
    let app = &*app;
    let session = &app.session;
    let tree = session.tree();
    let width = usize::from(area.width);
    let lines = AGGREGATES.with_borrow_mut(|cache| {
        let context = RowContext::new(app, Aggregates::current(cache, session));
        let mut lines = Vec::with_capacity(height);
        for row in app.tree_offset..(app.tree_offset + height).min(rows) {
            let index = tree.visible()[row];
            let node = &tree.nodes()[index];
            let built = tree_row(app, index, node, tree.rails()[row], &context);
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
        lines
    });
    frame.render_widget(Paragraph::new(lines), area);
    chrome::scrollbar(frame, area, app.tree_offset, height, rows, focused);
}

thread_local! {
    /// The explorer's view state: the aggregates of the last frame drawn on
    /// this thread, reused while their [`Stamp`] still matches. The TUI draws
    /// from one thread, and `App` has no room for render caches; unit tests
    /// each run on their own thread.
    static AGGREGATES: RefCell<Option<Aggregates>> = const { RefCell::new(None) };
}

/// What a row knows about the tests at or below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Aggregate {
    /// The worst status: fail, then skip, then pass.
    worst: Option<Status>,
    /// Tests with a status in the viewed run.
    done: u32,
    /// Tests the active run plans that have no status yet.
    queued: u32,
    selected: u32,
    /// One past the node's last descendant in `TestTree::nodes`.
    end: u32,
}
impl Aggregate {
    fn absorb(&mut self, child: Self) {
        if rank(child.worst) > rank(self.worst) {
            self.worst = child.worst;
        }
        self.done += child.done;
        self.queued += child.queued;
        self.selected += child.selected;
    }
}
fn rank(status: Option<Status>) -> u8 {
    match status {
        None => 0,
        Some(Status::Pass) => 1,
        Some(Status::Skip) => 2,
        Some(Status::Fail) => 3,
    }
}

/// Every node's [`Aggregate`] for one state of the session.
struct Aggregates {
    stamp: Stamp,
    nodes: Vec<Aggregate>,
    /// Per project test: its node, `u32::MAX` when it has none.
    node_of: Vec<u32>,
}

/// Everything the aggregates depend on, cheap to read every frame: no
/// allocation beyond two short strings and no per-test lookups. Vectors are
/// compared by address (a replacement is allocated while the old one is still
/// alive, so it gets a new one) and length; results, live statuses and the
/// selection also by a fingerprint of their content, so two sessions drawn
/// one after the other on a thread (unit tests) never share aggregates.
#[derive(Debug, PartialEq)]
struct Stamp {
    root: PathBuf,
    nodes: (usize, usize),
    tests: (usize, usize),
    /// The viewed history entry and the address of its loaded results.
    viewed: Option<(String, usize)>,
    reset: bool,
    active: bool,
    phase: RunPhase,
    started: Option<Instant>,
    /// Address, length and statuses of the session's run results.
    results: (usize, usize, u64),
    /// Count and status sum of the live statuses.
    live: (usize, u64),
    planned: usize,
    /// Size and an order-independent fingerprint of the selected ids.
    selected: (usize, u64),
}
impl Stamp {
    fn of(session: &Session) -> Self {
        let run = session.run();
        let nodes = session.tree().nodes();
        let tests = &session.project().tests;
        let selection = session.selected();
        Self {
            root: session.project().root.clone(),
            nodes: (nodes.as_ptr() as usize, nodes.len()),
            tests: (tests.as_ptr() as usize, tests.len()),
            viewed: session.viewed().map(|entry| {
                let results = match &entry.results {
                    Loaded::Ready(results) => Arc::as_ptr(results) as usize,
                    _ => 0,
                };
                (entry.id.clone(), results)
            }),
            reset: session.results_reset(),
            active: session.viewing_active(),
            phase: run.phase,
            started: run.started,
            results: (
                run.results.as_ptr() as usize,
                run.results.len(),
                (run.results.iter()).fold(0, |sum: u64, result| {
                    sum.wrapping_mul(3)
                        .wrapping_add(u64::from(rank(Some(result.status))))
                }),
            ),
            live: (
                run.live.len(),
                (run.live.values())
                    .map(|&status| u64::from(rank(Some(status))))
                    .sum(),
            ),
            planned: run.planned.len(),
            selected: (
                selection.len(),
                (selection.iter()).fold(0, |sum: u64, id| sum.wrapping_add(fnv(id))),
            ),
        }
    }
}

/// FNV-1a: a fast, stable hash of a short string.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

impl Aggregates {
    /// The cached aggregates, rebuilt first when the session moved on.
    fn current<'c>(cache: &'c mut Option<Self>, session: &Session) -> &'c Self {
        let stamp = Stamp::of(session);
        if cache.as_ref().is_some_and(|cached| cached.stamp != stamp) {
            *cache = None;
        }
        cache.get_or_insert_with(|| Self::build(session, stamp))
    }

    /// One pass over the nodes, which are in pre-order: each test's own
    /// aggregate is folded into its parent, and a group into its parent when
    /// a row at its depth or above closes it.
    fn build(session: &Session, stamp: Stamp) -> Self {
        let nodes = session.tree().nodes();
        let tests = &session.project().tests;
        let planned = &session.run().planned;
        let selection = session.selected();
        let mut aggregates = vec![Aggregate::default(); nodes.len()];
        let mut node_of = vec![u32::MAX; tests.len()];
        let close =
            |aggregates: &mut [Aggregate], group: usize, end: usize, parent: Option<usize>| {
                aggregates[group].end = end as u32;
                if let Some(parent) = parent {
                    let child = aggregates[group];
                    aggregates[parent].absorb(child);
                }
            };
        let mut open: Vec<usize> = vec![];
        for (index, node) in nodes.iter().enumerate() {
            while let Some(&group) = open.last()
                && nodes[group].depth >= node.depth
            {
                open.pop();
                close(&mut aggregates, group, index, open.last().copied());
            }
            if node.kind != NodeKind::Test {
                open.push(index);
                continue;
            }
            let Some(&test) = node.tests.first() else {
                continue;
            };
            let id = &tests[test].id;
            let status = session.status_of(test);
            aggregates[index] = Aggregate {
                worst: status,
                done: u32::from(status.is_some()),
                queued: u32::from(stamp.active && status.is_none() && planned.contains(id)),
                selected: u32::from(!selection.is_empty() && selection.contains(id)),
                end: index as u32 + 1,
            };
            node_of[test] = index as u32;
            close(&mut aggregates, index, index + 1, open.last().copied());
        }
        while let Some(group) = open.pop() {
            close(&mut aggregates, group, nodes.len(), open.last().copied());
        }
        Self {
            stamp,
            nodes: aggregates,
            node_of,
        }
    }
}

/// One explorer row: `left` never elides, `label` elides from its end, and
/// `badge` stays flush right.
struct Row<'a> {
    left: Vec<Span<'a>>,
    label: Vec<Span<'a>>,
    badge: Vec<Span<'a>>,
}

/// The status glyph's index in `Row::left`.
const STATUS_COLUMN: usize = 3;

/// Everything a row needs that is the same for every row in the frame.
struct RowContext<'a> {
    icons: &'static Icons,
    aggregates: &'a Aggregates,
    /// The running test's node.
    running: Option<usize>,
    spinner: &'static str,
    /// The name filter, normalized, for highlighting matches.
    search: String,
    durations: bool,
    slow: f64,
    /// The active run is shown: tests without a status are queued or left out.
    active: bool,
    /// A run is shown: tests without a status in it were not part of it.
    viewing: bool,
    /// `r` runs the selection, so what is not selected recedes.
    scoped: bool,
}
impl<'a> RowContext<'a> {
    fn new(app: &App, aggregates: &'a Aggregates) -> Self {
        let session = &app.session;
        let running = session
            .running_test()
            .and_then(|test| aggregates.node_of.get(test))
            .filter(|&&node| node != u32::MAX)
            .map(|&node| node as usize);
        let viewing = match session.viewed() {
            Some(entry) => matches!(entry.results, Loaded::Ready(_)),
            None => session.viewed_verdict() != Verdict::Idle,
        };
        Self {
            icons: theme::icons(app.tui.icons),
            aggregates,
            running,
            spinner: theme::spinner(session.elapsed(app.clock.now())),
            search: normalize(&session.filter().search),
            durations: app.tui.show_durations,
            slow: app.tui.slow_test_secs,
            active: aggregates.stamp.active,
            viewing,
            scoped: session.selection_scoped(),
        }
    }
}

fn tree_row<'a>(
    app: &'a App,
    index: usize,
    node: &'a Node,
    rails: u128,
    context: &RowContext,
) -> Row<'a> {
    let session = &app.session;
    let icons = context.icons;
    let aggregate = context.aggregates.nodes[index];
    let total = node.tests.len();
    let mark = match aggregate.selected as usize {
        0 => Span::raw(" "),
        selected if selected >= total => Span::styled(icons.selected, theme::accent()),
        _ => Span::styled(icons.partial, theme::muted()),
    };
    let running = context
        .running
        .is_some_and(|test| test == index || (index < test && test < aggregate.end as usize));
    let mut left = vec![
        Span::raw(" "),
        mark,
        if running && node.kind == NodeKind::Test {
            Span::styled(icons.running, theme::accent())
        } else {
            Span::raw(" ")
        },
    ];
    let (glyph, glyph_style) = status_glyph(&aggregate, running, context);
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
            // A result colors the whole test (code and name) the same way for
            // every status, so passes and skips read as clearly as failures.
            let (code, title) = match aggregate.worst {
                _ if running => (theme::text(), theme::accent()),
                Some(status) => {
                    let style = theme::fg(theme::status_color(status));
                    (style, style)
                }
                None => (theme::muted(), theme::text()),
            };
            if context.durations
                && aggregate.worst.is_some()
                && let Some(elapsed) = session.test_result(test).and_then(|result| result.elapsed)
            {
                let slow = elapsed.as_secs_f64() >= context.slow;
                badge.push(Span::styled(
                    duration(elapsed),
                    if slow {
                        theme::fg(theme::KEY)
                    } else {
                        theme::info().add_modifier(Modifier::DIM)
                    },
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
            // Directories are blue, suites (files) aqua, as a file manager.
            let hue = match kind {
                NodeKind::Directory => theme::BLUE,
                _ => theme::INFO,
            };
            if !icon.is_empty() {
                left.push(Span::styled(icon, theme::fg(hue)));
                left.push(Span::raw(" "));
            }
            badge = group_badge(&aggregate, total, context.active);
            // A failed group reads red from afar; others keep their hue.
            let style = match aggregate.worst {
                Some(Status::Fail) if !running => theme::bold(theme::FAIL),
                _ if kind == NodeKind::Directory => theme::bold(theme::BLUE),
                _ => theme::bold(theme::FG),
            };
            (style, style, None)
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
    // What the shown run left out recedes (outside the active plan, or not
    // run in the viewed run), and while `r` runs the selection, what is not
    // selected. The status glyph keeps its color.
    let left_out = context.viewing && !running && aggregate.done == 0 && aggregate.queued == 0;
    if left_out || (context.scoped && aggregate.selected == 0) {
        let faded = (left.iter_mut().enumerate())
            .filter(|(column, _)| *column != 0 && *column != STATUS_COLUMN)
            .map(|(_, span)| span)
            .chain(&mut title)
            .chain(&mut badge);
        for span in faded {
            span.style = span.style.add_modifier(Modifier::DIM);
        }
    }
    Row {
        left,
        label: title,
        badge,
    }
}

/// The status column: the spinner while the row is (or holds) the running
/// test, else the worst status, queued, or idle.
fn status_glyph(
    aggregate: &Aggregate,
    running: bool,
    context: &RowContext,
) -> (&'static str, Style) {
    let icons = context.icons;
    if running {
        return (context.spinner, theme::accent());
    }
    match aggregate.worst {
        Some(status) => (
            icons.status(status),
            theme::bold(theme::status_color(status)),
        ),
        None if aggregate.queued > 0 => (icons.queued, theme::muted()),
        None => (icons.idle, theme::dim()),
    }
}

/// A test's duration in at most five cells below 100 hours: `0.42s`,
/// `12.3s`, `1m03s`, `1h02m`. Each step rounds to its own precision.
fn duration(elapsed: Duration) -> String {
    let millis = elapsed.as_millis();
    let hundredths = (millis + 5) / 10;
    if hundredths < 1_000 {
        return format!("{}.{:02}s", hundredths / 100, hundredths % 100);
    }
    let tenths = (millis + 50) / 100;
    if tenths < 600 {
        return format!("{}.{}s", tenths / 10, tenths % 10);
    }
    let seconds = (millis + 500) / 1_000;
    if seconds < 3_600 {
        return format!("{}m{:02}s", seconds / 60, seconds % 60);
    }
    let minutes = (millis + 30_000) / 60_000;
    format!("{}h{:02}m", minutes / 60, minutes % 60)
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

/// A group's size, or how much of it has a result (`done/total`) once it
/// ran or while the active run is shown.
fn group_badge(aggregate: &Aggregate, total: usize, active: bool) -> Vec<Span<'static>> {
    let done = aggregate.done;
    if done == 0 && !active {
        return vec![Span::styled(total.to_string(), theme::muted())];
    }
    vec![Span::styled(format!("{done}/{total}"), theme::info())]
}

/// The fewest label cells a badge may leave; below that the badge goes.
const MIN_LABEL: usize = 6;

/// Lay out `left · label … badge` in `width` cells, eliding the label first
/// and dropping the badge when the label would keep less than `MIN_LABEL`.
fn fit_row(row: Row<'_>, width: usize) -> Line<'_> {
    let cells = |spans: &[Span<'_>]| spans.iter().map(Span::width).sum::<usize>();
    let left = cells(&row.left);
    let full = cells(&row.label);
    let mut badge_spans = row.badge;
    let mut badge = cells(&badge_spans);
    if badge > 0 && left + full.min(MIN_LABEL) + 1 + badge + 1 > width {
        badge_spans.clear();
        badge = 0;
    }
    let room = width.saturating_sub(left + badge + usize::from(badge > 0) + 1);
    let mut label = row.label;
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
    let shown = cells(&label);
    let gap = width.saturating_sub(left + shown + badge + 1);
    let mut spans = row.left;
    spans.extend(label);
    if badge > 0 {
        spans.push(Span::raw(" ".repeat(gap)));
        spans.extend(badge_spans);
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

    // ---- v2 rows: statuses, aggregates, durations, marks ----

    use crate::testing::{
        NAMES, SUITE_HEADER, console, disk, finish, result, results, small, start,
    };
    use ratatui::{buffer::Buffer, style::Color};

    /// The status column in a drawn frame: border, gutter, mark, marker, status.
    const STATUS_X: u16 = 4;
    const MARK_X: u16 = 2;
    const MARKER_X: u16 = 3;

    fn frame(app: &mut App, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| chrome::explorer(frame, app, frame.area()))
            .unwrap();
        terminal.backend().buffer().clone()
    }
    fn line(buffer: &Buffer, y: u16) -> String {
        (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect()
    }
    /// The frame row (y) of the tree row labelled `label`.
    fn y_of(buffer: &Buffer, label: &str) -> u16 {
        (0..buffer.area.height)
            .find(|&y| line(buffer, y).contains(label))
            .unwrap_or_else(|| panic!("{label} not drawn"))
    }
    /// The status cell of the row labelled `label`.
    fn status(buffer: &Buffer, label: &str) -> (String, Color, Modifier) {
        let cell = &buffer[(STATUS_X, y_of(buffer, label))];
        (cell.symbol().to_owned(), cell.fg, cell.modifier)
    }
    /// Style of the first cell of `word` in its row.
    fn style_of(buffer: &Buffer, word: &str) -> (Color, Modifier) {
        let y = y_of(buffer, word);
        let row = line(buffer, y);
        let x = row[..row.find(word).unwrap()].chars().count() as u16;
        (buffer[(x, y)].fg, buffer[(x, y)].modifier)
    }
    fn timed(
        name: &str,
        status: Status,
        millis: u64,
    ) -> robotrun_core::execution::results::TestResult {
        robotrun_core::execution::results::TestResult {
            elapsed: Some(Duration::from_millis(millis)),
            ..result(&format!("Project.Suite.{name}"), status)
        }
    }
    /// A finished run of the small project's suite with these results.
    fn ran(app: &mut App, tests: Vec<robotrun_core::execution::results::TestResult>) {
        start(app, "sub/");
        console(app, false, &SUITE_HEADER);
        finish(app, results(tests));
        app.flashes.clear();
    }
    fn is_spinner(glyph: &str) -> bool {
        glyph
            .chars()
            .all(|c| ('\u{2800}'..='\u{28ff}').contains(&c))
    }

    #[test]
    fn every_status_kind_has_its_glyph_in_the_status_column() {
        let (_directory, mut app) = small();
        app.detail_focus = true;
        let buffer = frame(&mut app, 50, 8);
        for label in ["sub/", "Suite", "Test 0", "Test 2"] {
            let (glyph, color, modifier) = status(&buffer, label);
            assert_eq!(glyph, "·", "{label} idle");
            assert_eq!(color, theme::MUTED);
            assert!(modifier.contains(Modifier::DIM));
        }
        assert!(
            !style_of(&buffer, "Test 2").1.contains(Modifier::DIM),
            "idle names do not fade"
        );

        // Running: Test 0 passed, Test 1 runs, Test 2 waits.
        start(&mut app, "sub/");
        console(&mut app, false, &SUITE_HEADER);
        console(&mut app, false, &["Test 0                     | PASS |"]);
        app.flashes.clear();
        let buffer = frame(&mut app, 50, 8);
        assert_eq!(status(&buffer, "Test 0").0, "✓");
        assert_eq!(status(&buffer, "Test 0").1, theme::PASS);
        assert!(is_spinner(&status(&buffer, "Test 1").0));
        let running = y_of(&buffer, "Test 1");
        assert_eq!(buffer[(MARKER_X, running)].symbol(), "▐", "running marker");
        assert_eq!(buffer[(MARKER_X, y_of(&buffer, "Test 0"))].symbol(), " ");
        assert_eq!(status(&buffer, "Test 2").0, "◌", "queued");
        assert_eq!(status(&buffer, "Test 2").1, theme::MUTED);
        // Groups with the running test spin and count what is done.
        for group in ["sub/", "Suite"] {
            assert!(is_spinner(&status(&buffer, group).0), "{group}");
            assert_eq!(buffer[(MARKER_X, y_of(&buffer, group))].symbol(), " ");
            assert!(line(&buffer, y_of(&buffer, group)).contains("1/3"));
        }

        // Finished: one of each.
        finish(
            &mut app,
            results(vec![
                result("Project.Suite.Test 0", Status::Pass),
                result("Project.Suite.Test 1", Status::Fail),
                result("Project.Suite.Test 2", Status::Skip),
            ]),
        );
        app.flashes.clear();
        let buffer = frame(&mut app, 50, 8);
        for (label, glyph, color) in [
            ("Test 0", "✓", theme::PASS),
            ("Test 1", "✗", theme::FAIL),
            ("Test 2", "↷", theme::SKIP),
            ("Suite", "✗", theme::FAIL),
        ] {
            let (shown, fg, modifier) = status(&buffer, label);
            assert_eq!((shown.as_str(), fg), (glyph, color), "{label}");
            assert!(modifier.contains(Modifier::BOLD), "{label}");
        }
        assert!(!line(&buffer, y_of(&buffer, "Test 1")).contains('▐'));
    }

    #[test]
    fn tests_left_out_of_the_viewed_run_fade_but_keep_their_column() {
        let (_directory, mut app) = small();
        app.detail_focus = true;
        // Only Test 0 runs; the rest of the suite is outside the plan.
        start(&mut app, "Test 0");
        console(&mut app, false, &SUITE_HEADER);
        let buffer = frame(&mut app, 50, 8);
        assert!(is_spinner(&status(&buffer, "Test 0").0));
        for label in ["Test 1", "Test 2"] {
            let (glyph, _, modifier) = status(&buffer, label);
            assert_eq!(glyph, "·", "{label} is not queued");
            assert!(modifier.contains(Modifier::DIM));
            assert!(
                style_of(&buffer, label).1.contains(Modifier::DIM),
                "{label}"
            );
        }
        finish(
            &mut app,
            results(vec![result("Project.Suite.Test 0", Status::Pass)]),
        );
        app.flashes.clear();
        let buffer = frame(&mut app, 50, 8);
        assert_eq!(status(&buffer, "Test 0").0, "✓");
        assert!(!style_of(&buffer, "Test 0").1.contains(Modifier::DIM));
        for label in ["Test 1", "Test 2"] {
            assert_eq!(status(&buffer, label).0, "·");
            assert!(
                style_of(&buffer, label).1.contains(Modifier::DIM),
                "{label}"
            );
        }
        assert!(line(&buffer, y_of(&buffer, "Suite")).contains("1/3"));
    }

    #[test]
    fn groups_aggregate_the_worst_status() {
        let (_directory, mut app) = small();
        app.detail_focus = true;
        for (tests, glyph, color, done) in [
            (
                vec![("Test 0", Status::Pass), ("Test 1", Status::Pass)],
                "✓",
                theme::PASS,
                "2/3",
            ),
            (
                vec![("Test 0", Status::Pass), ("Test 2", Status::Skip)],
                "↷",
                theme::SKIP,
                "2/3",
            ),
            (
                vec![
                    ("Test 0", Status::Skip),
                    ("Test 1", Status::Fail),
                    ("Test 2", Status::Pass),
                ],
                "✗",
                theme::FAIL,
                "3/3",
            ),
        ] {
            statuses(&mut app, &tests);
            let buffer = frame(&mut app, 50, 8);
            for group in ["sub/", "Suite"] {
                let (shown, fg, _) = status(&buffer, group);
                assert_eq!((shown.as_str(), fg), (glyph, color), "{group} {tests:?}");
                assert!(line(&buffer, y_of(&buffer, group)).contains(done));
            }
            // Only a failed group's name turns red.
            let red = style_of(&buffer, "Suite").0 == theme::FAIL;
            assert_eq!(red, glyph == "✗", "{tests:?}");
        }
        // Before any run a group shows its size.
        let (_directory, mut app) = small();
        let buffer = frame(&mut app, 50, 8);
        let suite = line(&buffer, y_of(&buffer, "Suite"));
        assert!(
            suite.trim_end_matches(['│', ' ']).ends_with(" 3"),
            "{suite}"
        );
    }

    #[test]
    fn durations_are_compact() {
        let ms = |millis| duration(Duration::from_millis(millis));
        for (millis, text) in [
            (0, "0.00s"),
            (4, "0.00s"),
            (5, "0.01s"),
            (420, "0.42s"),
            (9_994, "9.99s"),
            (9_996, "10.0s"),
            (12_340, "12.3s"),
            (59_960, "1m00s"),
            (63_000, "1m03s"),
            (3_599_400, "59m59s"),
            (3_599_600, "1h00m"),
            (3_720_000, "1h02m"),
            (36_000_000, "10h00m"),
        ] {
            assert_eq!(ms(millis), text, "{millis} ms");
        }
    }

    #[test]
    fn slow_durations_use_the_foreground_and_can_be_hidden() {
        let (_directory, mut app) = small();
        app.detail_focus = true;
        app.tui.slow_test_secs = 1.0;
        ran(
            &mut app,
            vec![
                timed("Test 0", Status::Pass, 420),
                timed("Test 1", Status::Fail, 1_000),
                timed("Test 2", Status::Pass, 63_000),
            ],
        );
        let buffer = frame(&mut app, 50, 8);
        for (label, text, slow) in [
            ("Test 0", "0.42s", false),
            ("Test 1", "1.00s", true),
            ("Test 2", "1m03s", true),
        ] {
            let row = line(&buffer, y_of(&buffer, label));
            assert!(row.trim_end_matches(['│', ' ']).ends_with(text), "{row}");
            let (fg, modifier) = style_of(&buffer, text);
            if slow {
                assert_eq!(fg, theme::KEY, "{label}");
                assert!(!modifier.contains(Modifier::DIM), "{label}");
            } else {
                assert_eq!(fg, theme::INFO, "{label}");
                assert!(modifier.contains(Modifier::DIM), "{label}");
            }
        }
        app.tui.show_durations = false;
        let buffer = frame(&mut app, 50, 8);
        for label in NAMES {
            let row = line(&buffer, y_of(&buffer, label));
            assert!(!row.contains("s "), "{row}");
        }
    }

    #[test]
    fn selection_marks_none_partial_and_full() {
        let (_directory, mut app) = small();
        app.detail_focus = true;
        let marks = |app: &mut App| {
            let buffer = frame(app, 50, 8);
            ["sub/", "Suite", "Test 0", "Test 1"].map(|label| {
                let cell = &buffer[(MARK_X, y_of(&buffer, label))];
                (cell.symbol().to_owned(), cell.fg)
            })
        };
        assert!(marks(&mut app).iter().all(|(mark, _)| mark == " "));
        select(&mut app, "id0");
        let [dir, suite, test0, test1] = marks(&mut app);
        assert_eq!(test0, ("●".to_owned(), theme::accent_color()));
        assert_eq!(test1.0, " ");
        for (group, color) in [dir, suite] {
            assert_eq!(group, "◐", "partly selected");
            assert_eq!(color, theme::MUTED);
        }
        select(&mut app, "id1");
        select(&mut app, "id2");
        assert!(marks(&mut app).iter().all(|(mark, _)| mark == "●"));
        assert_eq!(
            theme::icons(robotrun_core::config::IconStyle::Unicode).partial,
            "◐"
        );
    }

    #[test]
    fn narrow_rows_truncate_the_name_before_the_duration() {
        let (_directory, mut app) = disk(&[(
            "suite.robot",
            "*** Test Cases ***\nA Remarkably Long Test Name That Never Ends\n    No Operation\n",
        )]);
        app.detail_focus = true;
        let label = "A Remarkably Long Test Name That Never Ends";
        start(&mut app, label);
        let long = app.session.project().tests[0].suite_name.clone();
        finish(
            &mut app,
            results(vec![robotrun_core::execution::results::TestResult {
                elapsed: Some(Duration::from_millis(12_340)),
                ..result(&format!("{long}.{label}"), Status::Pass)
            }]),
        );
        app.flashes.clear();
        for width in [24, 32, 40] {
            let buffer = frame(&mut app, width, 6);
            let row = line(&buffer, 2);
            let inner = row.trim_end_matches('│');
            assert!(row.contains('…'), "{width}: {row}");
            assert!(inner.trim_end().ends_with("12.3s"), "{width}: {row}");
            // The name stops before the badge with at least one blank cell.
            let ellipsis = inner.find('…').unwrap();
            assert!(inner[ellipsis..].starts_with("… "), "{width}: {row}");
        }
        // Too narrow for both: the name keeps the room and the badge goes.
        for width in [14, 20] {
            let buffer = frame(&mut app, width, 6);
            let row = line(&buffer, 2);
            assert!(!row.contains("12.3s") && row.contains("A R"), "{row}");
            assert!(row.contains('…'), "{row}");
        }
    }

    #[test]
    fn nerd_icons_keep_the_columns() {
        let (_directory, mut app) = small();
        app.detail_focus = true;
        app.tui.icons = robotrun_core::config::IconStyle::Nerd;
        let icons = theme::icons(robotrun_core::config::IconStyle::Nerd);
        statuses(
            &mut app,
            &[("Test 0", Status::Pass), ("Test 1", Status::Fail)],
        );
        select(&mut app, "id0");
        let buffer = frame(&mut app, 50, 8);
        assert_eq!(status(&buffer, "Test 0").0, icons.pass);
        assert_eq!(status(&buffer, "Test 1").0, icons.fail);
        assert_eq!(status(&buffer, "Test 2").0, icons.idle);
        assert_eq!(status(&buffer, "Suite").0, icons.fail);
        let dir = line(&buffer, y_of(&buffer, "sub/"));
        assert!(dir.contains(icons.folder_open) && dir.contains(icons.expanded));
        assert!(line(&buffer, y_of(&buffer, "Suite")).contains(icons.suite));
        let suite = y_of(&buffer, "Suite");
        assert_eq!(buffer[(MARK_X, suite)].symbol(), icons.partial);
        assert_eq!(
            buffer[(MARK_X, y_of(&buffer, "Test 0"))].symbol(),
            icons.selected
        );
    }

    #[test]
    fn the_cursor_row_is_a_band_or_a_gutter_bar() {
        let (_directory, mut app) = small();
        app.cursor = 3; // Test 1
        let buffer = frame(&mut app, 40, 8);
        let y = y_of(&buffer, "Test 1");
        for x in 1..39 {
            assert!(
                buffer[(x, y)].modifier.contains(Modifier::REVERSED),
                "focused band at {x}"
            );
        }
        assert!(
            !buffer[(1, y_of(&buffer, "Test 0"))]
                .modifier
                .contains(Modifier::REVERSED)
        );
        app.detail_focus = true;
        let buffer = frame(&mut app, 40, 8);
        let y = y_of(&buffer, "Test 1");
        assert_eq!(buffer[(1, y)].symbol(), theme::CURSOR_BAR);
        assert!(!buffer[(10, y)].modifier.contains(Modifier::REVERSED));
        assert_eq!(buffer[(1, y_of(&buffer, "Test 0"))].symbol(), " ");
    }

    #[test]
    fn aggregates_are_reused_until_a_status_changes() {
        let (_directory, mut app) = small();
        let cached = || AGGREGATES.with_borrow(|cache| cache.as_ref().map(|c| c.nodes.as_ptr()));
        frame(&mut app, 40, 8);
        let first = cached();
        assert!(first.is_some());
        app.cursor = 2;
        frame(&mut app, 40, 8);
        assert_eq!(cached(), first, "moving the cursor reuses the aggregates");
        statuses(&mut app, &[("Test 0", Status::Fail)]);
        let buffer = frame(&mut app, 40, 8);
        assert_eq!(status(&buffer, "Suite").0, "✗");
        // Same number of results, different statuses: still noticed.
        statuses(&mut app, &[("Test 0", Status::Pass)]);
        let buffer = frame(&mut app, 40, 8);
        assert_eq!(status(&buffer, "Suite").0, "✓");
        // Two sessions of the same project, one after the other on this
        // thread, with selections of the same size.
        for (selected, other) in [
            ("T01-TC01 Valid", "T01-TC02 Invalid"),
            ("T01-TC02 Invalid", "T01-TC01 Valid"),
        ] {
            let mut app = crate::testing::families();
            app.detail_focus = true;
            let id = id_of(&app, selected);
            select(&mut app, &id);
            let buffer = frame(&mut app, 40, 10);
            assert_eq!(buffer[(MARK_X, y_of(&buffer, selected))].symbol(), "●");
            assert_eq!(buffer[(MARK_X, y_of(&buffer, other))].symbol(), " ");
        }
    }

    #[test]
    fn a_root_over_ten_thousand_tests_aggregates_in_one_pass() {
        let (_directory, root) = crate::testing::root();
        let names: Vec<String> = (0..10_000).map(|i| format!("Case {i}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut app = app_for(crate::testing::small_project(&root, &names));
        app.detail_focus = true;
        select(&mut app, "id9999");
        statuses(
            &mut app,
            &[("Case 5000", Status::Fail), ("Case 1", Status::Pass)],
        );
        let buffer = frame(&mut app, 60, 6);
        let dir = line(&buffer, y_of(&buffer, "sub/"));
        assert!(dir.contains("2/10000"), "{dir}");
        assert_eq!(status(&buffer, "sub/").0, "✗");
        assert_eq!(buffer[(MARK_X, y_of(&buffer, "sub/"))].symbol(), "◐");
        AGGREGATES.with_borrow(|cache| {
            let aggregates = cache.as_ref().unwrap();
            let root = aggregates.nodes[0];
            assert_eq!(root.end as usize, aggregates.nodes.len());
            assert_eq!((root.done, root.selected), (2, 1));
        });
    }

    #[test]
    fn deep_directories_with_every_option_never_panic() {
        let (_directory, mut app) = disk(&[
            ("a/b/c/d/e/f/g/h/deep.robot", crate::testing::THREE),
            ("a/b/side.robot", crate::testing::THREE),
            ("top.robot", crate::testing::THREE),
        ]);
        statuses(&mut app, &[("One", Status::Fail), ("Two", Status::Skip)]);
        let first = app.session.project().tests[0].id.clone();
        select(&mut app, &first);
        for icons in [
            robotrun_core::config::IconStyle::Unicode,
            robotrun_core::config::IconStyle::Nerd,
        ] {
            app.tui.icons = icons;
            for durations in [true, false] {
                app.tui.show_durations = durations;
                for (width, height) in [(1, 1), (3, 3), (6, 4), (11, 5), (17, 9), (30, 30)] {
                    for cursor in [0, 5, 100] {
                        app.cursor = cursor.min(app.session.tree().visible().len() - 1);
                        frame(&mut app, width, height);
                    }
                }
            }
        }
        // Guides join every depth.
        let buffer = frame(&mut app, 60, 30);
        let deep = line(&buffer, y_of(&buffer, "h/"));
        assert!(deep.contains("│ "), "{deep}");
    }
}
