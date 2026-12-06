//! Terminal ownership, asynchronous event loop, and rendering.
mod execution;
mod explorer;
mod filters;
mod help;
mod theme;

use crate::{
    app::{Action, App, Dialog, Field, Pane, View, plural},
    config::Config,
    discovery::DiscoveryCache,
    execution::{
        Scope,
        runner::{self, RunEvent, RunHandle},
    },
    model::Project,
};
use anyhow::{Context, Result};
use crossterm::event::{Event, EventStream};
use futures_util::StreamExt;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};
use std::{
    future::pending,
    sync::{Arc, Mutex},
    time::Duration,
};

struct TerminalGuard;
impl Drop for TerminalGuard {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

pub async fn run(project: Project, config: Config, respect_gitignore: bool) -> Result<()> {
    run_with_filter(
        project,
        config,
        respect_gitignore,
        crate::filter::Filter::default(),
    )
    .await
}

pub async fn run_with_filter(
    project: Project,
    config: Config,
    respect_gitignore: bool,
    filter: crate::filter::Filter,
) -> Result<()> {
    theme::set_accent(config.accent);
    let mut terminal = ratatui::try_init().context("initializing the terminal")?;
    let _guard = TerminalGuard;
    let mut app = App::new(project, config, respect_gitignore);
    app.filter = filter;
    app.refresh_filter();
    let mut events = EventStream::new();
    let mut runner: Option<RunHandle> = None;
    let (launch_sender, mut launch_receiver) = tokio::sync::mpsc::channel::<Result<RunHandle>>(1);
    let mut launching = false;
    let mut launch_task: Option<tokio::task::JoinHandle<()>> = None;
    let cache = Arc::new(Mutex::new(DiscoveryCache::default()));
    let (refresh_sender, mut refresh_receiver) = tokio::sync::mpsc::channel::<Result<Project>>(1);
    let mut clock = tokio::time::interval(Duration::from_millis(80));
    clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut dirty = true;
    let result: Result<()> = async {
    loop {
        if dirty {
            terminal
                .draw(|frame| render(frame, &mut app))
                .context("drawing the terminal")?;
            dirty = false;
        }
        enum Update {
            Terminal(Option<std::io::Result<Event>>),
            Run(Option<RunEvent>),
            Refresh(Option<Result<Project>>),
            Started(Option<Result<RunHandle>>),
            Tick,
        }
        let update = tokio::select! {
            event = events.next() => Update::Terminal(event),
            event = async { match runner.as_mut() { Some(handle) => handle.events.recv().await, None => pending().await } } => Update::Run(event),
            project = refresh_receiver.recv(), if app.refreshing => Update::Refresh(project),
            result = launch_receiver.recv(), if launching => Update::Started(result),
            _ = clock.tick(), if app.animating() => Update::Tick,
        };
        let action = match update {
            Update::Terminal(Some(Ok(Event::Key(key)))) => {
                dirty = true;
                app.key(key)
            }
            Update::Terminal(Some(Ok(Event::Resize(_, _)))) => {
                dirty = true;
                Action::None
            }
            Update::Terminal(Some(Ok(_))) => Action::None,
            Update::Terminal(Some(Err(err))) => return Err(err).context("reading terminal input"),
            Update::Terminal(None) => {
                if let Some(handle) = runner.as_mut() {
                    let _ = handle.request_cancel();
                }
                return Ok(());
            }
            Update::Run(Some(RunEvent::Output { stderr, line })) => {
                app.append_output(stderr, line);
                dirty = true;
                Action::None
            }
            Update::Run(Some(RunEvent::Finished {
                code,
                cancelled,
                elapsed,
                results,
            })) => {
                app.finish(code, cancelled, elapsed, results);
                runner = None;
                dirty = true;
                if app.quit_after_cancel {
                    return Ok(());
                }
                Action::None
            }
            Update::Run(None) => {
                runner = None;
                app.active = false;
                app.notice = "Execution task ended unexpectedly".into();
                dirty = true;
                Action::None
            }
            Update::Refresh(Some(Ok(project))) => {
                app.replace_project(project);
                dirty = true;
                Action::None
            }
            Update::Refresh(Some(Err(err))) => {
                app.refreshing = false;
                app.notice = format!("Refresh failed: {err:#}");
                dirty = true;
                Action::None
            }
            Update::Refresh(None) => {
                app.refreshing = false;
                Action::None
            }
            Update::Started(result) => {
                launching = false;
                launch_task.take();
                match result {
                    Some(Ok(handle)) => { runner = Some(handle); }
                    Some(Err(error)) => {
                        app.active = false;
                        if matches!(app.dialog, Some(Dialog::Cancel { .. })) { app.dialog = None; }
                        app.result_error = Some(format!("{error:#}"));
                        app.notice = format!("Cannot start execution: {error:#}");
                        if app.quit_after_cancel {
                            return Ok(());
                        }
                    }
                    None => {
                        app.active = false;
                        app.notice = "Execution startup task ended unexpectedly".into();
                    }
                }
                dirty = true;
                Action::None
            }
            Update::Tick => {
                app.tick();
                dirty = true;
                Action::None
            }
        };
        match action {
            Action::None => {}
            Action::Quit => break,
            Action::Start(plan) => {
                let plan = *plan;
                app.start_state(plan.clone());
                app.notice = "Checking Robot Framework environment…".into();
                launching = true;
                let sender = launch_sender.clone();
                launch_task = Some(tokio::spawn(async move {
                    let result = runner::start(plan).await;
                    let _ = sender.send(result).await;
                }));
            }
            Action::Cancel => {
                if launching {
                    if let Some(task) = launch_task.take() { task.abort(); let _ = task.await; }
                    launching = false;
                    if let Ok(Ok(handle)) = launch_receiver.try_recv() { runner = Some(handle); }
                    if runner.is_none() {
                        app.active = false;
                        app.cancelled = true;
                        app.elapsed = app.started.map(|s| s.elapsed()).unwrap_or_default();
                        app.notice = "Execution startup cancelled".into();
                        if app.quit_after_cancel { break; }
                    }
                }
                if let Some(handle) = runner.as_mut() && let Err(err) = handle.request_cancel() {
                        app.notice = format!("Cancellation failed: {err:#}");
                        app.quit_after_cancel = false;
                }
            }
            Action::Refresh => {
                let root = app.project.root.clone();
                let respect = app.respect_gitignore;
                let cache = cache.clone();
                let sender = refresh_sender.clone();
                tokio::task::spawn_blocking(move || {
                    let result = cache
                        .lock()
                        .map_err(|_| anyhow::anyhow!("discovery cache lock poisoned"))
                        .and_then(|mut cache| cache.discover(&root, respect));
                    let _ = sender.blocking_send(result);
                });
            }
        }
    }
    Ok(())
    }.await;
    // Reap the process before the Tokio runtime and terminal ownership are released.
    if launching
        && let Ok(Some(Ok(handle))) =
            tokio::time::timeout(Duration::from_secs(10), launch_receiver.recv()).await
    {
        runner = Some(handle);
    }
    if let Some(mut handle) = runner {
        let _ = handle.request_cancel();
        let _ = tokio::time::timeout(Duration::from_secs(6), async {
            while let Some(event) = handle.events.recv().await {
                if matches!(event, RunEvent::Finished { .. }) {
                    break;
                }
            }
        })
        .await;
    }
    result
}

pub fn render(frame: &mut Frame<'_>, app: &mut App) {
    let area = frame.area();
    frame.render_widget(Block::default().style(theme::text()), area);
    if area.width < 38 || area.height < 12 {
        frame.render_widget(Paragraph::new("ROBOTRUN\n\nEnlarge the terminal to at least 38 × 12.\nTab switches explorer/detail; q quits.").style(theme::text()).wrap(Wrap { trim: false }), area);
        if app.dialog.is_some() {
            dialog(frame, app, area);
        }
        return;
    }
    let hints = shortcut_rows(app, area.width as usize);
    let sections = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(hints.len() as u16),
        Constraint::Length(1),
    ])
    .split(area);
    header(frame, app, sections[0]);
    explorer::render(frame, app, sections[1]);
    status_line(frame, app, sections[2]);
    frame.render_widget(Paragraph::new(hints), sections[3]);
    notice(frame, app, sections[4]);
    // Popups recede the workspace but keep the shortcut bar that drives them.
    let workspace = Rect {
        height: sections[3].y - area.y,
        ..area
    };
    if matches!(app.view, View::Filters | View::Help) {
        dim_background(frame, workspace);
        overlay(frame, app, area);
    }
    if app.dialog.is_some() {
        if app.view == View::Explorer {
            dim_background(frame, workspace);
        }
        dialog(frame, app, area);
    }
}

/// Spans laid out left and right on one row, dropping the right side if crowded.
fn split_line(left: Vec<Span<'static>>, right: Vec<Span<'static>>, width: u16) -> Line<'static> {
    let used: usize = left.iter().chain(&right).map(Span::width).sum();
    let mut spans = left;
    if used < width as usize {
        spans.push(Span::raw(" ".repeat(width as usize - used)));
        spans.extend(right);
    }
    Line::from(spans)
}

fn header(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let icons = theme::icons(app.config.icons);
    let project = app
        .project
        .root
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut left = vec![
        // The logo is plain weight, so the run verdict is the header's only chip.
        Span::styled(format!(" {} ROBOTRUN ", icons.logo), theme::accent()),
        Span::styled(format!("{project} "), theme::bold(theme::FG)),
        Span::styled(
            format!(
                "{} tests · {} suites  ",
                app.project.tests.len(),
                app.project.suites.len()
            ),
            theme::muted(),
        ),
    ];
    if app.refreshing {
        left.push(Span::styled("↻ scanning", theme::fg(theme::YELLOW)));
    }
    if !app.project.warnings.is_empty() && area.width >= 60 {
        left.push(Span::styled(
            format!(
                " ⚠ {} note{}",
                app.project.warnings.len(),
                plural(app.project.warnings.len())
            ),
            theme::fg(theme::YELLOW),
        ));
    }
    // The header is the run's one status line, visible from every card and
    // tab; panes below show only what it cannot (progress, exit, details).
    let (pass, fail, skip, planned) = app.progress();
    let mut right = vec![];
    if execution::has_run(app) {
        let show_counts = area.width >= 50;
        if show_counts {
            right.extend(execution::counts(app, 0, true));
            right.push(Span::raw("  "));
        }
        if area.width >= 70 {
            right.push(Span::styled(
                format!("{:.1}s ", app.elapsed_now().as_secs_f64()),
                theme::muted(),
            ));
        }
        if app.active {
            right.push(Span::styled(
                format!(
                    " {} running {}/{planned} ",
                    theme::spinner(app.elapsed_now()),
                    pass + fail + skip
                ),
                theme::accent(),
            ));
        } else {
            let (label, glyph, color) = execution::execution_status(app);
            // Counts already say passed or failed; the verdict is spelled out
            // only when they cannot (cancelled, engine error, narrow header).
            let derivable = matches!(label, "PASSED" | "FAILED") && show_counts;
            let fresh = app
                .finished_at
                .map(|at| at.elapsed() < crate::app::FLASH)
                .unwrap_or(false);
            if !derivable {
                right.push(if fresh {
                    theme::pill(format!("{glyph} {label}"), color)
                } else {
                    Span::styled(format!(" {glyph} {label} "), theme::bold(color))
                });
            }
        }
    } else {
        right.push(Span::styled("ready ", theme::muted()));
    }
    frame.render_widget(Paragraph::new(split_line(left, right, area.width)), area);
}

fn scope_label(scope: Scope) -> &'static str {
    match scope {
        Scope::SelectedMatching => "selected matching",
        Scope::Selected => "selected",
        Scope::Matching => "all matching",
        Scope::Project => "project",
    }
}

/// Selection, run scope and active filters: what `r` would run right now.
fn status_line(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let icons = theme::icons(app.config.icons);
    if let Some(error) = &app.filter_error {
        frame.render_widget(
            Paragraph::new(Line::styled(
                format!(" Invalid filter: {error} · showing previous valid matches"),
                theme::fg(theme::RED),
            )),
            area,
        );
        return;
    }
    let mut left = vec![
        Span::styled(
            format!(" {} ", icons.checked),
            theme::fg(theme::accent_color()),
        ),
        Span::styled(app.selected.len().to_string(), theme::bold(theme::FG)),
        Span::styled(" selected", theme::muted()),
    ];
    if area.width >= 60 {
        left.push(Span::styled(
            format!(" ({} matching)", app.selected_matching()),
            theme::dim(),
        ));
    }
    left.push(Span::styled("  ·  run ", theme::muted()));
    left.push(Span::styled(scope_label(app.scope), theme::subtle()));
    let filters: Vec<(&str, &str)> = [
        ("name", app.filter.search.as_str()),
        ("suite", app.filter.suite.as_str()),
        ("dir", app.filter.directory.as_str()),
        ("tags", app.filter.expression.as_str()),
    ]
    .into_iter()
    .filter(|(_, value)| !value.is_empty())
    .collect();
    let mut right = vec![];
    if filters.is_empty() {
        right.push(Span::styled("no filters ", theme::dim()));
    } else if area.width < 70 {
        right.push(Span::styled(
            format!("{} filter{} ", filters.len(), plural(filters.len())),
            theme::fg(theme::PURPLE),
        ));
    } else {
        for (label, value) in filters {
            right.push(Span::styled(format!("{label} "), theme::muted()));
            right.push(Span::styled(
                format!(" {value} "),
                theme::bold(theme::PURPLE),
            ));
            right.push(Span::raw(" "));
        }
    }
    frame.render_widget(Paragraph::new(split_line(left, right, area.width)), area);
}

/// The mode pill names the context; its keys follow, then global keys.
fn shortcuts(app: &App) -> (&'static str, Color, Vec<(&'static str, &'static str)>) {
    if let Some(dialog) = &app.dialog {
        return match dialog {
            Dialog::Cancel { .. } => (
                "STOP?",
                theme::RED,
                vec![("⏎/y", "stop run"), ("Esc/n", "keep running")],
            ),
            Dialog::Confirm => {
                let mut keys = vec![("⏎", "run"), ("Esc", "cancel")];
                if app.target.is_none() {
                    keys.push(("←/→", "scope"));
                }
                keys.push(("↑/↓", "scroll"));
                ("REVIEW", theme::YELLOW, keys)
            }
        };
    }
    if app.input.is_some() {
        return (
            "INPUT",
            theme::PURPLE,
            vec![("⏎", "done"), ("Esc", "stop editing"), ("Ctrl+U", "clear")],
        );
    }
    match app.view {
        View::Filters => {
            return (
                "FILTERS",
                theme::PURPLE,
                vec![
                    ("Space", "add tag"),
                    ("e", "expression"),
                    ("⏎", "apply"),
                    ("Esc", "cancel"),
                ],
            );
        }
        View::Help => {
            return (
                "HELP",
                theme::accent_color(),
                vec![("↑/↓", "scroll"), ("Esc", "close")],
            );
        }
        View::Explorer => {}
    }
    let mut keys = if !app.inspector_focus {
        vec![
            ("Space", "select"),
            ("t", "run this"),
            ("r", "run selected"),
            ("f", "filter"),
            ("/", "search"),
            ("Tab", "focus"),
            ("a/u", "all/none"),
            ("s", "scope"),
        ]
    } else {
        match app.pane {
            Pane::Inspector => vec![
                ("↑/↓", "scroll"),
                ("t", "run test"),
                ("r", "run selected"),
                ("[ ]", "tabs"),
                ("Tab", "explorer"),
            ],
            Pane::Execution => {
                let mut keys = vec![("↑/↓", "scroll"), ("G", "follow")];
                keys.push(if app.active {
                    ("c", "cancel")
                } else {
                    ("r", "rerun")
                });
                keys.extend([("[ ]", "tabs"), ("Tab", "explorer")]);
                keys
            }
            Pane::Results => vec![
                ("↑/↓", "move"),
                ("t/⏎", "rerun test"),
                ("F", "rerun failed"),
                ("[ ]", "tabs"),
                ("Tab", "explorer"),
            ],
        }
    };
    keys.extend([("?", "help"), ("q", "quit")]);
    let mode = if !app.inspector_focus {
        "EXPLORER"
    } else {
        match app.pane {
            Pane::Inspector => "SOURCE",
            Pane::Execution => "OUTPUT",
            Pane::Results => "RESULTS",
        }
    };
    (mode, theme::accent_color(), keys)
}

/// Context keys are listed by priority. They fill one row, after reserving
/// room for the global keys at the right; on narrow terminals a second row
/// is used before any context key is dropped. Everything stays in `?` help.
fn shortcut_rows(app: &App, width: usize) -> Vec<Line<'static>> {
    let (mode, color, mut keys) = shortcuts(app);
    let globals: Vec<_> = if keys.last().is_some_and(|(key, _)| *key == "q") {
        keys.split_off(keys.len() - 2)
    } else {
        vec![]
    };
    let size = |(key, label): &(&str, &str)| key.chars().count() + label.chars().count() + 5;
    let chip = |(key, label): &(&'static str, &'static str)| {
        [
            theme::keycap(key),
            Span::styled(format!(" {label}  "), theme::muted()),
        ]
    };
    let reserved: usize = globals.iter().map(size).sum();
    let mode_width = mode.chars().count() + 4;
    let rows = if width < 72 { 2 } else { 1 };
    let mut lines = vec![];
    let mut keys = keys.into_iter().peekable();
    for row in 0..rows {
        let last = row + 1 == rows;
        let mut spans = vec![Span::raw(" ")];
        let mut used = 1;
        if row == 0 {
            spans.extend([theme::pill(mode, color), Span::raw(" ")]);
            used += mode_width - 1;
        }
        let budget = width.saturating_sub(if last { reserved } else { 0 });
        while let Some(item) = keys.peek() {
            if used + size(item) > budget {
                break;
            }
            spans.extend(chip(item));
            used += size(item);
            keys.next();
        }
        if last && !globals.is_empty() {
            let gap = width.saturating_sub(used + reserved);
            spans.push(Span::raw(" ".repeat(gap)));
            for item in &globals {
                spans.extend(chip(item));
            }
        }
        lines.push(Line::from(spans));
    }
    lines
}

fn notice(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let line = if let Some(field) = app.input {
        let (label, value) = match field {
            Field::Search => ("Name", &app.filter.search),
            Field::Suite => ("Suite", &app.filter.suite),
            Field::Directory => ("Directory", &app.filter.directory),
            Field::Expression => ("Expression", &app.filter.expression),
        };
        Line::from(vec![
            Span::styled(format!(" {label} › "), theme::bold(theme::PURPLE)),
            Span::styled(value.clone(), theme::text()),
            Span::styled("▏", theme::fg(theme::accent_color())),
        ])
    } else {
        Line::from(vec![
            Span::styled(" › ", theme::dim()),
            Span::styled(app.notice.clone(), theme::muted()),
        ])
    };
    frame.render_widget(Paragraph::new(line), area);
}

/// Recede the workspace so a popup reads as the only active surface.
fn dim_background(frame: &mut Frame<'_>, area: Rect) {
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            frame.buffer_mut()[(x, y)].set_style(
                Style::default()
                    .fg(theme::DIM)
                    .bg(ratatui::style::Color::Reset)
                    .remove_modifier(
                        ratatui::style::Modifier::BOLD | ratatui::style::Modifier::REVERSED,
                    ),
            );
        }
    }
}

fn overlay(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let rect = centered(area, 100, area.height.saturating_sub(6).clamp(8, 28));
    frame.render_widget(Clear, rect);
    let title = match (app.view, area.width >= 75) {
        (View::Filters, true) => " Filters · preview changes, Enter applies ",
        (View::Filters, false) => " Filters ",
        (_, true) => " Keyboard guide · Esc returns to your workspace ",
        _ => " Keyboard guide ",
    };
    let block = modal(title, theme::accent_color());
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    if app.view == View::Filters {
        filters::render(frame, app, inner);
    } else {
        help::render(frame, inner, app.help_scroll);
    }
}

fn modal(title: &str, color: Color) -> Block<'_> {
    Block::default()
        .title(Line::styled(title, theme::bold(color)))
        .borders(Borders::ALL)
        .border_type(ratatui::widgets::BorderType::Rounded)
        .border_style(theme::fg(color))
        .style(theme::text())
        .padding(ratatui::widgets::Padding::new(2, 2, 1, 0))
}

fn centered(area: Rect, max_width: u16, max_height: u16) -> Rect {
    let width = area.width.saturating_sub(4).min(max_width);
    let height = area.height.saturating_sub(2).min(max_height);
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

fn field(label: &str, value: impl Into<String>) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<11}"), theme::muted()),
        Span::styled(value.into(), theme::text()),
    ])
}

fn button(key: &str, label: String, color: Color) -> Vec<Span<'static>> {
    vec![
        theme::pill(key, color),
        Span::styled(format!(" {label} "), theme::bold(color)),
    ]
}

fn dialog(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let width = area.width.saturating_sub(4).min(100);
    let height = area.height.saturating_sub(2).min(match app.dialog {
        Some(Dialog::Confirm) => 26,
        _ => 10,
    });
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, rect);
    let (title, color, lines) = match &app.dialog {
        Some(Dialog::Cancel { quit }) => (
            " Stop the run? ",
            theme::RED,
            vec![
                Line::styled(
                    "Terminate the active Robot Framework process group?",
                    theme::bold(theme::FG),
                ),
                Line::styled(
                    "Partial output.xml may not contain complete results.",
                    theme::muted(),
                ),
                Line::styled(
                    if *quit {
                        "RobotRun will quit after the process has stopped."
                    } else {
                        "The explorer and previous source selection will remain available."
                    },
                    theme::muted(),
                ),
                Line::raw(""),
                Line::from(
                    [
                        button("⏎", "Stop".into(), theme::RED),
                        vec![Span::raw("   ")],
                        button("Esc", "Keep running".into(), theme::SUBTLE),
                    ]
                    .concat(),
                ),
            ],
        ),
        Some(Dialog::Confirm) => {
            let mut lines = vec![];
            if let Some(target) = &app.target {
                lines.push(Line::from(vec![
                    Span::styled(format!("{:<11}", "Run"), theme::muted()),
                    Span::styled("▶ ", theme::fg(theme::accent_color())),
                    Span::styled(target.label.clone(), theme::bold(theme::FG)),
                ]));
            } else {
                let mut spans = vec![Span::styled(format!("{:<11}", "Scope"), theme::muted())];
                for scope in [
                    Scope::SelectedMatching,
                    Scope::Selected,
                    Scope::Matching,
                    Scope::Project,
                ] {
                    spans.push(if scope == app.scope {
                        theme::pill(scope_label(scope), theme::accent_color())
                    } else {
                        Span::styled(format!(" {} ", scope_label(scope)), theme::muted())
                    });
                    spans.push(Span::raw(" "));
                }
                lines.push(Line::from(spans));
                lines.push(Line::styled(
                    format!("{:<11}{}  ·  ←/→ to change", "", app.scope),
                    theme::dim(),
                ));
            }
            lines.push(Line::raw(""));
            if let Some(plan) = &app.preview {
                let suites = &plan.selected_suites;
                lines.push(Line::from(vec![
                    Span::styled(format!("{:<11}", "Tests"), theme::muted()),
                    Span::styled(plan.test_ids.len().to_string(), theme::bold(theme::FG)),
                    Span::styled(
                        format!(" in {} suite{}", suites.len(), plural(suites.len())),
                        theme::muted(),
                    ),
                ]));
                lines.push(Line::styled(
                    format!("{:<11}{}", "", suites.join(", ")),
                    theme::dim(),
                ));
                lines.push(field(
                    "Tags",
                    if plan.filter_expression.is_empty() {
                        "(none)".to_owned()
                    } else {
                        plan.filter_expression.clone()
                    },
                ));
                if [&app.filter.search, &app.filter.suite, &app.filter.directory]
                    .iter()
                    .any(|value| !value.is_empty())
                {
                    lines.push(field(
                        "Browsing",
                        format!(
                            "name: {}  suite: {}  directory: {}",
                            app.filter.search, app.filter.suite, app.filter.directory
                        ),
                    ));
                }
                lines.push(field("Directory", plan.cwd.display().to_string()));
                lines.push(field("Engine", plan.program.clone()));
                lines.push(field("Output", plan.output_dir.display().to_string()));
                if let Some((path, _)) = &plan.selection_file {
                    lines.push(field(
                        "Manifest",
                        format!("{} (native selection, written on start)", path.display()),
                    ));
                }
                lines.push(Line::raw(""));
                lines.push(Line::styled(
                    "Command (arguments are passed directly, without a shell)",
                    theme::muted(),
                ));
                lines.push(Line::styled(plan.command_display(), theme::subtle()));
                lines.push(Line::raw(""));
                let count = plan.test_ids.len();
                lines.push(Line::from(
                    [
                        button(
                            "⏎",
                            format!("Run {count} test{}", plural(count)),
                            theme::GREEN,
                        ),
                        vec![Span::raw("   ")],
                        button("Esc", "Cancel".into(), theme::SUBTLE),
                    ]
                    .concat(),
                ));
            } else {
                lines.extend([
                    Line::styled(app.notice.clone(), theme::fg(theme::RED)),
                    Line::raw(""),
                    Line::styled(
                        if app.target.is_some() {
                            "Esc closes this review."
                        } else {
                            "Choose a scope with ← / →, or Esc to update selection and filters."
                        },
                        theme::muted(),
                    ),
                ]);
            }
            (" ▶ Review run ", theme::YELLOW, lines)
        }
        None => return,
    };
    frame.render_widget(
        Paragraph::new(lines)
            .block(modal(title, color))
            .wrap(Wrap { trim: false })
            .scroll((
                if matches!(app.dialog, Some(Dialog::Confirm)) {
                    app.dialog_scroll.min(u16::MAX as usize) as u16
                } else {
                    0
                },
                0,
            )),
        rect,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};
    #[test]
    fn explorer_and_invalid_filter_explain_current_state() {
        let mut app = App::new(Project::default(), Config::default(), true);
        app.filter.expression = "smoke AND".into();
        app.refresh_filter();
        let mut terminal = Terminal::new(TestBackend::new(120, 35)).unwrap();
        terminal.draw(|frame| render(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let text: String = buffer.content().iter().map(|cell| cell.symbol()).collect();
        assert!(text.contains("ROBOTRUN"));
        assert!(text.contains("Explorer"));
        assert!(text.contains("Invalid filter:"));
        assert!(text.contains("previous valid matches"));
    }

    fn demo_app() -> App {
        let project = crate::discovery::discover(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo"),
            true,
        )
        .unwrap();
        App::new(project, Config::default(), true)
    }
    fn screen(app: &mut App) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(122, 35)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..35)
            .map(|y| (0..122).map(|x| buffer[(x, y)].symbol()).collect())
            .collect()
    }

    #[test]
    fn run_counts_appear_once_and_imply_the_verdict() {
        use crate::execution::results::{Status, TestResult};
        let mut app = demo_app();
        app.results = [Status::Pass, Status::Fail, Status::Skip]
            .into_iter()
            .map(|status| TestResult {
                name: format!("{status:?} test"),
                long_name: format!("Demo.{status:?} test"),
                source: None,
                line: None,
                status,
                message: String::new(),
            })
            .collect();
        for pane in Pane::ALL {
            app.show_pane(pane);
            let rows = screen(&mut app);
            let text = rows.join("\n");
            // Red "✗ 1" already says the run failed; no word repeats it.
            assert!(!text.contains("FAILED"), "{pane:?}\n{text}");
            assert!(rows[0].contains("✓ 1  ✗ 1  ↷ 1"), "{}", rows[0]);
            assert_eq!(text.matches("✗ 1").count(), 1, "{pane:?}\n{text}");
            assert!(!text.contains("1 passed"), "no second count line\n{text}");
        }
    }

    #[test]
    fn focus_reads_through_border_shape() {
        let mut app = demo_app();
        for (inspector_focus, focused, other) in [(false, '┏', '╭'), (true, '╭', '┏')] {
            app.inspector_focus = inspector_focus;
            let row = screen(&mut app)[1].clone();
            let corners: Vec<char> = row.chars().filter(|c| matches!(c, '┏' | '╭')).collect();
            assert_eq!(corners, vec![focused, other], "{row}");
        }
    }

    #[test]
    fn workspace_preserves_explorer_for_output_and_results() {
        let project = crate::discovery::discover(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo"),
            true,
        )
        .unwrap();
        let mut app = App::new(project, Config::default(), true);
        let mut terminal = Terminal::new(TestBackend::new(122, 35)).unwrap();
        // The mode pill names the focused pane; the body shows its content.
        for (pane, label, body) in [
            (Pane::Inspector, "SOURCE", "run this"),
            (Pane::Execution, "OUTPUT", "Ready when you are"),
            (Pane::Results, "RESULTS", "No final results yet"),
        ] {
            app.show_pane(pane);
            terminal.draw(|frame| render(frame, &mut app)).unwrap();
            let text: String = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect();
            assert!(text.contains("Explorer"));
            assert!(text.contains("T01 Authentication"));
            assert!(text.contains(label));
            assert!(text.contains(body), "{label} pane omitted {body:?}");
        }
        app.open_filters();
        terminal.draw(|frame| render(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let text: String = buffer.content().iter().map(|cell| cell.symbol()).collect();
        assert!(
            text.contains("Explorer"),
            "popup retains visible workspace context"
        );
        assert!(text.contains("Filters · preview changes"));
        assert!(text.contains("Apply"));
        assert!(text.contains("Cancel"));
    }
    #[test]
    fn shortcut_keys_have_contrasting_badges_at_wide_and_narrow_widths() {
        let mut app = App::new(Project::default(), Config::default(), true);
        for width in [122, 70, 38] {
            let mut terminal = Terminal::new(TestBackend::new(width, 24)).unwrap();
            terminal.draw(|frame| render(frame, &mut app)).unwrap();
            let buffer = terminal.backend().buffer();
            let text: String = buffer.content().iter().map(|cell| cell.symbol()).collect();
            assert!(text.contains("Space"));
            assert!(
                text.contains("quit"),
                "essential actions remain visible on small terminals"
            );
            let mut checked = false;
            for y in 18..24 {
                for x in 0..width.saturating_sub(5) {
                    let word: String = (x..x + 5).map(|x| buffer[(x, y)].symbol()).collect();
                    let cell = &buffer[(x, y)];
                    if word == "Space" && cell.fg == theme::accent_color() {
                        assert!(cell.modifier.contains(ratatui::style::Modifier::BOLD));
                        checked = true;
                    }
                }
            }
            assert!(checked);
        }
    }

    #[test]
    fn all_panes_overlays_and_tiny_terminal_render() {
        let mut app = App::new(Project::default(), Config::default(), true);
        for (width, height) in [(120, 35), (70, 20), (38, 12), (15, 5)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            for pane in [Pane::Inspector, Pane::Execution, Pane::Results] {
                app.pane = pane;
                for view in [View::Explorer, View::Filters, View::Help] {
                    app.view = view;
                    terminal.draw(|frame| render(frame, &mut app)).unwrap();
                }
            }
            app.dialog = Some(Dialog::Confirm);
            terminal.draw(|frame| render(frame, &mut app)).unwrap();
            app.dialog = None;
        }
    }
}
