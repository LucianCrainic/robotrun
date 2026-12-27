//! The History tab (design §5): the run list over a solid rule, the
//! cursor's run below it; and the merge review and delete confirmation.
//!
//! Phase 2b: the history agent owns this file and `app/history.rs`. Contract:
//! - `render(frame, app, area)` draws inside the detail frame that
//!   `chrome::detail` owns (`area` is its inner area). The frame's tabs and
//!   its `N runs` badge are not drawn here.
//! - `merge_review(frame, app, screen)` is called by `ui::render` while the
//!   open review's plan is `PlanKind::Merge`; `delete_confirm(frame, app,
//!   ids, screen)` while `Session::pending_delete()` is `Some(ids)`. `screen`
//!   is the region to dim and centre the modal in; open it with
//!   `chrome::modal`. The keys of both dialogs are the keymap's (`Review`,
//!   `DeleteConfirm` contexts): `Enter`/`Esc`, `y`/`n`/`Esc` (and `j`/`k`).
//! - Per-run counts in rows are History content (ADR 0002 §7): use
//!   `chrome::counts(.., false)`: zeros are left out as in the header, and
//!   a run without counts shows none (no `✓0` placeholder).
//! - Never read files while drawing: results come from `HistoryEntry::results`
//!   (`Loaded`); the core loads them on `FocusRun`/`ViewRun`.
use super::{chrome, layout::padded, theme};
use crate::app::{App, HistoryFocus, plural};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Padding, Paragraph, Wrap},
};
use robotrun_core::{
    execution::{
        PlanKind,
        results::{Status, TestResult},
    },
    history::{HistoryEntry, Loaded},
    session::Verdict,
};
use std::{collections::HashMap, time::Duration};

/// Lines a test's message keeps in the detail; the log has the rest.
const MESSAGE_LINES: usize = 2;
/// Below this height the detail scrolls its artifact paths with the results
/// instead of keeping them at its bottom.
const PINNED_ARTIFACTS: u16 = 12;
/// The narrowest room the scope of a run is shown in (cut with `…`).
const SCOPE_ROOM: usize = 6;
/// The widest the merge review and the delete confirmation get.
const DIALOG_WIDTH: u16 = 84;

/// An entry's verdict: its sidecar's, else what its results show.
pub fn entry_verdict(entry: &HistoryEntry) -> Verdict {
    if entry.live {
        return Verdict::Running;
    }
    match entry.meta.as_ref().map(|meta| meta.verdict.as_str()) {
        Some("passed") => return Verdict::Passed,
        Some("failed") => return Verdict::Failed,
        Some("cancelled") => return Verdict::Cancelled,
        Some("error") => return Verdict::ExecutionError,
        _ => {}
    }
    match &entry.results {
        _ if entry.broken.is_some() => Verdict::ExecutionError,
        Loaded::Ready(results) if results.failed() > 0 => Verdict::Failed,
        Loaded::Ready(_) => Verdict::Passed,
        Loaded::Failed(_) => Verdict::ExecutionError,
        Loaded::NotLoaded | Loaded::Loading => Verdict::Idle,
    }
}

/// An entry's counts: the sidecar's or the scan's, else its loaded results.
fn entry_counts(entry: &HistoryEntry) -> Option<(usize, usize, usize)> {
    if let Some(counts) = entry.counts.or_else(|| entry.meta.as_ref()?.counts) {
        return Some((counts.passed, counts.failed, counts.skipped));
    }
    match &entry.results {
        Loaded::Ready(results) => Some((results.passed(), results.failed(), results.skipped())),
        _ => None,
    }
}

/// How long a run took: the sidecar's, else its results' top suite.
fn entry_elapsed(entry: &HistoryEntry) -> Option<Duration> {
    let recorded = (entry.meta.as_ref())
        .and_then(|meta| meta.elapsed_ms)
        .map(Duration::from_millis);
    recorded.or(match &entry.results {
        Loaded::Ready(results) => results.elapsed,
        _ => None,
    })
}

/// The environment a run used, by name: `PATH` when it used `robot.command`.
fn entry_environment(entry: &HistoryEntry) -> Option<String> {
    let meta = entry.meta.as_ref()?;
    Some(
        meta.environment
            .as_ref()
            .map_or_else(|| "PATH".to_owned(), |environment| environment.name.clone()),
    )
}

/// `text` split into lines of at most `width` cells at spaces; a word wider
/// than a line keeps a line of its own (the caller cuts it).
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = vec![];
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split(' ') {
            let used = Span::raw(line.as_str()).width();
            if !line.is_empty() && used + 1 + Span::raw(word).width() > width {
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

/// A test message for the detail: wrapped, at most `MESSAGE_LINES` lines,
/// the last one ending in `…` when the message goes on. Blank lines are
/// dropped; the text is otherwise shown as written (rebot's merge notes too).
fn message_lines(message: &str, width: usize) -> Vec<String> {
    let width = width.max(2);
    let mut lines: Vec<String> = wrap(message.trim(), width)
        .into_iter()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let more = lines.len() > MESSAGE_LINES;
    lines.truncate(MESSAGE_LINES);
    for line in &mut lines {
        *line = chrome::truncate(line, width);
    }
    if more
        && let Some(last) = lines.last_mut()
        && !last.ends_with('…')
    {
        let cut = chrome::truncate(last, width.saturating_sub(1));
        *last = format!("{}…", cut.trim_end_matches('…').trim_end());
    }
    lines
}

/// Whole `pieces` laid out in lines of `width` cells; a piece that does not
/// fit starts a new line indented by `indent` columns.
fn flow(pieces: Vec<Span<'static>>, width: usize, indent: usize) -> Vec<Line<'static>> {
    let mut lines = vec![];
    let mut line: Vec<Span<'static>> = vec![];
    let mut used = 0;
    for piece in pieces {
        let piece_width = piece.width();
        if !line.is_empty() && used + piece_width > width {
            lines.push(Line::from(std::mem::take(&mut line)));
            let content = piece.content.trim_start().to_owned();
            used = indent + Span::raw(content.as_str()).width();
            line.push(Span::raw(" ".repeat(indent)));
            line.push(Span::styled(content, piece.style));
            continue;
        }
        used += piece_width;
        line.push(piece);
    }
    if !line.is_empty() {
        lines.push(Line::from(line));
    }
    lines
}

pub fn render(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    if area.is_empty() {
        return;
    }
    // Runs in progress elsewhere, or a reconnected run: one line on top.
    let area = match super::overrides::history_banner(app) {
        Some(banner) if area.height > 4 => {
            frame.render_widget(
                Paragraph::new(chrome_truncated(banner, usize::from(area.width))),
                Rect { height: 1, ..area },
            );
            Rect {
                y: area.y + 1,
                height: area.height - 1,
                ..area
            }
        }
        _ => area,
    };
    let entries = app.session.history().len();
    if entries == 0 {
        chrome::empty(frame, area, "No runs yet", Some(("r", "reviews a run")));
        return;
    }
    let focused = app.detail_focus;
    let list_focus = app.history.focus == HistoryFocus::List;
    // Short frames show the focused half only.
    let (list, detail) = if area.height < 8 {
        if list_focus {
            (area, Rect { height: 0, ..area })
        } else {
            (Rect { height: 0, ..area }, area)
        }
    } else {
        let rows = u16::try_from(entries)
            .unwrap_or(u16::MAX)
            .clamp(1, (area.height * 2 / 5).max(3));
        let list = Rect {
            height: rows,
            ..area
        };
        let rule = Rect {
            y: area.y + rows,
            height: 1,
            ..area
        };
        frame.render_widget(
            Paragraph::new(Line::styled(
                "─".repeat(usize::from(area.width)),
                theme::border(focused),
            )),
            rule,
        );
        let detail = Rect {
            y: rule.bottom(),
            height: area.bottom().saturating_sub(rule.bottom()),
            ..area
        };
        (list, detail)
    };
    if !list.is_empty() {
        let offset = list_rows(frame, app, list, focused && list_focus);
        app.regions.history_list = Some(super::mouse::Rows {
            area: list,
            offset,
            total: entries,
        });
    }
    if !detail.is_empty() {
        app.regions.history_detail = Some(detail);
        detail_rows(frame, app, detail, focused && !list_focus);
    }
}

// ---- the run list ----

/// What a row says about its run's scope.
#[derive(Debug, PartialEq, Eq)]
enum About {
    Nothing,
    /// A run: its scope label and environment, each optional.
    Run {
        scope: String,
        environment: Option<String>,
    },
    /// A merge: never left out; the longest form that fits is shown.
    Merge {
        forms: Vec<String>,
        environment: Option<String>,
    },
}

/// One visible row's text, measured before the columns are laid out.
struct Row {
    viewed: bool,
    marked: bool,
    glyph: &'static str,
    label: &'static str,
    color: Color,
    ago: String,
    counts: Vec<Span<'static>>,
    elapsed: String,
    about: About,
    pinned: bool,
    /// Why the run cannot be read: the row is drawn dim, the reason after its age.
    broken: Option<String>,
}

impl Row {
    fn of(app: &App, entry: &HistoryEntry) -> Self {
        let icons = theme::icons(app.tui.icons);
        let viewed = app
            .session
            .viewed()
            .is_some_and(|viewed| viewed.id == entry.id);
        let marked = app.history.marks.contains(&entry.id);
        let ago =
            chrome::started(entry).map_or_else(String::new, |at| chrome::ago(at, app.clock.wall()));
        if let Some(broken) = &entry.broken {
            return Self {
                viewed,
                marked,
                glyph: icons.warning,
                label: "broken",
                color: theme::MUTED,
                ago,
                counts: vec![],
                elapsed: String::new(),
                about: About::Nothing,
                pinned: entry.pinned(),
                broken: Some(app.display_text(broken)),
            };
        }
        let verdict = entry_verdict(entry);
        let (label, color) = chrome::verdict(verdict).unwrap_or(match verdict {
            Verdict::Running => ("RUNNING", theme::INFO),
            _ => ("…", theme::MUTED),
        });
        let merged = entry.merged_from();
        let glyph = if !merged.is_empty() {
            icons.merge
        } else {
            match verdict {
                Verdict::Passed => icons.pass,
                Verdict::Failed => icons.fail,
                Verdict::Cancelled => icons.skip,
                Verdict::ExecutionError => icons.warning,
                Verdict::Running | Verdict::Idle => icons.idle,
            }
        };
        let environment = entry_environment(entry);
        let about = if !merged.is_empty() {
            let runs = merged.len();
            let label = format!("merge of {runs}");
            let mut forms = vec![];
            if !entry.missing_sources.is_empty() {
                let missing = entry.missing_sources.len();
                forms.push(format!("{label} · {missing} missing"));
            }
            forms.push(label);
            forms.push(format!("{runs} runs"));
            About::Merge { forms, environment }
        } else if let Some(meta) = &entry.meta {
            About::Run {
                scope: meta.scope.clone(),
                environment,
            }
        } else {
            About::Nothing
        };
        Self {
            viewed,
            marked,
            glyph,
            label,
            color,
            ago,
            counts: entry_counts(entry)
                .map_or_else(Vec::new, |counts| chrome::counts(app, counts, false)),
            elapsed: entry_elapsed(entry).map_or_else(String::new, chrome::duration),
            about,
            pinned: entry.pinned(),
            broken: None,
        }
    }

    fn counts_width(&self) -> usize {
        self.counts.iter().map(Span::width).sum()
    }

    /// The scope text for `room` cells: the environment goes first, then the
    /// scope is cut, then left out; a merge keeps its shortest form.
    fn about(&self, room: usize) -> String {
        let fits = |text: &str| Span::raw(text).width() <= room;
        let with = |text: &str, environment: &Option<String>| match environment {
            Some(environment) if !text.is_empty() => format!("{text} · {environment}"),
            Some(environment) => environment.clone(),
            None => text.to_owned(),
        };
        match &self.about {
            About::Nothing => String::new(),
            About::Run { scope, environment } => {
                let full = with(scope, environment);
                if fits(&full) {
                    full
                } else if fits(scope) {
                    scope.clone()
                } else if room >= SCOPE_ROOM {
                    chrome::truncate(scope, room)
                } else {
                    String::new()
                }
            }
            About::Merge { forms, environment } => {
                let full = with(&forms[0], environment);
                if fits(&full) {
                    return full;
                }
                (forms.iter())
                    .find(|form| fits(form))
                    .or(forms.last())
                    .cloned()
                    .unwrap_or_default()
            }
        }
    }
}

/// Column widths shared by the visible rows; a column the width cannot hold
/// is left out (duration first, then age, then counts).
#[derive(Debug, PartialEq, Eq)]
struct Columns {
    label: usize,
    ago: Option<usize>,
    counts: Option<usize>,
    elapsed: Option<usize>,
    /// The pin column at the right, when a visible run is pinned.
    pin: bool,
}

/// `» ● ✗ ` before the verdict label.
const LEAD: usize = 7;
/// Spaces between columns.
const GAP: usize = 2;

impl Columns {
    fn of(rows: &[Row], width: usize) -> Self {
        let max = |measure: &dyn Fn(&Row) -> usize| rows.iter().map(measure).max().unwrap_or(0);
        let label = max(&|row| row.label.len());
        let ago = max(&|row| row.ago.len());
        let counts = max(&|row| row.counts_width());
        let elapsed = max(&|row| row.elapsed.len());
        let pin = rows.iter().any(|row| row.pinned);
        // A merge's shortest form always has room.
        let merge = rows
            .iter()
            .any(|row| matches!(row.about, About::Merge { .. }));
        let reserve = usize::from(pin) * 2 + usize::from(merge) * (GAP + 6);
        let mut columns = Self {
            label,
            ago: (ago > 0).then_some(ago),
            counts: (counts > 0).then_some(counts),
            elapsed: (elapsed > 0).then_some(elapsed),
            pin,
        };
        let drops: [fn(&mut Self); 3] =
            [|c| c.elapsed = None, |c| c.ago = None, |c| c.counts = None];
        for drop in drops {
            if columns.fixed() + reserve <= width {
                break;
            }
            drop(&mut columns);
        }
        columns
    }

    /// The cells every row spends before its scope text.
    fn fixed(&self) -> usize {
        LEAD + self.label
            + [self.ago, self.counts, self.elapsed]
                .iter()
                .flatten()
                .map(|width| GAP + width)
                .sum::<usize>()
    }
}

/// One run row, `width` cells wide (the cursor band is added by the caller).
fn run_row(app: &App, row: &Row, columns: &Columns, width: usize) -> Line<'static> {
    let icons = theme::icons(app.tui.icons);
    let dim = row.broken.is_some();
    let style = |style: Style| {
        if dim {
            chrome::faded(theme::muted())
        } else {
            style
        }
    };
    let mut spans = vec![
        Span::raw(" "),
        if row.viewed {
            Span::styled(icons.viewed, theme::accent())
        } else {
            Span::raw(" ")
        },
        Span::raw(" "),
        if row.marked {
            Span::styled(icons.selected, theme::accent())
        } else {
            Span::raw(" ")
        },
        Span::raw(" "),
        Span::styled(row.glyph, style(theme::bold(row.color))),
        Span::raw(" "),
        Span::styled(
            format!("{:<width$}", row.label, width = columns.label),
            style(theme::bold(row.color)),
        ),
    ];
    if let Some(ago) = columns.ago {
        spans.push(Span::styled(
            format!("{:>w$}", row.ago, w = GAP + ago),
            style(theme::info()),
        ));
    }
    let used = |spans: &[Span<'_>]| spans.iter().map(Span::width).sum::<usize>();
    let pin = if columns.pin { 2 } else { 0 };
    if let Some(reason) = &row.broken {
        let room = width.saturating_sub(used(&spans) + GAP + pin);
        if room >= 4 {
            spans.push(Span::raw(" ".repeat(GAP)));
            spans.push(Span::styled(
                chrome::truncate(reason, room),
                style(theme::muted()),
            ));
        }
    } else {
        if let Some(counts) = columns.counts {
            spans.push(Span::raw(" ".repeat(GAP)));
            spans.extend(row.counts.iter().cloned());
            spans.push(Span::raw(" ".repeat(counts - row.counts_width())));
        }
        if let Some(elapsed) = columns.elapsed {
            spans.push(Span::styled(
                format!("{:>w$}", row.elapsed, w = GAP + elapsed),
                theme::info(),
            ));
        }
        let room = width.saturating_sub(used(&spans) + GAP + pin);
        let about = row.about(room);
        if !about.is_empty() {
            spans.push(Span::raw(" ".repeat(GAP)));
            spans.push(Span::styled(about, theme::muted()));
        }
    }
    if row.pinned {
        let gap = width.saturating_sub(used(&spans) + 1);
        if gap > 0 {
            spans.push(Span::raw(" ".repeat(gap)));
            spans.push(Span::styled(icons.pin, theme::bold(theme::KEY)));
        }
    }
    Line::from(spans)
}

/// Draws the rows that fit; returns the first row drawn.
fn list_rows(frame: &mut Frame<'_>, app: &App, area: Rect, focused: bool) -> usize {
    let history = app.session.history();
    let height = usize::from(area.height);
    let cursor = app.history.cursor.min(history.len().saturating_sub(1));
    let offset = cursor.saturating_sub(height.saturating_sub(1));
    let width = usize::from(area.width);
    let rows: Vec<Row> = (history.iter().skip(offset).take(height))
        .map(|entry| Row::of(app, entry))
        .collect();
    let columns = Columns::of(&rows, width);
    let lines: Vec<Line> = (rows.iter().enumerate())
        .map(|(at, row)| {
            let cursor = (offset + at == cursor).then_some(focused);
            theme::row(run_row(app, row, &columns, width), width, cursor, None)
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
    chrome::scrollbar(frame, area, offset, height, history.len(), focused);
    offset
}

// ---- the cursor's run ----

/// A line of the detail's scrolling part, built only when it is visible.
enum Item<'a> {
    Line(Line<'static>),
    Suite(&'a str),
    Test(&'a TestResult),
    Message(String, Status),
}

/// The run's identity: id and scope, the merge's sources, the environment,
/// why it cannot be read.
fn identity(app: &App, entry: &HistoryEntry, width: usize) -> Vec<Line<'static>> {
    let icons = theme::icons(app.tui.icons);
    let mut lines = vec![];
    let mut title = vec![Span::styled(entry.id.clone(), theme::special())];
    if let Some(meta) = &entry.meta
        && !meta.scope.is_empty()
    {
        title.push(Span::styled(format!(" · {}", meta.scope), theme::muted()));
    }
    lines.extend(flow(title, width, 2));
    let merged = entry.merged_from();
    if !merged.is_empty() {
        let mut pieces = vec![Span::styled("merged oldest first:", theme::muted())];
        for (at, source) in merged.iter().enumerate() {
            let comma = if at + 1 < merged.len() { "," } else { "" };
            if entry.missing_sources.contains(source) {
                pieces.push(Span::styled(
                    format!(" {source} (deleted){comma}"),
                    chrome::faded(theme::muted()),
                ));
            } else {
                pieces.push(Span::styled(format!(" {source}{comma}"), theme::text()));
            }
        }
        lines.extend(flow(pieces, width, 2));
    }
    if let Some(meta) = &entry.meta {
        let text = match &meta.environment {
            Some(environment) => {
                let mut text = format!("{} {}", icons.environment, environment.name);
                if let Some(python) = &environment.python {
                    text.push_str(&format!(" · Python {python}"));
                }
                if let Some(robot) = &environment.robot {
                    text.push_str(&format!(" · RF {robot}"));
                }
                text
            }
            None => format!("{} robot on PATH", icons.environment),
        };
        lines.push(Line::styled(chrome::truncate(&text, width), theme::info()));
    }
    if let Some(broken) = &entry.broken {
        for text in wrap(
            &format!("{} {}", icons.warning, app.display_text(broken)),
            width,
        ) {
            lines.push(Line::styled(text, theme::fg(theme::FAIL)));
        }
    }
    lines
}

/// The run's tests grouped by suite (first appearance order), or why there
/// are none to show.
fn result_items<'a>(app: &App, entry: &'a HistoryEntry, width: usize) -> Vec<Item<'a>> {
    let mut items = vec![];
    match &entry.results {
        Loaded::Ready(results) => {
            let failures_only = app.history.failures_only;
            let mut suites: Vec<(&str, Vec<&TestResult>)> = vec![];
            let mut index: HashMap<&str, usize> = HashMap::new();
            for test in &results.tests {
                if failures_only && test.status != Status::Fail {
                    continue;
                }
                let parent = (test.long_name.rsplit_once('.')).map_or("", |(parent, _)| parent);
                let at = *index.entry(parent).or_insert_with(|| {
                    suites.push((parent, vec![]));
                    suites.len() - 1
                });
                suites[at].1.push(test);
            }
            if suites.is_empty() {
                let line = if failures_only {
                    Line::from(vec![
                        Span::styled("No failed tests · ", theme::dim()),
                        theme::keycap("x"),
                        Span::styled(" shows every test", theme::dim()),
                    ])
                } else {
                    Line::styled("No test results", theme::dim())
                };
                items.push(Item::Line(line));
            }
            for (suite, tests) in suites {
                items.push(Item::Suite(suite));
                for test in tests {
                    items.push(Item::Test(test));
                    let plain = robotrun_core::execution::results::plain_message(&test.message);
                    for text in message_lines(&plain, width.saturating_sub(4)) {
                        items.push(Item::Message(text, test.status));
                    }
                }
            }
        }
        // A broken run is never loaded; it explains itself above.
        Loaded::NotLoaded | Loaded::Loading if entry.broken.is_some() => {}
        _ if entry.live => {
            let text = "In progress · results show once it ends";
            items.push(Item::Line(Line::styled(text, theme::dim())));
        }
        Loaded::NotLoaded | Loaded::Loading => {
            items.push(Item::Line(Line::styled("loading…", theme::dim())));
        }
        Loaded::Failed(error) => {
            // A run cancelled before Robot wrote its output is not an error.
            let style = if entry_verdict(entry) == Verdict::Cancelled {
                theme::muted()
            } else {
                theme::fg(theme::FAIL)
            };
            for line in error.lines() {
                for text in wrap(&app.display_text(line), width) {
                    items.push(Item::Line(Line::styled(text, style)));
                }
            }
        }
    }
    items
}

fn item_line(app: &App, item: Item<'_>, width: usize) -> Line<'static> {
    let icons = theme::icons(app.tui.icons);
    match item {
        Item::Line(line) => line,
        Item::Suite(suite) => {
            // `Robotrun › Examples › Demo › T01 Authentication`: the path in
            // blue, the suite itself bold.
            let text = chrome::truncate(&suite.replace('.', " › "), width);
            let mut spans = vec![];
            let parts: Vec<&str> = text.split(" › ").collect();
            for (at, part) in parts.iter().enumerate() {
                if at > 0 {
                    spans.push(Span::styled(" › ", theme::dim()));
                }
                let style = if at + 1 == parts.len() {
                    theme::bold(theme::FG)
                } else {
                    theme::fg(theme::BLUE)
                };
                spans.push(Span::styled((*part).to_owned(), style));
            }
            Line::from(spans)
        }
        Item::Test(test) => {
            let color = theme::status_color(test.status);
            let time = (test.elapsed).map(|elapsed| format!("{:.2}s", elapsed.as_secs_f64()));
            // The name gives way to the duration column.
            let time_width = time.as_ref().map_or(0, |time| time.len() + 2);
            let room = width.saturating_sub(4 + time_width);
            let mut spans = vec![
                Span::styled(
                    format!("  {} ", icons.status(test.status)),
                    theme::bold(color),
                ),
                Span::styled(chrome::truncate(&test.name, room), theme::fg(color)),
            ];
            if let Some(time) = time {
                let used: usize = spans.iter().map(Span::width).sum();
                let gap = width.saturating_sub(used + time.len()).max(2);
                spans.push(Span::raw(" ".repeat(gap)));
                spans.push(Span::styled(time, theme::info()));
            }
            Line::from(spans)
        }
        Item::Message(text, status) => {
            // Italic, not dim: a dim red message is illegible on some themes.
            let style = match status {
                Status::Pass => theme::muted(),
                status => theme::fg(theme::status_color(status)),
            };
            Line::styled(format!("    {text}"), style.add_modifier(Modifier::ITALIC))
        }
    }
}

/// `report  results/run-…/report.html  o`: where the run's files are.
fn artifacts(app: &App, entry: &HistoryEntry, width: usize) -> Vec<Line<'static>> {
    [
        ("report", entry.report(), "o"),
        ("log", entry.log(), "O"),
        ("output", entry.output(), ""),
    ]
    .into_iter()
    .map(|(label, path, key)| {
        let key_width = if key.is_empty() { 0 } else { 2 + key.len() };
        let room = width.saturating_sub(8 + key_width);
        let mut spans = vec![
            Span::styled(format!("{label:<8}"), theme::muted()),
            Span::styled(
                chrome::truncate(&app.display_path(&path), room),
                theme::fg(theme::BLUE).add_modifier(Modifier::UNDERLINED),
            ),
        ];
        if !key.is_empty() {
            spans.push(Span::raw("  "));
            spans.push(theme::keycap(key));
        }
        Line::from(spans)
    })
    .collect()
}

/// The cursor's run: what it was, its results by suite, its artifacts.
fn detail_rows(frame: &mut Frame<'_>, app: &mut App, area: Rect, focused: bool) {
    let content = padded(area);
    let width = usize::from(content.width);
    let Some(entry) = app.history_cursor_entry() else {
        return;
    };
    let mut items: Vec<Item> = identity(app, entry, width)
        .into_iter()
        .map(Item::Line)
        .collect();
    items.push(Item::Line(Line::raw("")));
    items.extend(result_items(app, entry, width));
    let mut footer = vec![Line::raw("")];
    footer.extend(artifacts(app, entry, width));
    // Tall details keep the artifacts at their bottom; short ones scroll them.
    let pinned = area.height >= PINNED_ARTIFACTS;
    let footer = if pinned {
        footer
    } else {
        items.extend(footer.into_iter().map(Item::Line));
        vec![]
    };
    let footer_height = u16::try_from(footer.len()).unwrap_or(0);
    let body = Rect {
        height: area.height.saturating_sub(footer_height),
        ..area
    };
    let height = usize::from(body.height);
    let total = items.len();
    let scroll = app.history.detail_scroll.min(total.saturating_sub(height));
    let visible: Vec<Line> = (items.into_iter().skip(scroll).take(height))
        .map(|item| item_line(app, item, width))
        .collect();
    app.history.detail_scroll = scroll;
    frame.render_widget(Paragraph::new(visible), padded(body));
    chrome::scrollbar(frame, body, scroll, height, total, focused);
    if pinned {
        let bottom = Rect {
            y: body.bottom(),
            height: footer_height,
            ..content
        };
        frame.render_widget(Paragraph::new(footer), bottom);
    }
}

// ---- dialogs ----

/// The height of a modal at most `width` wide holding `lines` once wrapped
/// inside its borders, its 2-column side padding and its top padding row.
fn modal_height(lines: &[Line<'_>], width: u16, screen: Rect) -> u16 {
    let inner = usize::from(width.min(screen.width.saturating_sub(2)))
        .saturating_sub(6)
        .max(1);
    let rows: usize = (lines.iter())
        .map(|line| {
            let text: String = line
                .spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect();
            wrap(&text, inner).len().max(1)
        })
        .sum();
    u16::try_from(rows + 3).unwrap_or(u16::MAX)
}

/// The modal frame of the History dialogs, with room around the text.
fn dialog_block(title: String) -> ratatui::widgets::Block<'static> {
    chrome::modal_block(title).padding(Padding::new(2, 2, 1, 0))
}

/// The review of a merge plan: which runs rebot merges, in which order.
pub fn merge_review(frame: &mut Frame<'_>, app: &App, screen: Rect) {
    let Some(review) = app.session.review() else {
        return;
    };
    let Ok(plan) = &review.plan else {
        return;
    };
    let PlanKind::Merge { sources } = &plan.kind else {
        return;
    };
    let now = app.clock.wall();
    let mut lines = vec![Line::styled(
        "rebot merges in this order (later replaces earlier):",
        theme::text(),
    )];
    let entries: Vec<Option<&HistoryEntry>> = (sources.iter())
        .map(|id| app.session.history_entry(id))
        .collect();
    let counts: Vec<Vec<Span<'static>>> = (entries.iter())
        .map(|entry| {
            entry
                .and_then(entry_counts)
                .map(|counts| chrome::counts(app, counts, false))
                .unwrap_or_default()
        })
        .collect();
    // Counts in a column, so the ages line up.
    let counts_width = (counts.iter())
        .map(|spans| spans.iter().map(Span::width).sum::<usize>())
        .max()
        .unwrap_or(0);
    let id_width = sources.iter().map(String::len).max().unwrap_or(0);
    for (at, ((id, entry), counts)) in sources.iter().zip(&entries).zip(counts).enumerate() {
        let width: usize = counts.iter().map(Span::width).sum();
        let mut spans = vec![
            Span::styled(format!("  {:>2}  ", at + 1), theme::muted()),
            Span::styled(format!("{id:<id_width$}"), theme::text()),
            Span::raw("   "),
        ];
        spans.extend(counts);
        spans.push(Span::raw(" ".repeat(counts_width - width)));
        if let Some(at) = entry.and_then(chrome::started) {
            spans.push(Span::styled(
                format!("   {}", chrome::ago(at, now)),
                theme::muted(),
            ));
        }
        lines.push(Line::from(spans));
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        app.display_text(&plan.command_display()),
        theme::dim(),
    ));
    lines.push(Line::raw(""));
    lines.push(Line::from(
        [
            chrome::button("Enter", "merge", theme::accent_color()),
            vec![Span::raw("    ")],
            chrome::button("Esc", "cancel", theme::MUTED),
        ]
        .concat(),
    ));
    let height = modal_height(&lines, DIALOG_WIDTH, screen);
    let title = format!(
        "Merge {} run{} with rebot",
        sources.len(),
        plural(sources.len())
    );
    let inner = chrome::modal(frame, screen, DIALOG_WIDTH, height, dialog_block(title));
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((u16::try_from(app.dialog_scroll).unwrap_or(u16::MAX), 0)),
        inner,
    );
}

/// Merged runs (not deleted themselves) that lose a source when `ids` go,
/// with the sources they lose.
fn losing_sources<'a>(app: &'a App, ids: &[String]) -> Vec<(&'a str, Vec<&'a str>)> {
    (app.session.history().iter())
        .filter(|entry| !ids.contains(&entry.id))
        .filter_map(|entry| {
            let lost: Vec<&str> = (entry.merged_from().iter())
                .filter(|source| ids.contains(source))
                .map(String::as_str)
                .collect();
            (!lost.is_empty()).then_some((entry.id.as_str(), lost))
        })
        .collect()
}

/// `text` cut into pieces of at most `width` cells, anywhere (a path).
fn chunks(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut pieces = vec![String::new()];
    let mut used = 0;
    for c in text.chars() {
        let cell = Span::raw(c.to_string()).width();
        if used > 0 && used + cell > width {
            pieces.push(String::new());
            used = 0;
        }
        if let Some(piece) = pieces.last_mut() {
            piece.push(c);
        }
        used += cell;
    }
    pieces
}

/// The confirmation before `ids` are deleted from disk: what happens and how
/// much (every run counted, pinned ones too), then every directory and the
/// merged runs that lose a source, scrolled with `j`/`k` when they do not
/// fit; the keys stay at the bottom. Clamps `App::dialog_scroll`.
pub fn delete_confirm(frame: &mut Frame<'_>, app: &mut App, ids: &[String], screen: Rect) {
    let width = usize::from(DIALOG_WIDTH.min(screen.width.saturating_sub(2)))
        .saturating_sub(6)
        .max(1);
    let session = &app.session;
    let intro = if ids.len() == 1 {
        "This run directory will be removed from disk:"
    } else {
        "These run directories will be removed from disk:"
    };
    let mut head: Vec<Line> = (wrap(intro, width).into_iter())
        .map(|line| Line::styled(line, theme::text()))
        .collect();
    let pinned = (ids.iter())
        .filter(|id| session.history_entry(id).is_some_and(HistoryEntry::pinned))
        .count();
    let summary = format!(
        "{} run{} · {}",
        ids.len(),
        plural(ids.len()),
        if pinned == 0 {
            "none pinned".to_owned()
        } else {
            format!("{pinned} pinned")
        }
    );
    head.extend(
        (chunks(&summary, width).into_iter()).map(|line| Line::styled(line, theme::muted())),
    );
    head.push(Line::raw(""));
    let mut body: Vec<Line> = vec![];
    let icons = theme::icons(app.tui.icons);
    for id in ids {
        let entry = session.history_entry(id);
        let path = entry.map_or_else(|| id.clone(), |entry| app.display_path(&entry.dir));
        let pieces = chunks(&path, width.saturating_sub(2));
        let last = pieces.len() - 1;
        for (at, piece) in pieces.into_iter().enumerate() {
            let mut spans = vec![Span::styled(format!("  {piece}"), theme::bold(theme::FG))];
            if at == last && entry.is_some_and(HistoryEntry::pinned) {
                spans.push(Span::styled(
                    format!("  {} pinned", icons.pin),
                    theme::muted(),
                ));
            }
            body.push(Line::from(spans));
        }
    }
    let losing = losing_sources(app, ids);
    if !losing.is_empty() {
        body.push(Line::raw(""));
        body.push(Line::styled(
            if losing.len() == 1 {
                "This merged run loses a source:"
            } else {
                "These merged runs lose a source:"
            },
            theme::muted(),
        ));
        for (id, lost) in losing {
            let mut pieces = vec![
                Span::styled(format!("  {id}"), theme::text()),
                Span::styled("  loses".to_owned(), theme::dim()),
            ];
            for (at, source) in lost.iter().enumerate() {
                let comma = if at + 1 < lost.len() { "," } else { "" };
                pieces.push(Span::styled(format!(" {source}{comma}"), theme::dim()));
            }
            body.extend(flow(pieces, width, 4));
        }
    }
    let mut foot = vec![
        Line::raw(""),
        Line::from(
            [
                chrome::button("y", "delete", theme::FAIL),
                vec![Span::raw("    ")],
                chrome::button("n/Esc", "keep", theme::MUTED),
            ]
            .concat(),
        ),
    ];
    let wanted = head.len() + body.len() + foot.len() + 3;
    let height = u16::try_from(wanted).unwrap_or(u16::MAX);
    let title = format!("Delete {} run{}?", ids.len(), plural(ids.len()));
    let inner = chrome::modal(frame, screen, DIALOG_WIDTH, height, dialog_block(title));
    // The keys first, then what happens; the list gets the rest.
    let room = usize::from(inner.height);
    let foot_rows = foot.len().min(room);
    let head_rows = head.len().min(room - foot_rows);
    let body_rows = room - foot_rows - head_rows;
    let total = body.len();
    let scroll = app.dialog_scroll.min(total.saturating_sub(body_rows));
    app.dialog_scroll = scroll;
    let rows = |at: usize, count: usize| Rect {
        y: inner.y + u16::try_from(at).unwrap_or(u16::MAX),
        height: u16::try_from(count).unwrap_or(u16::MAX),
        ..inner
    };
    head.truncate(head_rows);
    frame.render_widget(Paragraph::new(head), rows(0, head_rows));
    let list = rows(head_rows, body_rows);
    let visible: Vec<Line> = body.into_iter().skip(scroll).take(body_rows).collect();
    frame.render_widget(Paragraph::new(visible), list);
    chrome::scrollbar(frame, list, scroll, body_rows, total, true);
    foot.drain(..foot.len() - foot_rows);
    frame.render_widget(Paragraph::new(foot), rows(room - foot_rows, foot_rows));
}

/// `line` cut to `room` columns.
fn chrome_truncated(line: Line<'static>, room: usize) -> Line<'static> {
    let mut left = room;
    let mut spans = vec![];
    for span in line.spans {
        if left == 0 {
            break;
        }
        let text = super::chrome::truncate(&span.content, left);
        left = left.saturating_sub(Span::raw(text.as_str()).width());
        spans.push(Span::styled(text, span.style));
    }
    Line::from(spans)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        app::Pane,
        testing::{command, event, result, small},
    };
    use ratatui::{Terminal, backend::TestBackend, buffer::Buffer};
    use robotrun_core::{
        execution::results::RunResults,
        history::{Counts, EnvRecord, RunMeta},
        protocol::{Command, CoreEvent},
    };
    use std::{path::Path, sync::Arc, time::UNIX_EPOCH};
    use tempfile::TempDir;

    /// The frozen wall clock of these tests.
    pub(crate) const WALL: u64 = 1_796_550_360;

    /// A recorded run `ago` seconds old with a sidecar: `verdict`, its tests
    /// (`Project.Suite.<name>`), run in `.venv`.
    pub(crate) fn run(
        root: &Path,
        id: &str,
        ago: u64,
        verdict: &str,
        tests: &[(&str, Status)],
    ) -> HistoryEntry {
        let tests: Vec<TestResult> = (tests.iter())
            .map(|(name, status)| result(&format!("Project.Suite.{name}"), *status))
            .collect();
        let results = RunResults {
            tests,
            ..Default::default()
        };
        let counts = Counts {
            passed: results.passed(),
            failed: results.failed(),
            skipped: results.skipped(),
        };
        HistoryEntry {
            id: id.into(),
            dir: root.join("results").join(id),
            meta: Some(RunMeta {
                format: 1,
                start_unix_ms: (WALL - ago) * 1000,
                elapsed_ms: Some(2100),
                verdict: verdict.into(),
                scope: "Suite run".into(),
                counts: Some(counts),
                environment: Some(EnvRecord {
                    name: ".venv".into(),
                    path: root.join(".venv"),
                    python: Some("3.12.7".into()),
                    robot: Some("7.1.1".into()),
                }),
                ..RunMeta::default()
            }),
            started: Some(UNIX_EPOCH + Duration::from_secs(WALL - ago)),
            counts: Some(counts),
            results: Loaded::Ready(Arc::new(results)),
            broken: None,
            missing_sources: vec![],
            live: false,
        }
    }
    pub(crate) fn passed(root: &Path, id: &str, ago: u64) -> HistoryEntry {
        run(root, id, ago, "passed", &[("Test 0", Status::Pass)])
    }
    pub(crate) fn failed(root: &Path, id: &str, ago: u64) -> HistoryEntry {
        let tests = [("Test 0", Status::Pass), ("Test 1", Status::Fail)];
        run(root, id, ago, "failed", &tests)
    }
    /// `entries` (newest first) as the engine's scan reports them, the clock
    /// frozen at `WALL` and History in front.
    pub(crate) fn scanned(entries: impl FnOnce(&Path) -> Vec<HistoryEntry>) -> (TempDir, App) {
        let (directory, mut app) = small();
        let root = app.session.project().root.clone();
        event(&mut app, CoreEvent::HistoryScanned(Ok(entries(&root))));
        app.clock.wall = Some(UNIX_EPOCH + Duration::from_secs(WALL));
        app.show_pane(Pane::History);
        (directory, app)
    }

    fn draw(app: &mut App, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| render(frame, app, frame.area()))
            .unwrap();
        terminal.backend().buffer().clone()
    }
    fn lines(buffer: &Buffer) -> Vec<String> {
        crate::testing::rows(buffer)
            .into_iter()
            .map(|row| row.trim_end().to_owned())
            .collect()
    }
    fn text(app: &mut App, width: u16, height: u16) -> String {
        lines(&draw(app, width, height)).join("\n")
    }
    fn find(buffer: &Buffer, word: &str) -> Option<(u16, u16)> {
        let rows = crate::testing::rows(buffer);
        rows.iter().enumerate().find_map(|(y, row)| {
            let at = row.find(word)?;
            let x = row[..at].chars().count();
            Some((x as u16, y as u16))
        })
    }
    /// The text of one row as `run_row` lays it out at `width`.
    fn row_text(app: &App, at: usize, width: usize) -> String {
        let rows: Vec<Row> = (app.session.history().iter())
            .map(|entry| Row::of(app, entry))
            .collect();
        let columns = Columns::of(&rows, width);
        let line = run_row(app, &rows[at], &columns, width);
        assert!(line.width() <= width, "{line} is wider than {width}");
        line.to_string()
    }

    #[test]
    fn rows_show_every_column_when_wide() {
        let (_directory, mut app) = scanned(|root| {
            let mut pinned = failed(root, "run-b", 300);
            pinned.meta.as_mut().unwrap().pinned = true;
            vec![passed(root, "run-c", 10), pinned]
        });
        command(&mut app, Command::ViewRun { id: "run-b".into() });
        app.history.marks = vec!["run-c".into()];
        let row = row_text(&app, 0, 80);
        assert_eq!(
            row.trim_end(),
            "   ● ✓ PASSED  just now  ✓ 1       2.1s  Suite run · .venv"
        );
        let row = row_text(&app, 1, 80);
        assert!(
            row.starts_with(" »   ✗ FAILED    5m ago  ✓ 1  ✗ 1  2.1s  Suite run · .venv"),
            "{row}"
        );
        // The pin closes the row at its right edge.
        assert!(row.ends_with(" ⚑"), "{row}");
        assert_eq!(Span::raw(row.as_str()).width(), 80);
    }

    #[test]
    fn ages_read_from_the_app_clock() {
        let (_directory, app) = scanned(|root| {
            vec![
                passed(root, "run-d", 10),
                passed(root, "run-c", 300),
                passed(root, "run-b", 7200),
                passed(root, "run-a", 3 * 86400),
            ]
        });
        let ages: Vec<String> = (0..4)
            .map(|at| {
                let row = row_text(&app, at, 80);
                let ago = row.split("PASSED").nth(1).unwrap();
                ago.split('✓').next().unwrap().trim().to_owned()
            })
            .collect();
        assert_eq!(ages, ["just now", "5m ago", "2h ago", "3d ago"]);
    }

    #[test]
    fn narrow_rows_drop_the_environment_then_cut_the_scope_but_keep_pin_and_merge() {
        let (_directory, app) = scanned(|root| {
            let mut merge = passed(root, "run-m", 10);
            let meta = merge.meta.as_mut().unwrap();
            meta.merged_from = vec!["run-a".into(), "run-gone".into()];
            meta.scope = "merge of 2 runs".into();
            meta.pinned = true;
            let mut scoped = passed(root, "run-a", 300);
            scoped.meta.as_mut().unwrap().scope = "T01 Authentication".into();
            vec![merge, scoped]
        });
        // The scan found run-gone missing.
        let wide = row_text(&app, 0, 90);
        assert!(wide.contains("merge of 2 · 1 missing · .venv"), "{wide}");
        assert!(wide.starts_with(" »   ⋈ PASSED"), "{wide}");
        let row = |width| row_text(&app, 1, width);
        assert!(row(80).contains("T01 Authentication · .venv"));
        // The environment goes first, whole; then the scope is cut.
        assert!(
            row(56).trim_end().ends_with("T01 Authentication"),
            "{}",
            row(56)
        );
        assert!(!row(56).contains('·'), "{}", row(56));
        assert!(row(50).trim_end().ends_with('…'), "{}", row(50));
        for width in [64, 50, 44, 36, 30] {
            let merge = row_text(&app, 0, width);
            assert!(merge.ends_with('⚑'), "{width}: {merge}");
            assert!(
                merge.contains("merge of 2") || merge.contains("2 runs"),
                "{width}: {merge}"
            );
        }
        // Columns give way to the pin and the merge: duration, age, counts.
        assert!(!row_text(&app, 0, 36).contains("2.1s"));
        assert!(row_text(&app, 0, 44).contains("just now"));
        assert!(!row_text(&app, 0, 30).contains("just now"));
    }

    #[test]
    fn broken_rows_say_why_dimly() {
        let (_directory, mut app) = scanned(|root| {
            let mut broken = passed(root, "run-x", 3 * 86400);
            broken.meta = None;
            broken.counts = None;
            broken.results = Loaded::NotLoaded;
            let missing = root.join("results/run-x/output.xml");
            broken.broken = Some(format!("{} is missing", missing.display()));
            vec![passed(root, "run-y", 10), broken]
        });
        let row = row_text(&app, 1, 80);
        assert!(
            row.contains("! broken    3d ago  results/run-x/output.xml is missing"),
            "{row}"
        );
        let buffer = draw(&mut app, 80, 20);
        let (x, y) = find(&buffer, "3d ago").unwrap();
        assert_eq!(y, 1);
        assert!(buffer[(x, y)].modifier.contains(Modifier::DIM));
        // The detail explains it, and never waits for results that cannot load.
        app.history.cursor = 1;
        let screen = text(&mut app, 80, 20);
        assert!(
            screen.contains("! results/run-x/output.xml is missing"),
            "{screen}"
        );
        assert!(!screen.contains("loading"), "{screen}");
    }

    #[test]
    fn viewed_and_marked_runs_carry_their_markers_in_accent() {
        let (_directory, mut app) =
            scanned(|root| vec![passed(root, "run-b", 10), failed(root, "run-a", 300)]);
        app.history.marks = vec!["run-a".into()];
        let buffer = draw(&mut app, 80, 20);
        // The newest readable run is viewed after a scan.
        assert_eq!(buffer[(1, 0)].symbol(), "»");
        assert_eq!(buffer[(1, 0)].fg, theme::accent_color());
        assert_eq!(buffer[(3, 1)].symbol(), "●");
        assert_eq!(buffer[(3, 1)].fg, theme::accent_color());
        assert_eq!(buffer[(3, 0)].symbol(), " ");
        // After a reset nothing is viewed; the runs stay listed.
        command(&mut app, Command::ResetResults);
        let screen = text(&mut app, 80, 20);
        assert!(!screen.contains('»'), "{screen}");
        assert!(
            screen.contains("run-b") && screen.contains("PASSED"),
            "{screen}"
        );
    }

    #[test]
    fn an_empty_history_invites_a_review() {
        let (_directory, mut app) = scanned(|_| vec![]);
        let screen = text(&mut app, 60, 10);
        assert!(screen.contains("No runs yet · r reviews a run"), "{screen}");
    }

    #[test]
    fn the_detail_groups_tests_by_suite_and_keeps_two_lines_of_a_message() {
        let (_directory, mut app) = scanned(|root| {
            let mut entry = failed(root, "run-a", 10);
            let mut alpha = result("Project.Alpha.First", Status::Fail);
            alpha.message = "word ".repeat(40);
            alpha.elapsed = Some(Duration::from_millis(10));
            let mut merged = result("Project.Beta.Second", Status::Pass);
            merged.message = "*HTML* Re-executed test has been merged.".into();
            let tests = vec![alpha, merged, result("Project.Alpha.Third", Status::Skip)];
            entry.results = Loaded::Ready(Arc::new(RunResults {
                tests,
                ..Default::default()
            }));
            vec![entry]
        });
        let buffer = draw(&mut app, 70, 30);
        let screen = lines(&buffer);
        let at = |text: &str| {
            (screen.iter())
                .position(|line| line.contains(text))
                .unwrap_or_else(|| panic!("no {text:?} in\n{}", screen.join("\n")))
        };
        // Suites in first-appearance order, each once; tests below their suite.
        assert!(at("Project › Alpha") < at("✗ First"));
        assert!(at("✗ First") < at("↷ Third"));
        assert!(at("↷ Third") < at("Project › Beta"));
        assert!(at("Project › Beta") < at("✓ Second"));
        assert!(screen[at("✗ First")].ends_with("0.01s"));
        // Two lines of the long message, the second cut with `…`.
        let message = at("✗ First") + 1;
        assert!(
            screen[message].starts_with("     word word"),
            "{}",
            screen[message]
        );
        assert!(
            screen[message + 1].ends_with('…'),
            "{}",
            screen[message + 1]
        );
        assert_eq!(message + 2, at("↷ Third"));
        let (x, y) = find(&buffer, "word").unwrap();
        assert_eq!(buffer[(x, y)].fg, theme::FAIL);
        assert!(buffer[(x, y)].modifier.contains(Modifier::ITALIC));
        // rebot's notes are shown as written.
        assert_eq!(
            screen[at("✓ Second") + 1].trim(),
            "*HTML* Re-executed test has been merged."
        );
    }

    #[test]
    fn x_shows_failures_only_with_a_calm_empty_state() {
        let (_directory, mut app) =
            scanned(|root| vec![passed(root, "run-b", 10), failed(root, "run-a", 300)]);
        app.history.failures_only = true;
        let screen = text(&mut app, 70, 24);
        assert!(
            screen.contains("No failed tests · x shows every test"),
            "{screen}"
        );
        app.history.cursor = 1;
        let screen = text(&mut app, 70, 24);
        assert!(screen.contains("✗ Test 1"), "{screen}");
        assert!(!screen.contains("Test 0"), "{screen}");
    }

    #[test]
    fn a_merge_names_its_sources_once_oldest_first() {
        let (_directory, mut app) = scanned(|root| {
            let mut merge = passed(root, "run-m", 10);
            let meta = merge.meta.as_mut().unwrap();
            meta.merged_from = vec!["run-a".into(), "run-gone".into()];
            meta.scope = "merge of 2 runs".into();
            meta.environment = None;
            vec![merge, passed(root, "run-a", 300)]
        });
        let screen = text(&mut app, 70, 24);
        // Once in the row, once in the detail's title.
        assert_eq!(screen.matches("merge of 2").count(), 2, "{screen}");
        assert!(screen.contains("run-m · merge of 2 runs"), "{screen}");
        assert!(
            screen.contains("merged oldest first: run-a, run-gone (deleted)"),
            "{screen}"
        );
        assert!(screen.contains("⬢ robot on PATH"), "{screen}");
        assert!(screen.contains("merge of 2 · 1 missing · PATH"), "{screen}");
    }

    #[test]
    fn the_detail_says_when_results_load_or_cannot() {
        let (_directory, mut app) = scanned(|root| {
            let mut loading = passed(root, "run-b", 10);
            loading.results = Loaded::NotLoaded;
            let mut unreadable = passed(root, "run-a", 300);
            unreadable.results = Loaded::Failed("output.xml is not valid XML".into());
            let mut cancelled = passed(root, "run-0", 400);
            cancelled.meta.as_mut().unwrap().verdict = "cancelled".into();
            cancelled.results =
                Loaded::Failed("The run was cancelled before Robot wrote output.xml".into());
            vec![loading, unreadable, cancelled]
        });
        // The scan views (and so loads) the newest run.
        assert!(matches!(app.session.history()[0].results, Loaded::Loading));
        let screen = text(&mut app, 70, 24);
        assert!(screen.contains("loading…"), "{screen}");
        app.history.cursor = 1;
        let buffer = draw(&mut app, 70, 24);
        let (x, y) = find(&buffer, "output.xml is not valid XML").unwrap();
        assert_eq!(buffer[(x, y)].fg, theme::FAIL);
        app.history.cursor = 2;
        let buffer = draw(&mut app, 70, 24);
        let (x, y) = find(&buffer, "The run was cancelled").unwrap();
        assert_eq!(buffer[(x, y)].fg, theme::MUTED);
    }

    #[test]
    fn artifacts_close_the_detail_with_their_keys() {
        let (_directory, mut app) = scanned(|root| vec![failed(root, "run-a", 10)]);
        let screen = lines(&draw(&mut app, 70, 24));
        let tail: Vec<&str> = screen[21..].iter().map(|line| line.trim()).collect();
        assert_eq!(
            tail,
            [
                "report  results/run-a/report.html  o",
                "log     results/run-a/log.html  O",
                "output  results/run-a/output.xml",
            ]
        );
        // Short details scroll them with the results instead.
        let screen = lines(&draw(&mut app, 70, 10));
        let test = screen.iter().position(|line| line.contains("✗ Test 1"));
        assert_eq!(
            screen[test.unwrap() + 2].trim(),
            "report  results/run-a/report.html  o"
        );
        assert!(!screen.join("\n").contains("output  "));
        app.history.focus = HistoryFocus::Detail;
        app.history.detail_scroll = 100;
        let screen = text(&mut app, 70, 10);
        assert!(
            screen.contains("output  results/run-a/output.xml"),
            "{screen}"
        );
    }

    #[test]
    fn the_detail_scrolls_with_a_scrollbar_and_clamps() {
        let (_directory, mut app) = scanned(|root| {
            let names: Vec<String> = (0..40).map(|i| format!("Case {i:02}")).collect();
            let tests: Vec<(&str, Status)> = (names.iter())
                .map(|name| (name.as_str(), Status::Pass))
                .collect();
            vec![run(root, "run-a", 10, "passed", &tests)]
        });
        app.detail_focus = true;
        app.history.focus = HistoryFocus::Detail;
        app.history.detail_scroll = 1000;
        // The detail's frame border is the column right of its area.
        let mut terminal = Terminal::new(TestBackend::new(60, 24)).unwrap();
        terminal
            .draw(|frame| {
                let area = Rect {
                    width: 59,
                    ..frame.area()
                };
                render(frame, &mut app, area);
            })
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        let screen = lines(&buffer).join("\n");
        assert!(screen.contains("Case 39"), "{screen}");
        assert!(app.history.detail_scroll < 1000);
        // The thumb sits on the right edge of the detail.
        assert!((0..24).any(|y| buffer[(59, y)].symbol() == "┃"), "{screen}");
    }

    #[test]
    fn the_merge_review_lists_its_sources_oldest_first() {
        let (_directory, mut app) = scanned(|root| {
            vec![
                passed(root, "run-c", 60),
                failed(root, "run-b", 7200),
                passed(root, "run-a", 3 * 86400),
            ]
        });
        // Marked newest first; rebot gets them oldest first.
        app.history.marks = vec!["run-c".into(), "run-a".into()];
        let ids = app.history.marks.clone();
        command(&mut app, Command::MergeRuns { ids });
        let screen = crate::testing::screen(&mut app, 120, 30);
        assert!(screen.contains("Merge 2 runs with rebot"), "{screen}");
        assert!(
            screen.contains("rebot merges in this order (later replaces earlier):"),
            "{screen}"
        );
        let first = screen.find("1  run-a").expect(&screen);
        let second = screen.find("2  run-c").expect(&screen);
        assert!(first < second, "{screen}");
        assert!(screen.contains("run-a   ✓ 1   3d ago"), "{screen}");
        assert!(screen.contains("--merge"), "{screen}");
        assert!(screen.contains(" Enter  merge"), "{screen}");
    }

    #[test]
    fn the_delete_confirmation_lists_directories_and_merged_runs_that_lose_a_source() {
        let (_directory, mut app) = scanned(|root| {
            let mut merge = passed(root, "run-m", 10);
            merge.meta.as_mut().unwrap().merged_from = vec!["run-a".into(), "run-b".into()];
            let mut pinned = failed(root, "run-b", 300);
            pinned.meta.as_mut().unwrap().pinned = true;
            vec![merge, pinned, passed(root, "run-a", 600)]
        });
        let ids = vec!["run-b".into(), "run-a".into()];
        command(&mut app, Command::DeleteRuns { ids });
        let buffer = crate::testing::draw(&mut app, 120, 30);
        let screen = crate::testing::rows(&buffer).join("\n");
        for text in [
            "Delete 2 runs?",
            "These run directories will be removed from disk:",
            "results/run-b  ⚑ pinned",
            "results/run-a",
            "This merged run loses a source:",
            "run-m  loses run-a, run-b",
            " y  delete",
            "n/Esc  keep",
        ] {
            assert!(screen.contains(text), "{text:?} in\n{screen}");
        }
        assert!(!screen.contains("Enter"), "Enter does not delete\n{screen}");
        // The destructive action is the red one.
        let (x, y) = find(&buffer, "y  delete").unwrap();
        assert_eq!(buffer[(x, y)].fg, theme::FAIL);
    }

    #[test]
    fn the_delete_confirmation_lists_every_directory_scrolls_and_counts_every_pinned_run() {
        let (_directory, mut app) = scanned(|root| {
            (0..12)
                .map(|i| {
                    let mut entry = passed(root, &format!("run-{i:02}"), 10 + i);
                    // Pinned runs at both ends: the last one is not on the first screen.
                    entry.meta.as_mut().unwrap().pinned = i == 0 || i == 11;
                    entry
                })
                .collect()
        });
        let ids: Vec<String> = (0..12).map(|i| format!("run-{i:02}")).collect();
        command(&mut app, Command::DeleteRuns { ids });
        crate::testing::after_pause(&mut app);
        let screen = crate::testing::screen(&mut app, 80, 20);
        for text in [
            "Delete 12 runs?",
            "12 runs · 2 pinned",
            "results/run-00  ⚑ pinned",
        ] {
            assert!(screen.contains(text), "{text:?} in\n{screen}");
        }
        assert!(!screen.contains("more"), "{screen}");
        assert!(!screen.contains("run-11"), "{screen}");
        assert!(screen.contains(" y  delete"), "{screen}");
        // A scrollbar says there is more; `j`/End-of-list shows the rest, keys stay.
        assert!(screen.contains('┃'), "{screen}");
        for _ in 0..30 {
            crate::testing::press(&mut app, crossterm::event::KeyCode::Char('j'));
        }
        let screen = crate::testing::screen(&mut app, 80, 20);
        assert!(screen.contains("results/run-11  ⚑ pinned"), "{screen}");
        assert!(screen.contains("12 runs · 2 pinned"), "{screen}");
        assert!(screen.contains(" y  delete"), "{screen}");
        // The scroll is clamped to the list, so `k` moves at once.
        let bottom = app.dialog_scroll;
        assert!(bottom > 0 && bottom < 30, "{bottom}");
        crate::testing::press(&mut app, crossterm::event::KeyCode::Char('k'));
        assert_eq!(app.dialog_scroll, bottom - 1);
        // Nothing pinned says so.
        command(&mut app, Command::DismissDelete);
        let ids = vec!["run-03".into()];
        command(&mut app, Command::DeleteRuns { ids });
        let screen = crate::testing::screen(&mut app, 80, 20);
        assert!(screen.contains("1 run · none pinned"), "{screen}");
        assert!(
            screen.contains("This run directory will be removed"),
            "{screen}"
        );
    }

    #[test]
    fn y_waits_for_a_terminal_large_enough_to_show_what_is_deleted() {
        let (_directory, mut app) =
            scanned(|root| vec![passed(root, "run-b", 10), passed(root, "run-a", 20)]);
        crate::testing::press(&mut app, crossterm::event::KeyCode::Char('d'));
        crate::testing::after_pause(&mut app);
        let screen = crate::testing::screen(&mut app, 30, 10);
        assert!(screen.contains("Delete waits for a larger"), "{screen}");
        assert!(!screen.contains("results/run-b"), "{screen}");
        let y = crossterm::event::KeyEvent::from(crossterm::event::KeyCode::Char('y'));
        assert_eq!(app.map_key(y), []);
        assert!(app.session.pending_delete().is_some());
        assert!(app.toast.as_ref().unwrap().text.contains("Enlarge"));
        // Large enough again, `y` deletes.
        crate::testing::screen(&mut app, 80, 24);
        assert_eq!(app.map_key(y), [Command::ConfirmDelete]);
    }

    #[test]
    fn messages_wrap_to_two_lines_and_flow_breaks_between_pieces() {
        assert_eq!(message_lines("short", 20), ["short"]);
        assert_eq!(
            message_lines("  \n\nline one\n\nline two\n", 20),
            ["line one", "line two"]
        );
        assert_eq!(
            message_lines("one two three four five six", 9),
            ["one two", "three…"]
        );
        assert_eq!(message_lines(&"x".repeat(30), 10), ["xxxxxxxxx…"]);
        let pieces = vec![
            Span::raw("label:"),
            Span::raw(" first,"),
            Span::raw(" second"),
        ];
        let lines: Vec<String> = flow(pieces, 14, 2).iter().map(Line::to_string).collect();
        assert_eq!(lines, ["label: first,", "  second"]);
    }

    #[test]
    fn tiny_areas_never_panic() {
        let (_directory, mut app) = scanned(|root| {
            let mut merge = failed(root, "run-m", 10);
            let meta = merge.meta.as_mut().unwrap();
            meta.merged_from = vec!["run-a".into(), "run-x".into()];
            meta.pinned = true;
            vec![merge, passed(root, "run-a", 300)]
        });
        for focus in [HistoryFocus::List, HistoryFocus::Detail] {
            app.history.focus = focus;
            for (width, height) in [(0, 0), (1, 1), (2, 3), (10, 4), (20, 7), (30, 8), (44, 12)] {
                draw(&mut app, width, height);
                crate::testing::draw(&mut app, width.max(1), height.max(1));
            }
        }
        command(
            &mut app,
            Command::DeleteRuns {
                ids: vec!["run-a".into()],
            },
        );
        for (width, height) in [(1, 1), (12, 5), (40, 10)] {
            crate::testing::draw(&mut app, width, height);
        }
        command(&mut app, Command::DismissDelete);
        let ids = vec!["run-a".into(), "run-m".into()];
        command(&mut app, Command::MergeRuns { ids });
        assert!(app.session.review().is_some());
        for (width, height) in [(1, 1), (12, 5), (40, 10)] {
            crate::testing::draw(&mut app, width, height);
        }
    }
}
