//! The frame around the views (design §Frame, §1–§3, §7–§8): header, footer,
//! the explorer and detail frames, modals, scrollbars and empty states.
//!
//! Each fact has one home (ADR 0002 §7): the run's progress, aggregate counts,
//! elapsed time and verdict live in the header's right; the selection count,
//! scope and filters in the explorer's border; context keys and toasts in the
//! footer. Views inside the frames never repeat them.
use super::{history, keymap, layout::padded, output, source, theme, tree};
use crate::app::{App, HistoryFocus, Pane, View};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{
        Block, BorderType, Borders, Clear, Padding, Paragraph, Scrollbar, ScrollbarOrientation,
        ScrollbarState, Wrap,
    },
};
use robotrun_core::{
    environments::{ActiveEnvironment, EnvReason, Probe},
    execution::{Scope, results::Status},
    history::HistoryEntry,
    protocol::FilterField,
    session::Verdict,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// ---- shared pieces ----

/// A pane frame: rounded, accent when focused, muted otherwise.
pub fn pane(focused: bool) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme::border(focused))
}

/// A scrollbar on the frame's right border beside `content` (a frame's
/// `Block::inner`), when `total` rows overflow the `viewport` shown from `offset`.
pub fn scrollbar(
    frame: &mut Frame<'_>,
    content: Rect,
    offset: usize,
    viewport: usize,
    total: usize,
    focused: bool,
) {
    if total <= viewport || content.height == 0 || viewport == 0 {
        return;
    }
    let track = Rect {
        x: content.right(),
        width: 1,
        ..content
    };
    if !frame.area().contains(track.as_position()) {
        return;
    }
    let mut state = ScrollbarState::new(total - viewport + 1)
        .position(offset.min(total - viewport))
        .viewport_content_length(viewport);
    let bar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
        .begin_symbol(None)
        .end_symbol(None)
        .track_symbol(Some("│"))
        .track_style(theme::border(focused))
        .thumb_symbol("┃")
        .thumb_style(if focused {
            theme::accent()
        } else {
            theme::text()
        });
    frame.render_stateful_widget(bar, track, &mut state);
}

/// An empty state: one centred dim line, with an optional key hint
/// (`key`, `what it does`).
pub fn empty(frame: &mut Frame<'_>, area: Rect, text: &str, hint: Option<(&str, &str)>) {
    if area.is_empty() {
        return;
    }
    let mut spans = vec![Span::styled(text.to_owned(), theme::dim())];
    if let Some((key, what)) = hint {
        spans.push(Span::styled(" · ", theme::dim()));
        spans.push(theme::keycap(key));
        spans.push(Span::styled(format!(" {what}"), theme::dim()));
    }
    let line = Line::from(spans).centered();
    let height = if line.width() > usize::from(area.width) {
        2
    } else {
        1
    };
    let rect = Rect {
        y: area.y + area.height.saturating_sub(height) / 2,
        height: height.min(area.height),
        ..area
    };
    frame.render_widget(Paragraph::new(line).wrap(Wrap { trim: true }), rect);
}

/// Recede everything in `area`, so a modal reads as the only active surface.
pub fn dim_background(frame: &mut Frame<'_>, area: Rect) {
    let area = area.intersection(frame.area());
    let buffer = frame.buffer_mut();
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buffer[(x, y)];
            cell.fg = theme::MUTED;
            cell.bg = ratatui::style::Color::Reset;
            cell.modifier = Modifier::DIM;
        }
    }
}

/// A title set into a top or bottom border after a short rule: `╭─ Title ─`.
pub fn lead(line: Line<'static>, border: Style) -> Line<'static> {
    let mut spans = vec![Span::styled("─", border)];
    spans.extend(line.spans);
    Line::from(spans)
}
/// A right-aligned title, a short rule before the corner: `─ 2 selected ─╮`.
pub fn trail(line: Line<'static>, border: Style) -> Line<'static> {
    let mut line = line;
    line.spans.push(Span::styled("─", border));
    line.right_aligned()
}

/// A modal's frame: rounded accent border, bold accent title.
pub fn modal_block(title: impl Into<String>) -> Block<'static> {
    let border = theme::fg(theme::accent_color());
    Block::default()
        .title(lead(
            Line::styled(format!(" {} ", title.into()), theme::accent()),
            border,
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme::fg(theme::accent_color()))
        .style(theme::text())
        .padding(Padding::horizontal(1))
}

/// Open a modal of at most `width` × `height` in `screen` (which is dimmed
/// first), centred below its first row so the header stays readable;
/// returns the block's inner area.
pub fn modal(
    frame: &mut Frame<'_>,
    screen: Rect,
    width: u16,
    height: u16,
    block: Block<'_>,
) -> Rect {
    dim_background(frame, screen);
    let room = if screen.height >= 4 {
        Rect {
            y: screen.y + 1,
            height: screen.height - 2,
            ..screen
        }
    } else {
        screen
    };
    let width = width
        .min(room.width.saturating_sub(2))
        .max(room.width.min(10));
    let rect = super::layout::centered(room, width, height);
    frame.render_widget(Clear, rect);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    inner
}

/// `✓ 8  ✗ 2  ↷ 1`: the aggregate counts. A glyph never touches its number:
/// Nerd Font glyphs draw wider than their cell and would cover it. Zero
/// counts are left out everywhere (the header as in History rows), so
/// `✓8 ✗0 ↷0` reads `✓ 8`. With `placeholder` (the header) a dim `✓ 0` stands in when every count is zero
/// (a run that has not finished a test yet, or a run that found none), so
/// the aggregate keeps its place instead of vanishing; elsewhere nothing shows.
pub fn counts(
    app: &App,
    (pass, fail, skip): (usize, usize, usize),
    placeholder: bool,
) -> Vec<Span<'static>> {
    let icons = theme::icons(app.tui.icons);
    let mut spans = vec![];
    for (count, glyph, color) in [
        (pass, icons.pass, theme::PASS),
        (fail, icons.fail, theme::FAIL),
        (skip, icons.skip, theme::SKIP),
    ] {
        if count == 0 {
            continue;
        }
        if !spans.is_empty() {
            spans.push(Span::raw("  "));
        }
        let style = if color == theme::FAIL {
            theme::bold(color)
        } else {
            theme::fg(color)
        };
        spans.push(Span::styled(format!("{glyph} {count}"), style));
    }
    if spans.is_empty() && placeholder {
        spans.push(Span::styled(format!("{} 0", icons.pass), theme::dim()));
    }
    spans
}

/// `3.2s`, `1m 05s`, `2h 03m`.
pub fn duration(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    if seconds < 60 {
        format!("{:.1}s", elapsed.as_secs_f64())
    } else if seconds < 3600 {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{}h {:02}m", seconds / 3600, seconds % 3600 / 60)
    }
}

/// `just now`, `5m ago`, `2h ago`, `3d ago`.
pub fn ago(then: SystemTime, now: SystemTime) -> String {
    let seconds = now.duration_since(then).unwrap_or_default().as_secs();
    match seconds {
        0..45 => "just now".into(),
        45..3600 => format!("{}m ago", (seconds / 60).max(1)),
        3600..86400 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86400),
    }
}

/// When a run started: the scan's time, else the sidecar's.
pub fn started(entry: &HistoryEntry) -> Option<SystemTime> {
    entry.started.or_else(|| {
        let ms = entry.meta.as_ref()?.start_unix_ms;
        (ms > 0).then(|| UNIX_EPOCH + Duration::from_millis(ms))
    })
}

/// A run's verdict as a pill label and color.
pub fn verdict(verdict: Verdict) -> Option<(&'static str, ratatui::style::Color)> {
    Some(match verdict {
        Verdict::Passed => ("PASSED", theme::PASS),
        Verdict::Failed => ("FAILED", theme::FAIL),
        Verdict::Cancelled => ("CANCELLED", theme::SKIP),
        Verdict::ExecutionError => ("ERROR", theme::FAIL),
        Verdict::Running | Verdict::Idle => return None,
    })
}

fn width(spans: &[Span<'_>]) -> usize {
    spans.iter().map(Span::width).sum()
}

/// `text` cut to `room` cells, ending in `…` when cut.
pub fn truncate(text: &str, room: usize) -> String {
    if Span::raw(text).width() <= room {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = Span::raw(c.to_string()).width();
        if used + w + 1 > room {
            break;
        }
        out.push(c);
        used += w;
    }
    if room > 0 {
        out.push('…');
    }
    out
}

// ---- header ----

/// How much the header leaves out to fit (0 = everything).
const HEADER_LEVELS: u8 = 11;
/// The last level that shows the environment chip (its name alone by then).
const LAST_CHIP_LEVEL: u8 = 7;
/// The fewest cells a shortened environment name keeps before the chip goes.
const CHIP_NAME_MIN: usize = 8;

/// `text` in at most `room` cells: its start and end around a `…`.
pub fn middle_ellipsis(text: &str, room: usize) -> String {
    if Span::raw(text).width() <= room {
        return text.to_owned();
    }
    if room == 0 {
        return String::new();
    }
    let cell = |c: char| Span::raw(c.to_string()).width();
    let tail_room = (room - 1) / 2;
    let head_room = room - 1 - tail_room;
    let mut head = String::new();
    let mut used = 0;
    for c in text.chars() {
        if used + cell(c) > head_room {
            break;
        }
        used += cell(c);
        head.push(c);
    }
    let mut tail = vec![];
    let mut used = 0;
    for c in text.chars().rev() {
        if used + cell(c) > tail_room {
            break;
        }
        used += cell(c);
        tail.push(c);
    }
    head.push('…');
    head.extend(tail.into_iter().rev());
    head
}

/// The chip with its name (the second span) shortened to fit `spare` cells,
/// unless that leaves too little of the name to recognise.
fn shortened_chip(mut chip: Vec<Span<'static>>, spare: usize) -> Option<Vec<Span<'static>>> {
    let name = chip.get(1)?;
    let others = width(&chip) - name.width();
    let room = spare.checked_sub(others)?;
    if room < CHIP_NAME_MIN {
        return None;
    }
    let short = middle_ellipsis(&name.content, room);
    chip[1] = Span::styled(short, name.style);
    Some(chip)
}

pub fn header(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let room = usize::from(area.width);
    let mut chosen = None;
    for level in 0..HEADER_LEVELS {
        let (left, chip, right) = header_parts(app, level);
        let chip_room = if width(&chip) > 0 {
            width(&chip) + 4
        } else {
            0
        };
        let gap = if width(&right) > 0 { 2 } else { 0 };
        if width(&left) + chip_room + gap + width(&right) <= room || level + 1 == HEADER_LEVELS {
            chosen = Some((left, chip, right));
            break;
        }
        // The next level drops the chip: first try its name shortened.
        if level == LAST_CHIP_LEVEL && !chip.is_empty() {
            let spare = room.saturating_sub(width(&left) + 4 + gap + width(&right));
            if let Some(chip) = shortened_chip(chip, spare) {
                chosen = Some((left, chip, right));
                break;
            }
        }
    }
    let Some((left, chip, right)) = chosen else {
        return;
    };
    let (lw, cw, rw) = (width(&left), width(&chip), width(&right));
    let mut spans = left;
    let mut used = lw;
    if cw > 0 && lw + cw + 4 + rw <= room {
        // Centred when that does not crowd either side.
        let lowest = lw + 2;
        let highest = room.saturating_sub(rw + 2 + cw);
        let x = (room.saturating_sub(cw) / 2).clamp(lowest, highest.max(lowest));
        spans.push(Span::raw(" ".repeat(x - used)));
        spans.extend(chip);
        used = x + cw;
    }
    if rw > 0 && used + rw < room {
        spans.push(Span::raw(" ".repeat(room - used - rw)));
        spans.extend(right);
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Left, centre chip and right of the header at a level of omission.
fn header_parts(
    app: &App,
    level: u8,
) -> (Vec<Span<'static>>, Vec<Span<'static>>, Vec<Span<'static>>) {
    let session = &app.session;
    let project = session.project();
    let icons = theme::icons(app.tui.icons);
    // Left: what the project is.
    let mut left = vec![Span::styled(
        format!(" {} robotrun", icons.logo),
        theme::special(),
    )];
    left.extend(build_badge(level));
    if level < 9 {
        let name = (project.root.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        left.push(Span::styled(format!("  {name}"), theme::bold(theme::FG)));
        if level < 6 {
            let tests = project.tests.len();
            left.push(Span::styled(" · ", theme::dim()));
            left.push(Span::styled(tests.to_string(), theme::info()));
            left.push(Span::styled(
                format!(" test{}", crate::app::plural(tests)),
                theme::muted(),
            ));
        }
        if level < 1 {
            let suites = project.suites.len();
            left.push(Span::styled(" · ", theme::dim()));
            left.push(Span::styled(suites.to_string(), theme::info()));
            left.push(Span::styled(
                format!(" suite{}", crate::app::plural(suites)),
                theme::muted(),
            ));
        }
        if session.refreshing() {
            left.push(Span::styled(" ↻", theme::muted()));
        }
    }
    let chip = if level < 8 {
        environment_chip(app, level)
    } else {
        vec![]
    };
    (left, chip, run_state(app, level))
}

/// Which build is running, after the logo: ` DEV ` on a development build
/// (kept until the very last level, so a dev build is never mistaken for a
/// release), then the version, which goes early when room is short.
fn build_badge(level: u8) -> Vec<Span<'static>> {
    use robotrun_core::build;
    let mut spans = vec![];
    if build::is_dev() && level + 1 < HEADER_LEVELS {
        spans.push(Span::raw(" "));
        spans.push(theme::pill("DEV", theme::YELLOW));
    }
    if level < 3 {
        spans.push(Span::styled(
            format!(" v{}", build::VERSION_LABEL),
            theme::muted(),
        ));
    }
    spans
}

/// `⬢ .venv · RF 7.1.1 · project`: what a run uses now.
fn environment_chip(app: &App, level: u8) -> Vec<Span<'static>> {
    let session = &app.session;
    let icons = theme::icons(app.tui.icons);
    let glyph = Span::styled(format!("{} ", icons.environment), theme::info());
    let (name, version, reason) = match session.environment() {
        ActiveEnvironment::Resolving => {
            return vec![glyph, Span::styled("resolving…", theme::muted())];
        }
        ActiveEnvironment::Environment {
            interpreter,
            reason,
        } => {
            let found = session.active_environment();
            let name = found.map_or_else(
                || app.display_path(interpreter),
                |environment| environment.name.clone(),
            );
            let version = match found.map(|environment| &environment.probe) {
                Some(Probe::Ready {
                    robot: Some(robot), ..
                }) => Some(format!("RF {robot}")),
                Some(Probe::Ready { robot: None, .. }) => Some("no robot".into()),
                Some(Probe::Pending) | None => None,
                Some(Probe::Failed(_)) => Some("probe failed".into()),
            };
            (name, version, *reason)
        }
        ActiveEnvironment::Command {
            program,
            python,
            reason,
        } => {
            let name = if *python {
                format!("{program} -m robot")
            } else {
                program.clone()
            };
            (name, None, *reason)
        }
    };
    let mut spans = vec![glyph, Span::styled(name, theme::bold(theme::FG))];
    if level < 4
        && let Some(version) = version
    {
        spans.push(Span::styled(" · ", theme::dim()));
        spans.push(Span::styled(version, theme::info()));
    }
    if level < 2 {
        spans.push(Span::styled(
            format!(" · {}", reason_label(reason)),
            theme::muted(),
        ));
    }
    if session.environment_warning().is_some() {
        spans.push(Span::styled(format!(" {}", icons.warning), theme::dim()));
    }
    spans
}

pub fn reason_label(reason: EnvReason) -> &'static str {
    match reason {
        EnvReason::Cli => "command line",
        EnvReason::Remembered => "remembered",
        EnvReason::Default => "default",
        EnvReason::Project => "project",
        EnvReason::Active => "active",
        EnvReason::Path => "PATH",
        EnvReason::Picked => "picked",
    }
}

/// How long the viewed run took, or has been running; `None` when its record
/// does not say.
pub fn viewed_elapsed(app: &App) -> Option<Duration> {
    let session = &app.session;
    match session.viewed() {
        Some(entry) if !session.run().active() => (entry.meta.as_ref())
            .and_then(|meta| meta.elapsed_ms)
            .map(Duration::from_millis),
        _ => Some(session.elapsed(app.clock.now())),
    }
}

/// The header's right: the one home of the viewed run's state.
fn run_state(app: &App, level: u8) -> Vec<Span<'static>> {
    let session = &app.session;
    let now = app.clock.now();
    let (pass, fail, skip, planned) = session.progress();
    if session.run().active() {
        let elapsed = session.elapsed(now);
        let done = pass + fail + skip;
        let mut spans = vec![];
        // An automatic rerun of failures says which one it is.
        let attempt = session.rerun_attempt();
        if attempt > 0 && level < 8 {
            spans.push(Span::styled(
                format!("rerun {attempt}/{}  ", session.rerun_failed().max(attempt)),
                theme::bold(theme::SKIP),
            ));
        }
        spans.push(Span::styled(theme::spinner(elapsed), theme::accent()));
        let gauge = match level {
            0..3 => 16,
            3..5 => 8,
            _ => 0,
        };
        if gauge > 0 {
            spans.push(Span::raw(" "));
            spans.extend(gauge_spans(
                (pass, fail, skip),
                planned.max(done),
                gauge,
                elapsed,
            ));
        }
        spans.push(Span::styled(
            format!(" {done}/{}", planned.max(done)),
            theme::info(),
        ));
        if level < 9 {
            spans.push(Span::raw("  "));
            spans.extend(counts(app, (pass, fail, skip), true));
        }
        if level < 7 {
            spans.push(Span::styled(
                format!("  {}", duration(elapsed)),
                theme::info(),
            ));
        }
        spans.push(Span::raw(" "));
        return spans;
    }
    if session.results_reset() {
        return vec![Span::styled("results cleared · H history ", theme::dim())];
    }
    let verdict = session.viewed_verdict();
    if verdict == Verdict::Idle {
        return vec![Span::styled(
            if session.history().is_empty() {
                "no runs yet "
            } else {
                "no run viewed · H history "
            },
            theme::dim(),
        )];
    }
    let viewed = session.viewed();
    let mut spans = counts(app, (pass, fail, skip), true);
    if level < 7
        && let Some(elapsed) = viewed_elapsed(app)
    {
        spans.push(Span::styled(" · ", theme::dim()));
        spans.push(Span::styled(duration(elapsed), theme::info()));
    }
    let latest = session.history().first().map(|entry| entry.id.as_str());
    if let Some(entry) = viewed
        && latest != Some(entry.id.as_str())
        && level < 5
        && let Some(then) = started(entry)
    {
        spans.push(Span::styled(
            format!(" · {}", ago(then, app.clock.wall())),
            theme::dim(),
        ));
    }
    if let Some((label, color)) = self::verdict(verdict) {
        spans.push(Span::raw("  "));
        spans.push(theme::pill(label, color));
    }
    spans.push(Span::raw(" "));
    spans
}

/// `━━━━━━╸──────`: done tests split by status hue, then what is left.
pub fn gauge_spans(
    (pass, fail, skip): (usize, usize, usize),
    planned: usize,
    width: usize,
    elapsed: Duration,
) -> Vec<Span<'static>> {
    let total = planned.max(1);
    // Full only when every test is done: rounding up must not finish it early.
    let edge = |count: usize| {
        let most = if count < total {
            width.saturating_sub(1)
        } else {
            width
        };
        (count * width).div_ceil(total).min(most)
    };
    let mut spans = vec![];
    let mut used = 0;
    let mut done = 0;
    for (count, color) in [
        (pass, theme::PASS),
        (fail, theme::FAIL),
        (skip, theme::SKIP),
    ] {
        done += count;
        let end = edge(done).max(used);
        if end > used {
            spans.push(Span::styled("━".repeat(end - used), theme::fg(color)));
            used = end;
        }
    }
    spans.extend(gauge_rest(used, width, elapsed));
    spans
}

/// The gauge of `gauge_spans`, each cell in the hue of the tests that ran
/// there: a failure stays where it happened.
pub fn gauge_of_cells(cells: &[Status], width: usize, elapsed: Duration) -> Vec<Span<'static>> {
    let mut spans: Vec<_> = (cells.chunk_by(|a, b| a == b))
        .map(|part| {
            let color = match part[0] {
                Status::Pass => theme::PASS,
                Status::Fail => theme::FAIL,
                Status::Skip => theme::SKIP,
            };
            Span::styled("━".repeat(part.len()), theme::fg(color))
        })
        .collect();
    spans.extend(gauge_rest(cells.len(), width, elapsed));
    spans
}

/// What is left of a gauge after its `used` cells.
fn gauge_rest(used: usize, width: usize, elapsed: Duration) -> Vec<Span<'static>> {
    let mut spans = vec![];
    if used < width {
        // The leading edge pulses, so a long test still reads as alive.
        let pulse = (elapsed.as_millis() / 400).is_multiple_of(2);
        spans.push(Span::styled(
            "╸",
            if pulse {
                theme::accent()
            } else {
                theme::muted()
            },
        ));
        spans.push(Span::styled("─".repeat(width - used - 1), theme::dim()));
    }
    spans
}

// ---- footer ----

/// A toast's text in `room` cells. An info toast is a head and ` · `
/// asides (`1 failed · F reruns failures · H history`); the asides name
/// what is next, which the footer's keys also offer, so when the whole
/// text does not fit they all go before anything is cut with `…`: the
/// toast says everything or just its head (`1 failed`), never half its
/// hints. An error is cut instead: its tail is the reason.
pub fn toast_text(text: &str, error: bool, room: usize) -> String {
    let text = match text.split_once(" · ") {
        Some((head, _)) if !error && Span::raw(text).width() > room => head,
        _ => text,
    };
    truncate(text, room)
}

pub fn footer(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let room = usize::from(area.width);
    let mode = app.mode();
    let pill_color = mode_color(mode);
    let mut spans = vec![Span::raw(" "), theme::pill(mode, pill_color)];
    let mut used = width(&spans);
    let bindings = keymap::footer(app);
    let is_help = |binding: &keymap::Binding| binding.action == keymap::Action::OpenHelp;
    let help = bindings.iter().copied().find(|binding| is_help(binding));
    let keys: Vec<&keymap::Binding> = (bindings.iter().copied())
        .filter(|binding| !is_help(binding))
        .collect();
    let chip = |binding: &keymap::Binding| {
        [
            Span::raw("  "),
            theme::keycap(&binding.hint()),
            Span::styled(format!(" {}", binding.label_for(app)), theme::muted()),
        ]
    };
    let reserve = help.map_or(0, |binding| width(&chip(binding)));
    const GAP: usize = 2;
    // The two most important keys come before the toast; the toast keeps
    // at most half the row; the other keys take what is left.
    let first: usize = keys
        .iter()
        .take(2)
        .map(|binding| width(&chip(binding)))
        .sum();
    let toast = app.toast.as_ref().map(|toast| {
        let budget = (room / 2).min(room.saturating_sub(used + first + reserve + GAP));
        let text = toast_text(&toast.text, toast.error, budget.saturating_sub(1));
        let style = if toast.error {
            theme::bold(theme::FAIL)
        } else if app.clock.now().saturating_duration_since(toast.at)
            >= crate::app::TOAST.saturating_sub(Duration::from_secs(1))
        {
            theme::dim()
        } else {
            theme::text()
        };
        Span::styled(format!("{text} "), style)
    });
    let toast_width = toast.as_ref().map_or(0, |toast| {
        if toast.content.trim().is_empty() {
            0
        } else {
            toast.width()
        }
    });
    // At least `GAP` columns separate the keys from the toast.
    let gap = if toast_width > 0 { GAP } else { 0 };
    let budget = room.saturating_sub(toast_width + gap + reserve);
    for binding in keys {
        let pieces = chip(binding);
        if used + width(&pieces) > budget {
            break;
        }
        used += width(&pieces);
        spans.extend(pieces);
    }
    if let Some(binding) = help
        && used + reserve + toast_width + gap <= room
    {
        spans.extend(chip(binding));
        used += reserve;
    }
    if let Some(toast) = toast
        && toast_width > 0
        && used + toast_width + GAP <= room
    {
        spans.push(Span::raw(" ".repeat(room - used - toast_width)));
        spans.push(toast);
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// The footer's mode pill, one hue per mode as a modal editor's statusline:
/// where you are reads from the corner of the eye.
pub fn mode_color(mode: &str) -> ratatui::style::Color {
    match mode {
        "CANCEL" | "DELETE" => theme::FAIL,
        "SOURCE" | "HELP" => theme::CYAN,
        "OUTPUT" => theme::PASS,
        "HISTORY" => theme::MAGENTA,
        "MONITOR" => theme::INFO,
        "REVIEW" | "FILTERS" | "SEARCH" | "ENVIRONMENT" => theme::KEY,
        _ => theme::accent_color(),
    }
}

// ---- explorer ----

pub fn scope_label(scope: Scope) -> &'static str {
    match scope {
        Scope::SelectedMatching => "selected matching",
        Scope::Selected => "selected",
        Scope::Matching => "all matching",
        Scope::Project => "project",
    }
}

/// The explorer frame: title, selection count, scope and filters in its
/// border; the tree inside.
pub fn explorer(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let focused = !app.detail_focus;
    let session = &app.session;
    let border = theme::border(focused);
    let mut block = pane(focused).title(lead(
        Line::styled(" Explorer ", theme::title(focused)),
        border,
    ));
    let selected = session.selected().len();
    if selected > 0 && area.width >= 26 {
        block = block.title(trail(
            Line::from(vec![
                Span::styled(format!(" {selected}"), theme::bold(theme::KEY)),
                Span::styled(" selected ", theme::muted()),
            ]),
            border,
        ));
    }
    let bottom = explorer_bottom(app, usize::from(area.width).saturating_sub(5));
    block = block.title_bottom(lead(bottom, border));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    app.regions.explorer = Some(area);
    let mut body = inner;
    if let Some(error) = app.session.filter_error() {
        // A broken draft explains itself above the matches it kept.
        let text = format!(" Invalid filter: {error} · showing previous valid matches");
        let rows = if Span::raw(text.as_str()).width() > usize::from(inner.width) {
            2
        } else {
            1
        }
        .min(inner.height);
        let message = Rect {
            height: rows,
            ..inner
        };
        frame.render_widget(
            Paragraph::new(Line::styled(text, theme::fg(theme::FAIL))).wrap(Wrap { trim: false }),
            message,
        );
        body = Rect {
            y: inner.y + rows,
            height: inner.height - rows,
            ..inner
        };
    }
    tree::render(frame, app, body);
}

/// `run selected matching · tags: smoke · search: login` and, while the
/// search is edited, its text with a caret.
fn explorer_bottom(app: &App, room: usize) -> Line<'static> {
    let session = &app.session;
    let filter = session.filter();
    let editing = app.view == View::Explorer && app.input == Some(FilterField::Search);
    let mut spans = vec![
        Span::styled(" run ", theme::muted()),
        Span::styled(
            scope_label(session.scope()).to_owned(),
            theme::fg(theme::SPECIAL),
        ),
    ];
    for (label, value, field) in [
        ("tags", &filter.expression, FilterField::Expression),
        ("search", &filter.search, FilterField::Search),
        ("suite", &filter.suite, FilterField::Suite),
        ("dir", &filter.directory, FilterField::Directory),
    ] {
        let edited = editing && field == FilterField::Search;
        if value.is_empty() && !edited {
            continue;
        }
        spans.push(Span::styled(format!(" · {label}: "), theme::muted()));
        spans.push(Span::styled(value.clone(), theme::bold(theme::INFO)));
        if edited {
            spans.push(Span::styled("▏", theme::accent()));
        }
    }
    spans.push(Span::raw(" "));
    if width(&spans) > room {
        // The edited search must stay visible: keep the line's end.
        let text: String = spans.iter().map(|span| span.content.as_ref()).collect();
        let keep: String = if editing {
            let chars: Vec<char> = text.chars().collect();
            let skip = chars.len().saturating_sub(room.saturating_sub(1));
            format!("…{}", chars[skip..].iter().collect::<String>())
        } else {
            truncate(&text, room)
        };
        return Line::styled(keep, theme::muted());
    }
    Line::from(spans)
}

// ---- detail ----

/// The detail frame: tabs in the top border, the tab's badge at its right,
/// the tab's view inside.
pub fn detail(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let focused = app.detail_focus;
    let badge = match app.pane {
        Pane::Source => None,
        Pane::Output => {
            let run = app.session.run();
            (!run.logs.is_empty() || run.active()).then_some(
                if app.follow_output {
                    "following"
                } else {
                    "paused"
                }
                .to_owned(),
            )
        }
        Pane::History => {
            let runs = app.session.history().len();
            (runs > 0).then(|| format!("{runs} run{}", crate::app::plural(runs)))
        }
    };
    let border = theme::border(focused);
    let (tabs, spots) = tabs(app, area.width);
    // The title starts after the corner and `lead`'s rule.
    let start = area.x.saturating_add(2);
    let end = area.right().saturating_sub(1);
    app.regions.detail = Some((area, app.pane));
    app.regions.tabs = (spots.into_iter())
        .filter_map(|(offset, width, pane)| {
            let x = start.saturating_add(offset);
            let width = width.min(end.saturating_sub(x));
            (width > 0).then_some((Rect::new(x, area.y, width, 1), pane))
        })
        .collect();
    let mut block = pane(focused).title(lead(tabs, border));
    if let Some(badge) = badge
        && area.width >= 50
    {
        let style = match badge.as_str() {
            "paused" => theme::fg(theme::KEY),
            _ => theme::info(),
        };
        block = block.title(trail(Line::styled(format!(" {badge} "), style), border));
    }
    let inner = block.inner(area);
    frame.render_widget(block, area);
    match app.pane {
        Pane::Source => source::render(frame, app, inner),
        Pane::Output => output::render(frame, app, inner),
        Pane::History => history::render(frame, app, inner),
    }
}

/// `1 Source ─ 2 Output ─ 3 History`; narrow frames keep the active label
/// only. Also where each tab's label is: (offset in the line, width, tab).
fn tabs(app: &App, area_width: u16) -> (Line<'static>, Vec<(u16, u16, Pane)>) {
    let focused = app.detail_focus;
    let full = area_width >= 40;
    let mut spans = vec![];
    let mut spots = vec![];
    for (at, pane) in Pane::ALL.into_iter().enumerate() {
        if at > 0 {
            spans.push(Span::styled("─", theme::border(focused)));
        }
        let active = pane == app.pane;
        let label = if full || active {
            format!("{} {}", pane.key(), pane.label())
        } else {
            pane.key().to_string()
        };
        // The active tab is a filled tab when the pane has focus. Every
        // label keeps a space each side, so focus never moves the tabs.
        let label = format!(" {label} ");
        let style = match (active, focused) {
            (true, true) => theme::chip(theme::accent_color()),
            (true, false) => theme::bold(theme::accent_color()),
            (false, _) => theme::muted(),
        };
        let offset = u16::try_from(width(&spans)).unwrap_or(u16::MAX);
        let label = Span::styled(label, style);
        let label_width = u16::try_from(label.width()).unwrap_or(u16::MAX);
        spots.push((offset, label_width, pane));
        spans.push(label);
    }
    (Line::from(spans), spots)
}

/// Whether the detail shows History's list (else its detail) with the keys.
pub fn history_list_focused(app: &App) -> bool {
    app.detail_focus && app.pane == Pane::History && app.history.focus == HistoryFocus::List
}

/// One labelled field of a dialog: `Label      value`.
pub fn field(label: &str, value: impl Into<String>) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<11}"), theme::muted()),
        Span::styled(value.into(), theme::text()),
    ])
}

/// A dialog button: the key as a pill, then its action.
pub fn button(
    key: &str,
    label: impl Into<String>,
    color: ratatui::style::Color,
) -> Vec<Span<'static>> {
    vec![
        theme::pill(key, color),
        Span::styled(format!(" {}", label.into()), theme::bold(color)),
    ]
}

/// Content padding of a frame's inner area, for prose views.
pub fn content(inner: Rect) -> Rect {
    padded(inner)
}

/// Style for text in a row that a run leaves out.
pub fn faded(style: Style) -> Style {
    style.add_modifier(Modifier::DIM)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_and_ages_read_at_a_glance() {
        assert_eq!(duration(Duration::from_millis(3240)), "3.2s");
        assert_eq!(duration(Duration::from_secs(65)), "1m 05s");
        assert_eq!(duration(Duration::from_secs(7380)), "2h 03m");
        let now = UNIX_EPOCH + Duration::from_secs(1_000_000);
        let at = |seconds| now - Duration::from_secs(seconds);
        assert_eq!(ago(at(10), now), "just now");
        assert_eq!(ago(at(300), now), "5m ago");
        assert_eq!(ago(at(7200), now), "2h ago");
        assert_eq!(ago(at(3 * 86400), now), "3d ago");
        assert_eq!(ago(now + Duration::from_secs(5), now), "just now");
    }

    #[test]
    fn a_long_environment_name_is_shortened_in_the_middle_before_it_goes() {
        assert_eq!(middle_ellipsis("short", 10), "short");
        assert_eq!(
            middle_ellipsis("/opt/pythons/3.12/bin/python", 15),
            "/opt/py…/python"
        );
        assert_eq!(middle_ellipsis("abcdef", 1), "…");
        assert_eq!(middle_ellipsis("abcdef", 0), "");
        use crate::testing::{finish, result, results, root, small_project, start};
        use robotrun_core::{config::Config, execution::results::Status, session::Session};
        let python = format!("/opt/{}/bin/python3", "very-long-directory-name/".repeat(4));
        let config = Config {
            python: Some(python.clone()),
            executable_override: true,
            ..Config::default()
        };
        let (_directory, root) = root();
        let project = small_project(&root, &crate::testing::NAMES);
        let mut app = App::new(Session::new(project, config, true));
        start(&mut app, "sub/");
        let tests = (crate::testing::NAMES.iter())
            .zip([Status::Pass, Status::Fail, Status::Skip])
            .map(|(name, status)| result(&format!("Project.Suite.{name}"), status))
            .collect();
        finish(&mut app, results(tests));
        for width in [120, 100] {
            let header =
                crate::testing::rows(&crate::testing::draw(&mut app, width, 30))[0].clone();
            // The verdict and counts stay; the chip keeps both ends of its name.
            assert!(header.contains("FAILED"), "{header}");
            assert!(header.contains("⬢ /opt/"), "{header}");
            assert!(header.contains("…"), "{header}");
            assert!(header.contains("python3 -m robot"), "{header}");
        }
    }

    #[test]
    fn truncation_marks_what_it_cut() {
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("a longer text", 6), "a lon…");
        assert_eq!(truncate("x", 0), "");
    }

    #[test]
    fn a_toast_drops_its_asides_before_it_is_cut() {
        let text = "1 failed · F reruns failures · H history";
        assert_eq!(toast_text(text, false, 60), text);
        assert_eq!(toast_text(text, false, 39), "1 failed");
        assert_eq!(toast_text(text, false, 20), "1 failed");
        assert_eq!(toast_text(text, false, 5), "1 fa…");
        // An error keeps its reason as far as it fits.
        let error = "Deleted 2 runs · 1 failed: permission denied";
        assert_eq!(
            toast_text(error, true, 30),
            "Deleted 2 runs · 1 failed: pe…"
        );
    }
}
