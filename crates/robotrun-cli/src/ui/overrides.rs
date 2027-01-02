//! The run environment editor (`E`) and the list of runs in progress (`a` in
//! History). Rows come from `app::overrides::rows`, as the keys see them.
use super::{chrome, theme};
use crate::app::{
    App,
    overrides::{OverrideInput, Row, Section, join_words, shown},
};
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::{Clear, Paragraph, Wrap},
};
use robotrun_core::{
    overrides::{OFF, Origin, OverrideScope},
    robot_options::Kind,
};
use std::time::{Duration, UNIX_EPOCH};

/// Where a value comes from, as a short label and its color.
fn origin(origin: Origin) -> (&'static str, ratatui::style::Color) {
    match origin {
        Origin::Inherited => ("inherited", theme::MUTED),
        Origin::Persistent => ("every run", theme::INFO),
        Origin::Run => ("next run", theme::accent_color()),
        Origin::Managed => ("managed", theme::SPECIAL),
    }
}

/// The row's name, value, where the value comes from, and whether the layer
/// being edited changes it.
struct Cells {
    name: String,
    value: Option<String>,
    from: Option<(&'static str, ratatui::style::Color)>,
    mine: bool,
}

fn cells(row: &Row, scope: OverrideScope) -> Cells {
    let mine_of = |persistent: bool, run: bool| match scope {
        OverrideScope::Persistent => persistent,
        OverrideScope::Run => run,
    };
    match row {
        Row::Setting(setting) => {
            let value = if setting.effective.is_empty() {
                None
            } else if setting.list {
                Some(join_words(&setting.effective))
            } else {
                Some(setting.effective.join(" "))
            };
            // Robot's own default (a flag that is off) is not the configuration's.
            let default =
                setting.base.is_empty() || (setting.kind == Kind::Flag && setting.base == [OFF]);
            let from = if !setting.run.is_empty() {
                Some(origin(Origin::Run))
            } else if !setting.persistent.is_empty() {
                Some(origin(Origin::Persistent))
            } else if !default {
                Some(("config", theme::MUTED))
            } else {
                None
            };
            let managed = matches!(setting.kind, Kind::Managed(_)) && value.is_none();
            Cells {
                name: setting.label.to_owned(),
                value: value.or_else(|| managed.then(|| "set by RobotRun".to_owned())),
                from,
                mine: mine_of(!setting.persistent.is_empty(), !setting.run.is_empty()),
            }
        }
        Row::Variable(variable) => {
            let (value, from) = variable.effective();
            let from = match from {
                Origin::Inherited => ("config", theme::MUTED),
                other => origin(other),
            };
            Cells {
                name: variable.name.clone(),
                value: value.map(|value| shown(value, variable.sensitive())),
                from: Some(from),
                mine: mine_of(variable.persistent.is_some(), variable.run.is_some()),
            }
        }
        Row::Env(entry) => Cells {
            name: entry.name.clone(),
            value: (entry.value.as_deref()).map(|value| shown(value, entry.sensitive)),
            from: Some(origin(entry.origin)),
            mine: mine_of(entry.persistent.is_some(), entry.run.is_some()),
        },
    }
}

/// What an option does, for the lines above `layers`.
fn help(row: &Row) -> Option<String> {
    let Row::Setting(setting) = row else {
        return None;
    };
    let more = match setting.kind {
        Kind::Managed(why) => format!(" {why}"),
        Kind::Choice(choices) => format!(" One of {}.", choices.join(", ")),
        _ => String::new(),
    };
    Some(
        format!("{} {}{more}", setting.option, setting.help)
            .trim()
            .to_owned(),
    )
}

/// What each layer says about the cursor's row, for the line below the list.
fn layers(row: &Row) -> String {
    let mut parts = vec![];
    let mut part = |label: &str, value: String| parts.push(format!("{label}: {value}"));
    match row {
        Row::Setting(setting) => {
            let words = |items: &[String]| {
                if setting.list {
                    join_words(items)
                } else {
                    items.join(" ")
                }
            };
            for (label, items) in [
                ("config", &setting.base),
                ("every run", &setting.persistent),
                ("next run", &setting.run),
            ] {
                if !items.is_empty() {
                    part(label, words(items));
                }
            }
            if setting.list {
                parts.push("lists add up, config first".into());
            }
        }
        Row::Variable(variable) => {
            let sensitive = variable.sensitive();
            for (label, value) in [
                ("config", &variable.base),
                ("every run", &variable.persistent),
                ("next run", &variable.run),
            ] {
                if let Some(value) = value {
                    part(label, shown(value, sensitive));
                }
            }
        }
        Row::Env(entry) => {
            let change = |change: &Option<Option<String>>| {
                change.as_ref().map(|value| match value {
                    Some(value) => shown(value, entry.sensitive),
                    None => "unset".into(),
                })
            };
            match &entry.inherited {
                Some(value) => part("inherited", shown(value, entry.sensitive)),
                None => part("inherited", "not set".into()),
            }
            if let Some(value) = change(&entry.persistent) {
                part("every run", value);
            }
            if let Some(value) = change(&entry.run) {
                part("next run", value);
            }
            if entry.origin == Origin::Managed {
                parts.push("RobotRun sets it".into());
            }
        }
    }
    parts.join(" · ")
}

/// Lines kept for an option's description.
const HELP_LINES: usize = 3;

/// Columns `text` takes.
fn columns(text: &str) -> usize {
    Span::raw(text).width()
}

fn fit(text: &str, room: usize) -> String {
    let text = chrome::truncate(text, room);
    let pad = room.saturating_sub(columns(&text));
    format!("{text}{}", " ".repeat(pad))
}

/// The editor, over the whole body.
pub fn render(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let rows = app.override_rows();
    let Some(view) = &mut app.overrides else {
        return;
    };
    let border = theme::fg(theme::accent_color());
    let scope = view.scope;
    let pill = |label: &str, on: bool| {
        if on {
            theme::pill(label, theme::accent_color())
        } else {
            Span::styled(format!(" {label} "), theme::muted())
        }
    };
    let block = chrome::pane(true)
        .border_style(border)
        .title(chrome::lead(
            Line::styled(" Run environment ", theme::accent()),
            border,
        ))
        .title(chrome::trail(
            if area.width >= 80 {
                Line::from(vec![
                    Span::styled(" changing ", theme::muted()),
                    pill("next run", scope == OverrideScope::Run),
                    Span::raw(" "),
                    pill("every run", scope == OverrideScope::Persistent),
                    Span::styled(" Tab ", theme::muted()),
                ])
            } else {
                Line::from(vec![pill(
                    match scope {
                        OverrideScope::Run => "next run",
                        OverrideScope::Persistent => "every run",
                    },
                    true,
                )])
            },
            border,
        ));
    frame.render_widget(Clear, area);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let content = chrome::content(inner);
    if content.height < 4 || content.width < 20 {
        return;
    }
    let width = usize::from(content.width);

    let intro = match scope {
        OverrideScope::Run => {
            "Next run: used by the next run you start (and its automatic reruns), then cleared; never saved."
        }
        OverrideScope::Persistent => {
            "Every run: saved for this project until you clear it. Next-run values win over it."
        }
    };
    // A short screen keeps its rows for the list.
    let roomy = content.height >= 16;
    let mut top = vec![
        Line::styled(intro, theme::text()),
        Line::styled(
            "Only the Robot process gets these: never the virtual environment, project files or your shell.",
            theme::dim(),
        ),
    ];
    if !roomy {
        top.clear();
    }
    let top_height = top
        .iter()
        .map(|line| line.width().div_ceil(width).max(1))
        .sum::<usize>();
    if roomy {
        top.push(Line::raw(""));
    }

    // Below the list: the cursor row's layers, then the field in edit.
    let mut bottom: Vec<Line<'static>> = vec![];
    let cursor = view.cursor.min(rows.len().saturating_sub(1));
    if let Some(row) = rows.get(cursor) {
        // As many lines for a short description as for a long one: the list
        // above stays where it is as the cursor moves.
        let height = if roomy { HELP_LINES } else { 1 };
        let mut lines = super::source::wrap(&help(row).unwrap_or_default(), width);
        lines.resize(height, String::new());
        bottom.extend(
            lines
                .into_iter()
                .map(|line| Line::styled(line, theme::text())),
        );
        bottom.push(Line::styled(
            chrome::truncate(&layers(row), width),
            theme::dim(),
        ));
    }
    if let Some(input) = &view.input {
        bottom.extend(input_lines(input, width));
    }

    // Headings and rows: `Some(index)` for a row.
    let mut items: Vec<(Option<usize>, Line<'static>)> = vec![];
    let name_width = (rows.iter())
        .map(|row| columns(&cells(row, scope).name))
        .max()
        .unwrap_or(8)
        .clamp(8, (width / 3).max(8));
    let origin_width = 11;
    let value_width = width.saturating_sub(name_width + origin_width + 6);
    let heading = |of: Section| {
        let mut spans = vec![Span::styled(of.title(), theme::bold(theme::MUTED))];
        if !view.query.is_empty() {
            spans.push(Span::styled(
                format!("  filter: {}", view.query),
                theme::dim(),
            ));
        }
        if view.only_overridden {
            spans.push(Span::styled("  only overridden", theme::dim()));
        }
        Line::from(spans)
    };
    let focused = view.input.is_none();
    for of in [Section::Settings, Section::Variables, Section::Environment] {
        if !items.is_empty() {
            items.push((None, Line::raw("")));
        }
        items.push((None, heading(of)));
        let mut any = false;
        let mut group = "";
        for (index, row) in rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.section() == of)
        {
            any = true;
            if let Row::Setting(setting) = row
                && setting.group != group
            {
                group = setting.group;
                items.push((None, Line::styled(format!("  {group}"), theme::muted())));
            }
            let cells = cells(row, scope);
            let marker = if cells.mine {
                Span::styled(" ●", theme::fg(theme::accent_color()))
            } else {
                Span::raw("  ")
            };
            let value = match &cells.value {
                Some(value) => Span::styled(fit(value, value_width), theme::text()),
                None if of == Section::Environment => {
                    Span::styled(fit("unset", value_width), theme::dim())
                }
                None => Span::styled(fit("default", value_width), theme::dim()),
            };
            let from = match cells.from {
                Some((label, color)) => Span::styled(fit(label, origin_width), theme::fg(color)),
                None => Span::raw(" ".repeat(origin_width)),
            };
            let line = Line::from(vec![
                marker,
                Span::raw(" "),
                Span::styled(fit(&cells.name, name_width), theme::text()),
                Span::raw("  "),
                value,
                Span::raw(" "),
                from,
            ]);
            let line = theme::row(line, width, (index == cursor).then_some(focused), None);
            items.push((Some(index), line));
        }
        if !any {
            let none = match of {
                Section::Variables if view.query.is_empty() && !view.only_overridden => {
                    "  none · a adds one"
                }
                _ => "  none",
            };
            items.push((None, Line::styled(none, theme::dim())));
        }
    }
    let list_top = content.y + u16::try_from(top_height + usize::from(roomy)).unwrap_or(u16::MAX);
    let list_height = content
        .bottom()
        .saturating_sub(list_top)
        .saturating_sub(u16::try_from(bottom.len()).unwrap_or(u16::MAX));
    let viewport = usize::from(list_height);
    // Keep the cursor's row in view, with its heading when it is the first.
    let at = (items.iter())
        .position(|(row, _)| *row == Some(cursor))
        .unwrap_or(0);
    if at < view.offset {
        view.offset = at.saturating_sub(1);
    } else if viewport > 0 && at >= view.offset + viewport {
        view.offset = at + 1 - viewport;
    }
    view.offset = view.offset.min(items.len().saturating_sub(viewport));
    let offset = view.offset;

    frame.render_widget(
        Paragraph::new(top).wrap(Wrap { trim: false }),
        Rect {
            height: list_top.saturating_sub(content.y).min(content.height),
            ..content
        },
    );
    let list = Rect {
        y: list_top,
        height: list_height,
        ..content
    };
    let shown_items: Vec<Line<'static>> = (items.iter().skip(offset).take(viewport))
        .map(|(_, line)| line.clone())
        .collect();
    frame.render_widget(Paragraph::new(shown_items), list);
    chrome::scrollbar(frame, list, offset, viewport, items.len(), true);
    let below = Rect {
        y: list.bottom(),
        height: content.bottom().saturating_sub(list.bottom()),
        ..content
    };
    frame.render_widget(Paragraph::new(bottom), below);
}

/// The field in edit: its prompt and text, then why Enter refused it.
fn input_lines(input: &OverrideInput, width: usize) -> Vec<Line<'static>> {
    let prompt = format!("{}: ", input.prompt());
    let text = input.shown();
    // The end of a long value stays in view, where the typing happens.
    let room = width.saturating_sub(columns(&prompt) + 2);
    let tail: String = {
        let chars: Vec<char> = text.chars().collect();
        let mut taken = 0;
        let mut start = chars.len();
        while start > 0 && taken + columns(&chars[start - 1].to_string()) <= room {
            start -= 1;
            taken += columns(&chars[start].to_string());
        }
        chars[start..].iter().collect()
    };
    let mut lines = vec![Line::from(vec![
        Span::styled(prompt, theme::accent()),
        Span::styled(tail, theme::text()),
        Span::styled("▏", theme::accent()),
    ])];
    match &input.error {
        Some(error) => lines.push(Line::styled(
            chrome::truncate(error, width),
            theme::fg(theme::FAIL),
        )),
        None => lines.push(Line::styled(
            match &input.target {
                crate::app::overrides::Target::Setting(_) => {
                    "Empty clears this layer's value · lists are words: quote one with spaces"
                }
                crate::app::overrides::Target::Search => "Narrows the options and the variables",
                crate::app::overrides::Target::ResultsDir => {
                    "Every run of the project gets a new folder in it · empty: the configuration's"
                }
                crate::app::overrides::Target::NewVariable
                | crate::app::overrides::Target::NewEnv => {
                    "Type NAME=value · Enter adds it to this layer"
                }
                _ => "Empty removes this layer's value",
            },
            theme::dim(),
        )),
    }
    lines
}

/// The list of other runs in progress, as a modal.
pub fn attach(frame: &mut Frame<'_>, app: &App, screen: Rect) {
    let Some(cursor) = app.attach else {
        return;
    };
    let runs = app.session.live_runs();
    let cursor = cursor.min(runs.len().saturating_sub(1));
    let now = app.clock.wall();
    let mut lines = vec![
        Line::styled(
            "Attach shows its progress and console here; it runs on either way.",
            theme::dim(),
        ),
        Line::raw(""),
    ];
    let width = 72usize;
    for (index, run) in runs.iter().enumerate() {
        let manifest = run.manifest.as_deref();
        let label = (manifest.map(|manifest| manifest.label.as_str()))
            .filter(|label| !label.is_empty())
            .unwrap_or(&run.id)
            .to_owned();
        let started = manifest
            .map(|manifest| UNIX_EPOCH + Duration::from_millis(manifest.started_unix_ms))
            .map(|then| format!("started {}", chrome::ago(then, now)))
            .unwrap_or_default();
        let line = Line::from(vec![
            Span::styled(" ● ", theme::accent()),
            Span::styled(fit(&label, 40), theme::text()),
            Span::raw(" "),
            Span::styled(fit(&started, 24), theme::muted()),
        ]);
        lines.push(theme::row(
            line,
            width - 4,
            (index == cursor).then_some(true),
            None,
        ));
    }
    let height = u16::try_from(lines.len() + 3).unwrap_or(u16::MAX);
    let inner = chrome::modal(
        frame,
        screen,
        u16::try_from(width).unwrap_or(u16::MAX),
        height,
        chrome::modal_block("Runs in progress"),
    );
    frame.render_widget(Paragraph::new(lines), inner);
}

/// One line above History while runs are in progress elsewhere or the active
/// run was reconnected to; `None` when there is nothing to say.
pub fn history_banner(app: &App) -> Option<Line<'static>> {
    let session = &app.session;
    let others = session.live_runs().len();
    let mut spans = vec![];
    if let Some(adoption) = &session.run().adoption
        && session.run().active()
    {
        spans.push(Span::styled("● ", theme::accent()));
        spans.push(Span::styled(
            if adoption.owner {
                "Reconnected run: recorded here when it ends"
            } else {
                "Watching a run another RobotRun records"
            },
            theme::text(),
        ));
    }
    if others > 0 {
        if !spans.is_empty() {
            spans.push(Span::styled(" · ", theme::muted()));
        }
        let s = if others == 1 { "" } else { "s" };
        spans.push(Span::styled(
            format!("{others} other run{s} in progress "),
            theme::text(),
        ));
        spans.push(theme::keycap("a"));
        spans.push(Span::styled(" attach", theme::muted()));
    }
    (!spans.is_empty()).then(|| Line::from(spans))
}
