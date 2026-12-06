//! The environment picker modal (design §6).
//!
//! Phase 2b: the picker agent owns this file and `app/picker.rs`. Contract:
//! - `render(frame, app, screen)` is called by `ui::render` while
//!   `app.picker` is `Some`; `screen` is the region to dim and centre the
//!   modal in (open it with `chrome::modal`).
//! - The rows are `app::picker::rows(session, query)`, the same list the keys
//!   move over; mark the environment in use with `»`, spin rows whose probe
//!   is `Probe::Pending` (`theme::spinner`), show `no robot` dim.
//! - Draw only the rows that fit; never block on probes.
use super::{chrome, theme};
use crate::app::{
    App,
    picker::{PickerRow, rows},
};
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::Paragraph,
};
use robotrun_core::environments::{ActiveEnvironment, EnvSource, Probe};

fn source_label(source: EnvSource) -> &'static str {
    match source {
        EnvSource::Project => "Project",
        EnvSource::Active => "Active",
        EnvSource::Virtualenvwrapper => "virtualenvwrapper",
        EnvSource::Pyenv => "pyenv",
        EnvSource::Poetry => "Poetry",
        EnvSource::Pipenv => "Pipenv",
        EnvSource::Conda => "conda",
        EnvSource::Hatch => "Hatch",
        EnvSource::Configured => "search_paths",
    }
}

/// Width of the name column.
const NAME: usize = 16;

fn heading(row: &PickerRow) -> &'static str {
    match row {
        PickerRow::Environment(environment) => source_label(environment.source),
        PickerRow::RobotCommand => "PATH",
    }
}

pub fn render(frame: &mut Frame<'_>, app: &App, screen: Rect) {
    let Some(picker) = &app.picker else {
        return;
    };
    let session = &app.session;
    let icons = theme::icons(app.tui.icons);
    // Probes spin by the wall clock: no run needs to be active.
    let since = app.clock.wall().duration_since(std::time::UNIX_EPOCH);
    let spinner = theme::spinner(since.unwrap_or_default());
    let found = rows(session, &picker.query);
    let keys = Line::from(vec![
        Span::raw(" "),
        theme::keycap("Enter"),
        Span::styled(" use · ", theme::muted()),
        theme::keycap("Ctrl+R"),
        Span::styled(" rescan · ", theme::muted()),
        theme::keycap("Esc"),
        Span::styled(" cancel ", theme::muted()),
    ]);
    let border = theme::fg(theme::accent_color());
    let block = chrome::modal_block("Environment").title_bottom(chrome::lead(keys, border));
    // One row per environment and per group heading, the query and borders.
    let mut headings: Vec<&str> = found.iter().map(heading).collect();
    headings.dedup();
    let wanted = u16::try_from(found.len() + headings.len() + 3).unwrap_or(u16::MAX);
    let wanted = wanted.clamp(6, 24);
    let inner = chrome::modal(frame, screen, 76, wanted, block);
    if inner.is_empty() {
        return;
    }
    let width = usize::from(inner.width);
    let mut lines = vec![Line::from(vec![
        Span::styled("› ", theme::accent()),
        Span::styled(picker.query.clone(), theme::text()),
        Span::styled("▏", theme::accent()),
    ])];
    let height = usize::from(inner.height).saturating_sub(1);
    if found.is_empty() {
        let text = if session.environments().is_empty() {
            "No virtual environments found in the project, $VIRTUAL_ENV, ~/.virtualenvs, \
             pyenv, Poetry, Pipenv, conda or Hatch. Add directories to \
             environments.search_paths."
        } else {
            "Nothing matches the filter"
        };
        for text in super::source::wrap(text, width) {
            lines.push(Line::styled(text, theme::dim()));
        }
        frame.render_widget(Paragraph::new(lines), inner);
        return;
    }
    let active = match session.environment() {
        ActiveEnvironment::Environment { interpreter, .. } => Some(interpreter.clone()),
        _ => None,
    };
    let command_active = matches!(session.environment(), ActiveEnvironment::Command { .. });
    // Rows with their group headings, then the window that keeps the cursor visible.
    let mut items: Vec<(Option<usize>, Line<'static>)> = vec![];
    let mut group = None;
    for (at, row) in found.iter().enumerate() {
        let heading = heading(row);
        if group != Some(heading) {
            group = Some(heading);
            items.push((None, Line::styled(heading, theme::muted())));
        }
        let (current, name, path, probe) = match row {
            PickerRow::Environment(environment) => (
                active.as_ref() == Some(&environment.interpreter),
                environment.name.clone(),
                app.display_path(&environment.root),
                match &environment.probe {
                    Probe::Pending => Span::styled(spinner, theme::accent()),
                    Probe::Ready {
                        python,
                        robot: Some(robot),
                    } => Span::styled(format!("{python}  RF {robot}"), theme::muted()),
                    Probe::Ready {
                        python,
                        robot: None,
                    } => Span::styled(format!("{python}  no robot"), theme::dim()),
                    Probe::Failed(_) => Span::styled("probe failed", theme::dim()),
                },
            ),
            PickerRow::RobotCommand => {
                let robot = session.config().robot.clone();
                (command_active, robot.clone(), robot, Span::raw(""))
            }
        };
        // The name and path give way to the probe column.
        let name = chrome::truncate(&name, NAME);
        let room = width.saturating_sub(NAME + 4 + probe.width());
        let path = chrome::truncate(&path, room);
        let mut spans = vec![
            Span::styled(if current { icons.viewed } else { " " }, theme::accent()),
            Span::styled(format!(" {name:<NAME$}"), theme::bold(theme::FG)),
            Span::styled(format!(" {path}"), theme::muted()),
        ];
        let used: usize = spans.iter().map(Span::width).sum();
        let gap = width.saturating_sub(used + probe.width() + 1).max(1);
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(probe);
        let line = Line::from(spans);
        let line = theme::row(line, width, (at == picker.cursor).then_some(true), None);
        items.push((Some(at), line));
    }
    let cursor_item = items
        .iter()
        .position(|(at, _)| *at == Some(picker.cursor))
        .unwrap_or(0);
    let offset = cursor_item.saturating_sub(height.saturating_sub(1));
    lines.extend(
        items
            .into_iter()
            .skip(offset)
            .take(height)
            .map(|(_, line)| line),
    );
    frame.render_widget(Paragraph::new(lines), inner);
}
