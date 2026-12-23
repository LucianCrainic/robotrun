//! The modal the session waits on: the stop prompt, a delete confirmation,
//! a review (a merge review is History's), or the environment picker. One at
//! a time, most urgent first, in the shared modal frame.
use super::{chrome, history, picker, theme};
use crate::app::{App, plural};
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::{Padding, Paragraph, Wrap},
};
use robotrun_core::{
    execution::{PlanKind, Scope},
    session::Review,
};

/// Whether a modal is open (the workspace behind it recedes).
pub fn open(app: &App) -> bool {
    let session = &app.session;
    session.cancel_prompt().is_some()
        || session.pending_delete().is_some()
        || session.review().is_some()
        || app.picker.is_some()
        || app.attach.is_some()
}

pub fn render(frame: &mut Frame<'_>, app: &mut App, screen: Rect) {
    if let Some(prompt) = app.session.cancel_prompt() {
        cancel(frame, prompt.quit, screen);
    } else if let Some(ids) = app.session.pending_delete() {
        // The confirmation clamps its scroll to what it shows.
        let ids = ids.to_vec();
        history::delete_confirm(frame, app, &ids, screen);
    } else if let Some(review) = app.session.review() {
        match &review.plan {
            Ok(plan) if matches!(plan.kind, PlanKind::Merge { .. }) => {
                history::merge_review(frame, app, screen);
            }
            _ => self::review(frame, app, review, screen),
        }
    } else if app.picker.is_some() {
        picker::render(frame, app, screen);
    } else if app.attach.is_some() {
        super::overrides::attach(frame, app, screen);
    }
}

fn padded_block(title: &str) -> ratatui::widgets::Block<'static> {
    chrome::modal_block(title).padding(Padding::new(2, 2, 1, 0))
}

fn cancel(frame: &mut Frame<'_>, quit: bool, screen: Rect) {
    let mut buttons = chrome::button("Enter", "stop", theme::FAIL);
    if quit {
        buttons.push(Span::raw("    "));
        buttons.extend(chrome::button("l", "quit, leave it running", theme::INFO));
    }
    buttons.push(Span::raw("    "));
    buttons.extend(chrome::button("Esc", "keep running", theme::MUTED));
    let lines = vec![
        Line::styled(
            "Terminate the active Robot Framework process group?",
            theme::bold(theme::FG),
        ),
        Line::styled(
            "Partial output.xml may not contain complete results.",
            theme::muted(),
        ),
        Line::styled(
            if quit {
                "RobotRun will quit after the process has stopped. Leave it running and the next RobotRun reconnects to it."
            } else {
                "The explorer and previous source selection will remain available."
            },
            theme::muted(),
        ),
        Line::raw(""),
        Line::from(buttons),
    ];
    let inner = chrome::modal(
        frame,
        screen,
        80,
        if quit { 10 } else { 9 },
        padded_block("Stop the run?"),
    );
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

fn review(frame: &mut Frame<'_>, app: &App, review: &Review, screen: Rect) {
    let session = &app.session;
    let scope = session.scope();
    let filter = session.filter();
    let mut lines = vec![];
    if let Some(target) = &review.target {
        lines.push(Line::from(vec![
            Span::styled(format!("{:<11}", "Run"), theme::muted()),
            Span::styled(target.label.clone(), theme::bold(theme::FG)),
        ]));
    } else {
        let mut spans = vec![Span::styled(format!("{:<11}", "Scope"), theme::muted())];
        for option in [
            Scope::SelectedMatching,
            Scope::Selected,
            Scope::Matching,
            Scope::Project,
        ] {
            spans.push(if option == scope {
                theme::pill(chrome::scope_label(option), theme::accent_color())
            } else {
                Span::styled(format!(" {} ", chrome::scope_label(option)), theme::muted())
            });
            spans.push(Span::raw(" "));
        }
        lines.push(Line::from(spans));
        lines.push(Line::styled(
            format!("{:<11}{}  ·  ←/→ to change", "", scope),
            theme::dim(),
        ));
    }
    lines.push(Line::raw(""));
    if let Ok(plan) = &review.plan {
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
        lines.push(chrome::field(
            "Tags",
            if plan.filter_expression.is_empty() {
                "(none)".to_owned()
            } else {
                plan.filter_expression.clone()
            },
        ));
        if [&filter.search, &filter.suite, &filter.directory]
            .iter()
            .any(|value| !value.is_empty())
        {
            lines.push(chrome::field(
                "Browsing",
                format!(
                    "name: {}  suite: {}  directory: {}",
                    filter.search, filter.suite, filter.directory
                ),
            ));
        }
        lines.push(chrome::field("Directory", app.display_path(&plan.cwd)));
        lines.push(chrome::field("Engine", app.display_text(&plan.program)));
        lines.push(chrome::field("Output", app.display_path(&plan.output_dir)));
        // `A` sets it; this is where a run's reruns are stated.
        let reruns = session.rerun_failed();
        if reruns > 0 {
            lines.push(Line::from(vec![
                Span::styled(format!("{:<11}", "Failures"), theme::muted()),
                Span::styled(
                    format!("rerun automatically up to {reruns}×"),
                    theme::text(),
                ),
                Span::styled("  ·  A changes", theme::dim()),
            ]));
        }
        // Execution overrides set in the GUI (or the project state): stated
        // here, values of sensitive names masked.
        if !plan.env.is_empty() {
            let shown: Vec<String> = (plan.env.iter())
                .map(|(name, value)| match value {
                    None => format!("-{name}"),
                    Some(_) if robotrun_core::overrides::is_sensitive(name) => {
                        format!("{name}={}", robotrun_core::overrides::MASK)
                    }
                    Some(value) => format!("{name}={value}"),
                })
                .collect();
            lines.push(chrome::field("Env", app.display_text(&shown.join("  "))));
        }
        if let Some((path, _)) = &plan.selection_file {
            lines.push(chrome::field(
                "Manifest",
                format!(
                    "{} (native selection, written on start)",
                    app.display_path(path)
                ),
            ));
        }
        lines.push(Line::raw(""));
        lines.push(Line::styled(
            "Command (arguments are passed directly, without a shell)",
            theme::muted(),
        ));
        lines.push(Line::styled(
            app.display_text(&plan.command_display()),
            theme::text(),
        ));
        lines.push(Line::raw(""));
        let count = plan.test_ids.len();
        lines.push(Line::from(
            [
                chrome::button(
                    "Enter",
                    format!("run {count} test{}", plural(count)),
                    theme::accent_color(),
                ),
                vec![Span::raw("    ")],
                chrome::button("Esc", "cancel", theme::MUTED),
            ]
            .concat(),
        ));
    } else {
        // The notice that opened the review explains why it cannot run.
        lines.extend([
            Line::styled(app.notice.clone(), theme::fg(theme::FAIL)),
            Line::raw(""),
            Line::styled(
                if review.target.is_some() {
                    "Esc closes this review."
                } else {
                    "Choose a scope with ← / →, or Esc to update selection and filters."
                },
                theme::muted(),
            ),
        ]);
    }
    // Room for the lines, a little more for the ones that wrap.
    let height = (lines.len() as u16 + 5).min(28);
    let inner = chrome::modal(frame, screen, 100, height, padded_block("Review run"));
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((app.dialog_scroll.min(usize::from(u16::MAX)) as u16, 0)),
        inner,
    );
}
