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
//!   `DeleteConfirm` contexts): `Enter`/`Esc`, `y`/`Enter`/`n`/`Esc`.
//! - Per-run counts in rows are History content (ADR 0002 §7): use
//!   `chrome::counts(.., false)` so zeros are left out and the header's
//!   aggregate string is not reproduced by accident.
//! - Never read files while drawing: results come from `HistoryEntry::results`
//!   (`Loaded`); the core loads them on `FocusRun`/`ViewRun`.
use super::{chrome, layout::padded, theme};
use crate::app::{App, HistoryFocus, plural};
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::Paragraph,
};
use robotrun_core::{
    execution::{PlanKind, results::Status},
    history::{HistoryEntry, Loaded},
    session::Verdict,
};

/// An entry's verdict: its sidecar's, else what its results show.
pub fn entry_verdict(entry: &HistoryEntry) -> Verdict {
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

pub fn render(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    if area.is_empty() {
        return;
    }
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
        let rows = (entries as u16).clamp(1, (area.height * 2 / 5).max(3));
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
        list_rows(frame, app, list, focused && list_focus);
    }
    if !detail.is_empty() {
        detail_rows(frame, app, detail, focused && !list_focus);
    }
}

fn list_rows(frame: &mut Frame<'_>, app: &App, area: Rect, focused: bool) {
    let session = &app.session;
    let icons = theme::icons(app.tui.icons);
    let history = session.history();
    let height = usize::from(area.height);
    let cursor = app.history.cursor.min(history.len().saturating_sub(1));
    let offset = cursor.saturating_sub(height.saturating_sub(1));
    let viewed = session.viewed().map(|entry| entry.id.as_str());
    let now = app.clock.wall();
    let width = usize::from(area.width);
    let mut lines = vec![];
    for (row, entry) in history.iter().enumerate().skip(offset).take(height) {
        let verdict = entry_verdict(entry);
        let merged = !entry.merged_from().is_empty();
        let marked = app.history.marks.contains(&entry.id);
        let mut spans = vec![
            Span::raw(" "),
            if viewed == Some(entry.id.as_str()) {
                Span::styled(icons.viewed, theme::accent())
            } else {
                Span::raw(" ")
            },
            Span::raw(" "),
            if marked {
                Span::styled(icons.selected, theme::accent())
            } else {
                Span::raw(" ")
            },
            Span::raw(" "),
        ];
        let (label, color) = chrome::verdict(verdict).unwrap_or(("…", theme::MUTED));
        let glyph = if entry.broken.is_some() {
            icons.warning
        } else if merged {
            icons.merge
        } else {
            match verdict {
                Verdict::Passed => icons.pass,
                Verdict::Failed => icons.fail,
                Verdict::Cancelled => icons.skip,
                Verdict::ExecutionError => icons.warning,
                _ => icons.idle,
            }
        };
        spans.push(Span::styled(glyph, theme::bold(color)));
        let when = chrome::started(entry).map_or_else(String::new, |at| chrome::ago(at, now));
        spans.push(Span::styled(format!(" {label:<9}"), theme::bold(color)));
        spans.push(Span::styled(format!(" {when:>9}"), theme::muted()));
        if let Some(broken) = &entry.broken {
            spans.push(Span::styled(format!("   {broken}"), theme::fg(theme::FAIL)));
        } else {
            let counts = entry_counts(entry)
                .map_or_else(Vec::new, |counts| chrome::counts(app, counts, false));
            let counts_width: usize = counts.iter().map(Span::width).sum();
            spans.push(Span::raw("   "));
            spans.extend(counts);
            spans.push(Span::raw(" ".repeat(12usize.saturating_sub(counts_width))));
            let elapsed = (entry.meta.as_ref())
                .and_then(|meta| meta.elapsed_ms)
                .map(|ms| chrome::duration(std::time::Duration::from_millis(ms)))
                .unwrap_or_default();
            spans.push(Span::styled(format!("{elapsed:>7}"), theme::muted()));
            if let Some(meta) = &entry.meta {
                let mut about = if merged {
                    format!("merge of {}", entry.merged_from().len())
                } else {
                    meta.scope.clone()
                };
                if let Some(environment) = &meta.environment {
                    about.push_str(&format!(" · {}", environment.name));
                }
                // Room for the scope after the columns, and for the pin.
                let used: usize = spans.iter().map(Span::width).sum();
                let room = width.saturating_sub(used + 3 + if entry.pinned() { 3 } else { 1 });
                if room >= 4 {
                    let about = chrome::truncate(&about, room);
                    spans.push(Span::styled(format!("   {about}"), theme::muted()));
                }
            }
        }
        let mut line = Line::from(spans);
        if entry.pinned() {
            let used = line.width();
            let pin = Span::styled(icons.pin, theme::accent());
            if used + 2 < width {
                line.spans.push(Span::raw(" ".repeat(width - used - 2)));
                line.spans.push(pin);
            }
        }
        let cursor = (row == cursor).then_some(focused);
        lines.push(theme::row(line, width, cursor, None));
    }
    frame.render_widget(Paragraph::new(lines), area);
    chrome::scrollbar(frame, area, offset, height, history.len(), focused);
}

/// The cursor's run: what it was, its results by suite, its artifacts.
fn detail_rows(frame: &mut Frame<'_>, app: &mut App, area: Rect, focused: bool) {
    let content = padded(area);
    let width = usize::from(content.width);
    let Some(entry) = app.history_cursor_entry() else {
        return;
    };
    let icons = theme::icons(app.tui.icons);
    let mut lines = vec![];
    let mut title = vec![Span::styled(entry.id.clone(), theme::bold(theme::FG))];
    if let Some(meta) = &entry.meta
        && !meta.scope.is_empty()
    {
        title.push(Span::styled(format!(" · {}", meta.scope), theme::muted()));
    }
    lines.push(Line::from(title));
    if !entry.merged_from().is_empty() {
        lines.push(Line::styled(
            format!("merge of {} (oldest first):", entry.merged_from().len()),
            theme::muted(),
        ));
        lines.push(Line::styled(
            format!("  {}", entry.merged_from().join(", ")),
            theme::dim(),
        ));
    }
    if let Some(environment) = entry
        .meta
        .as_ref()
        .and_then(|meta| meta.environment.as_ref())
    {
        let mut text = format!("{} {}", icons.environment, environment.name);
        if let Some(python) = &environment.python {
            text.push_str(&format!(" · Python {python}"));
        }
        if let Some(robot) = &environment.robot {
            text.push_str(&format!(" · RF {robot}"));
        }
        lines.push(Line::styled(text, theme::muted()));
    }
    if let Some(broken) = &entry.broken {
        lines.push(Line::styled(
            format!("{} {broken}", icons.warning),
            theme::fg(theme::FAIL),
        ));
    }
    if !entry.missing_sources.is_empty() {
        lines.push(Line::styled(
            format!(
                "sources no longer kept: {}",
                entry.missing_sources.join(", ")
            ),
            theme::dim(),
        ));
    }
    lines.push(Line::raw(""));
    match &entry.results {
        Loaded::Ready(results) => {
            let failures_only = app.history.failures_only;
            let mut suite = None;
            let mut shown = 0;
            for test in &results.tests {
                if failures_only && test.status != Status::Fail {
                    continue;
                }
                shown += 1;
                let parent = test
                    .long_name
                    .rsplit_once('.')
                    .map_or("", |(parent, _)| parent);
                if suite != Some(parent) {
                    suite = Some(parent);
                    lines.push(Line::styled(
                        parent.replace('.', " › "),
                        theme::bold(theme::FG),
                    ));
                }
                let color = theme::status_color(test.status);
                let time = test
                    .elapsed
                    .map(|elapsed| format!("{:.2}s", elapsed.as_secs_f64()));
                // The name gives way to the duration column.
                let room = width.saturating_sub(4 + time.as_ref().map_or(0, |time| time.len() + 2));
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
                    spans.push(Span::styled(time, theme::dim()));
                }
                lines.push(Line::from(spans));
                for text in super::source::wrap(test.message.trim(), width.saturating_sub(4)) {
                    if !text.is_empty() {
                        let style = match test.status {
                            Status::Pass => theme::muted(),
                            _ => theme::fg(color),
                        };
                        lines.push(Line::styled(format!("    {text}"), style));
                    }
                }
            }
            if shown == 0 {
                lines.push(Line::styled(
                    if failures_only {
                        "No failed tests · x shows every test"
                    } else {
                        "No test results"
                    },
                    theme::dim(),
                ));
            }
        }
        Loaded::NotLoaded | Loaded::Loading => {
            lines.push(Line::styled("Loading results…", theme::dim()));
        }
        Loaded::Failed(error) => {
            for line in error.lines() {
                lines.push(Line::styled(line.to_owned(), theme::fg(theme::FAIL)));
            }
        }
    }
    lines.push(Line::raw(""));
    for (label, path, key) in [
        ("report", entry.report(), "o"),
        ("log", entry.log(), "O"),
        ("output", entry.output(), ""),
    ] {
        let mut spans = vec![
            Span::styled(format!("{label:<8}"), theme::muted()),
            Span::styled(app.display_path(&path), theme::text()),
        ];
        if !key.is_empty() {
            spans.push(Span::raw("  "));
            spans.push(theme::keycap(key));
        }
        lines.push(Line::from(spans));
    }
    let height = usize::from(area.height);
    let total = lines.len();
    app.history.detail_scroll = app.history.detail_scroll.min(total.saturating_sub(height));
    let visible: Vec<Line> = lines
        .into_iter()
        .skip(app.history.detail_scroll)
        .take(height)
        .collect();
    frame.render_widget(Paragraph::new(visible), content);
    chrome::scrollbar(
        frame,
        area,
        app.history.detail_scroll,
        height,
        total,
        focused,
    );
}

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
            super::source::wrap(&text, inner).len().max(1)
        })
        .sum();
    u16::try_from(rows + 3).unwrap_or(u16::MAX)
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
    for (at, id) in sources.iter().enumerate() {
        let mut spans = vec![
            Span::styled(format!("  {:>2}  ", at + 1), theme::muted()),
            Span::styled(id.clone(), theme::text()),
        ];
        if let Some(entry) = app.session.history_entry(id) {
            // Counts in a column, so the ages line up.
            let counts = entry_counts(entry)
                .map(|counts| chrome::counts(app, counts, false))
                .unwrap_or_default();
            let width: usize = counts.iter().map(Span::width).sum();
            spans.push(Span::raw("   "));
            spans.extend(counts);
            spans.push(Span::raw(" ".repeat(12usize.saturating_sub(width))));
            if let Some(at) = chrome::started(entry) {
                spans.push(Span::styled(
                    format!(" {:>8}", chrome::ago(at, now)),
                    theme::muted(),
                ));
            }
        }
        lines.push(Line::from(spans));
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        app.display_text(&plan.command_display()),
        theme::muted(),
    ));
    lines.push(Line::styled(
        format!("output  {}", app.display_path(&plan.output_dir)),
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
    let height = modal_height(&lines, 84, screen);
    let block = chrome::modal_block(format!(
        "Merge {} run{} with rebot",
        sources.len(),
        plural(sources.len())
    ))
    .padding(ratatui::widgets::Padding::new(2, 2, 1, 0));
    let inner = chrome::modal(frame, screen, 84, height, block);
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(ratatui::widgets::Wrap { trim: false })
            .scroll((app.dialog_scroll.min(usize::from(u16::MAX)) as u16, 0)),
        inner,
    );
}

/// The confirmation before `ids` are deleted from disk.
pub fn delete_confirm(frame: &mut Frame<'_>, app: &App, ids: &[String], screen: Rect) {
    let session = &app.session;
    let mut lines = vec![Line::styled(
        "These run directories will be removed from disk:",
        theme::text(),
    )];
    for id in ids.iter().take(8) {
        let path = session
            .history_entry(id)
            .map_or_else(|| id.clone(), |entry| app.display_path(&entry.dir));
        let pinned = session.history_entry(id).is_some_and(HistoryEntry::pinned);
        let mut spans = vec![Span::styled(format!("  {path}"), theme::text())];
        if pinned {
            spans.push(Span::styled("  pinned", theme::muted()));
        }
        lines.push(Line::from(spans));
    }
    if ids.len() > 8 {
        lines.push(Line::styled(
            format!("  … {} more", ids.len() - 8),
            theme::dim(),
        ));
    }
    let orphans: Vec<&str> = (session.history().iter())
        .filter(|entry| !ids.contains(&entry.id))
        .filter(|entry| {
            entry
                .merged_from()
                .iter()
                .any(|source| ids.contains(source))
        })
        .map(|entry| entry.id.as_str())
        .collect();
    if !orphans.is_empty() {
        lines.push(Line::raw(""));
        lines.push(Line::styled(
            format!("Merged runs that lose a source: {}", orphans.join(", ")),
            theme::muted(),
        ));
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(
        [
            chrome::button("y", "delete", theme::FAIL),
            vec![Span::raw("    ")],
            chrome::button("n", "keep", theme::MUTED),
        ]
        .concat(),
    ));
    let height = modal_height(&lines, 76, screen);
    let block = chrome::modal_block(format!("Delete {} run{}?", ids.len(), plural(ids.len())))
        .padding(ratatui::widgets::Padding::new(2, 2, 1, 0));
    let inner = chrome::modal(frame, screen, 76, height, block);
    frame.render_widget(
        Paragraph::new(lines).wrap(ratatui::widgets::Wrap { trim: false }),
        inner,
    );
}
