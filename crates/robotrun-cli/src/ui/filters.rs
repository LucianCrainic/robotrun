//! The filter popup is a live draft. Its owner supplies the modal frame and apply/cancel behavior.
use super::theme;
use crate::app::App;
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};
use robotrun_core::protocol::FilterField;

pub fn render(frame: &mut Frame<'_>, app: &App, area: Rect) {
    if area.height < 12 || area.width < 36 {
        compact(frame, app, area);
        return;
    }
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(5),
            Constraint::Length(if app.session.filter_error().is_some() {
                2
            } else {
                1
            }),
            Constraint::Min(1),
            Constraint::Length(3),
        ])
        .split(area);
    fields(frame, app, rows[0]);
    counts(frame, app, rows[1]);
    if area.width >= 68 {
        let columns = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(44),
                Constraint::Length(2),
                Constraint::Min(1),
            ])
            .split(rows[2]);
        tags(frame, app, columns[0]);
        matches(frame, app, columns[2]);
    } else {
        // Keep the entire tag name and count usable on narrow terminals. The draft's
        // total remains above, and the explorer behind the popup previews matching tests.
        tags(frame, app, rows[2]);
    }
    hints(frame, app, rows[3]);
}

fn compact(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let session = &app.session;
    let editing = app.input.is_some();
    let footer_height = if editing { 2 } else { 1 };
    let rows =
        Layout::vertical([Constraint::Min(0), Constraint::Length(footer_height)]).split(area);
    let mut lines = vec![
        Line::styled("Resize to edit filters", theme::accent()),
        Line::styled(
            format!(
                "{} matches · {} selected",
                session.matching().len(),
                session.selected_matching()
            ),
            theme::muted(),
        ),
    ];
    if let Some(error) = session.filter_error() {
        lines.push(Line::styled(
            format!("Invalid draft: {error}"),
            Style::default().fg(theme::RED),
        ));
    } else if !session.filter().expression.is_empty() {
        lines.push(Line::styled(
            &session.filter().expression,
            Style::default().fg(theme::MAGENTA),
        ));
    }
    frame.render_widget(Paragraph::new(lines), rows[0]);
    let actions = if editing {
        vec![
            Line::from(vec![
                keycap("Ctrl+Enter"),
                Span::styled(" Apply", theme::text()),
            ]),
            Line::from(vec![
                keycap("Esc"),
                Span::styled(" Finish field", theme::muted()),
            ]),
        ]
    } else {
        vec![Line::from(vec![
            keycap("Enter"),
            Span::styled(" Apply  ", theme::text()),
            keycap("Esc"),
            Span::styled(" Cancel", theme::muted()),
        ])]
    };
    frame.render_widget(Paragraph::new(actions), rows[1]);
}

fn fields(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let filter = app.session.filter();
    let mut y = area.y;
    for (field, label, value, key, placeholder) in [
        (
            FilterField::Search,
            "Name",
            &filter.search,
            "/",
            "Any test name",
        ),
        (FilterField::Suite, "Suite", &filter.suite, "s", "Any suite"),
        (
            FilterField::Directory,
            "Directory",
            &filter.directory,
            "d",
            "Any directory",
        ),
        (
            FilterField::Expression,
            "Tags",
            &filter.expression,
            "e",
            "Any tag; choose tags below or type an expression",
        ),
    ] {
        let height = if field == FilterField::Expression {
            2
        } else {
            1
        };
        let row = Rect::new(
            area.x,
            y,
            area.width,
            height.min(area.bottom().saturating_sub(y)),
        );
        y = y.saturating_add(height);
        let parts = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(14), Constraint::Min(1)])
            .split(row);
        let focused = app.input == Some(field);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    format!("{label:<10}"),
                    if focused {
                        theme::accent()
                    } else {
                        theme::muted()
                    },
                ),
                keycap(key),
            ])),
            parts[0],
        );
        let text = if value.is_empty() && !focused {
            placeholder.to_owned()
        } else {
            format!("{value}{}", if focused { "▏" } else { "" })
        };
        let style = if focused {
            theme::accent()
        } else if value.is_empty() {
            theme::muted()
        } else {
            theme::text()
        };
        if focused {
            // Keep the insertion point visible even for a long expression or path.
            let width = Line::raw(text.as_str()).width();
            let horizontal = width.saturating_sub(parts[1].width as usize);
            frame.render_widget(
                Paragraph::new(text)
                    .style(style)
                    .scroll((0, horizontal.min(u16::MAX as usize) as u16)),
                parts[1],
            );
        } else {
            frame.render_widget(
                Paragraph::new(text).style(style).wrap(Wrap { trim: false }),
                parts[1],
            );
        }
    }
}

fn counts(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let session = &app.session;
    let mut lines = vec![Line::from(vec![
        Span::styled(
            format!("{}", session.matching().len()),
            Style::default().fg(theme::CYAN),
        ),
        Span::styled(
            if session.filter_error().is_some() {
                " prior matches  ·  "
            } else {
                " matches  ·  "
            },
            theme::muted(),
        ),
        Span::styled(
            format!("{}", session.selected_matching()),
            Style::default().fg(theme::accent_color()),
        ),
        Span::styled(" selected matches", theme::muted()),
    ])];
    if let Some(error) = session.filter_error() {
        lines.push(Line::styled(
            format!("Invalid draft: {error}"),
            Style::default().fg(theme::RED),
        ));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn tags(frame: &mut Frame<'_>, app: &App, area: Rect) {
    if area.height == 0 {
        return;
    }
    let project = app.session.project();
    let matching_tests = app.session.matching();
    let header = Rect::new(area.x, area.y, area.width, 1);
    frame.render_widget(
        Paragraph::new(Line::styled("Tags · matching / total", theme::muted())),
        header,
    );
    let body = Rect::new(
        area.x,
        area.y.saturating_add(1),
        area.width,
        area.height.saturating_sub(1),
    );
    let height = body.height as usize;
    let offset = app.tag_cursor.saturating_sub(height.saturating_sub(1));
    let digits = project.tests.len().max(1).to_string().len();
    let count_width = (digits * 2 + 3).min(area.width as usize) as u16;
    for (row, (i, (tag, tests))) in project
        .tags
        .iter()
        .enumerate()
        .skip(offset)
        .take(height)
        .enumerate()
    {
        let matching = tests
            .iter()
            .filter(|index| matching_tests.binary_search(index).is_ok())
            .count();
        let focused = app.input.is_none() && app.tag_cursor == i;
        let row_area = Rect::new(body.x, body.y + row as u16, body.width, 1);
        let columns = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(1), Constraint::Length(count_width)])
            .split(row_area);
        // The focused row is one accent band; its spans inherit the band.
        let (row_style, tag_style, count_style, total_style) = if focused {
            let plain = Style::default();
            (theme::cursor(), plain, plain, plain)
        } else {
            (
                Style::default(),
                theme::fg(theme::MAGENTA),
                theme::fg(theme::CYAN),
                theme::muted(),
            )
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::raw(if focused { "› " } else { "  " }),
                Span::styled(tag, tag_style),
            ]))
            .style(row_style),
            columns[0],
        );
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(matching.to_string(), count_style),
                Span::styled(format!(" / {}", tests.len()), total_style),
            ]))
            .alignment(Alignment::Right)
            .style(row_style),
            columns[1],
        );
    }
    if project.tags.is_empty() {
        frame.render_widget(
            Paragraph::new("No static tags discovered").style(theme::muted()),
            body,
        );
    }
}

fn matches(frame: &mut Frame<'_>, app: &App, area: Rect) {
    if area.height == 0 {
        return;
    }
    let session = &app.session;
    let header = Rect::new(area.x, area.y, area.width, 1);
    frame.render_widget(
        Paragraph::new(Line::styled("Matching tests", theme::muted())),
        header,
    );
    let body = Rect::new(
        area.x,
        area.y.saturating_add(1),
        area.width,
        area.height.saturating_sub(1),
    );
    if session.matching().is_empty() {
        frame.render_widget(
            Paragraph::new("No matches. A matching scope cannot run with an empty result.")
                .style(theme::muted())
                .wrap(Wrap { trim: false }),
            body,
        );
        return;
    }
    let lines: Vec<_> = session
        .matching()
        .iter()
        .take(body.height as usize)
        .map(|&i| {
            let test = &session.project().tests[i];
            Line::from(vec![
                Span::styled(
                    if session.selected().contains(&test.id) {
                        "● "
                    } else {
                        "· "
                    },
                    Style::default().fg(theme::accent_color()),
                ),
                Span::raw(&test.name),
                Span::styled(
                    format!(
                        "  · {}",
                        test.suite_name
                            .rsplit('.')
                            .next()
                            .unwrap_or(&test.suite_name)
                    ),
                    theme::muted(),
                ),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), body);
}

fn keycap(key: &str) -> Span<'_> {
    Span::styled(format!(" {key} "), theme::key_style())
}
/// The popup's legend and buttons. The footer is the home of context keys
/// (ADR 0002 §7): the legend names only keys the footer leaves out (the
/// expression operators, reset), and the buttons are the popup's own answer
/// (apply or leave), as in every dialog.
fn hints(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let invalid = app.session.filter_error().is_some();
    let apply_style = Style::default().fg(if invalid { theme::RED } else { theme::CYAN });
    let lines = if app.input.is_some() {
        vec![
            Line::styled("Type to edit; previews update as you type.", theme::muted()),
            Line::raw(""),
            Line::from(vec![
                keycap("Ctrl+Enter"),
                Span::styled(" Apply  ", apply_style),
                keycap("Esc"),
                Span::styled(" Finish field", theme::muted()),
            ]),
        ]
    } else {
        vec![
            Line::from(vec![
                keycap("&"),
                Span::styled(" AND  ", theme::muted()),
                keycap("|"),
                Span::styled(" OR  ", theme::muted()),
                keycap("!"),
                Span::styled(" NOT  ", theme::muted()),
                keycap("( )"),
                Span::styled(" Group  ", theme::muted()),
                keycap("u"),
                Span::styled(" Reset", theme::muted()),
            ]),
            Line::raw(""),
            Line::from(vec![
                keycap("Enter"),
                Span::styled(
                    if invalid { " Fix draft  " } else { " Apply  " },
                    apply_style,
                ),
                keycap("Esc"),
                Span::styled(" Cancel", theme::muted()),
            ]),
        ]
    };
    frame.render_widget(Paragraph::new(lines), area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::app_for;
    use ratatui::{Terminal, backend::TestBackend};
    use robotrun_core::model::{Project, Test};
    fn rendered(width: u16, height: u16, editing: bool) -> String {
        let mut project = Project::default();
        project.tests.push(Test {
            id: "one".into(),
            name: "Valid Login".into(),
            tags: vec!["smoke".into()],
            ..Test::default()
        });
        project.tags.insert("smoke".into(), vec![0]);
        let mut app = app_for(project);
        if editing {
            app.input = Some(FilterField::Expression);
        }
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| render(frame, &app, frame.area()))
            .unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }
    #[test]
    fn popup_has_apply_cancel_and_visible_tag_counts_at_narrow_sizes() {
        for (width, height) in [(96, 21), (48, 16)] {
            let text = rendered(width, height, false);
            for expected in ["1 matches", "smoke", "1 / 1", "Apply", "Cancel"] {
                assert!(
                    text.contains(expected),
                    "{width}×{height} omitted {expected}"
                );
            }
        }
        assert!(rendered(48, 16, true).contains("Ctrl+Enter"));
    }
    #[test]
    fn the_legend_leaves_the_footers_keys_to_the_footer() {
        let (_directory, mut app) = crate::testing::small();
        crate::testing::press(&mut app, crossterm::event::KeyCode::Char('f'));
        let screen = crate::testing::screen(&mut app, 120, 35);
        let (body, footer) = screen.rsplit_once('\n').unwrap();
        // The footer offers add tag, expression and fields; the popup does not.
        for (key, label) in [("Space", "add tag"), ("e", "expression"), ("Tab", "fields")] {
            assert!(footer.contains(&format!("{key} {label}")), "{footer}");
        }
        for repeated in ["Add tag", "Edit expression", "Fields"] {
            assert!(!body.contains(repeated), "{repeated:?} twice:\n{screen}");
        }
        // What only the popup says: operators, reset, its buttons.
        for own in ["AND", "Group", "Reset", "Apply", "Cancel"] {
            assert!(body.contains(own), "{own:?} missing:\n{screen}");
        }
    }

    #[test]
    fn tiny_popup_reserves_apply_and_cancel_actions() {
        let text = rendered(30, 6, false);
        for expected in ["Resize to edit filters", "Apply", "Cancel"] {
            assert!(text.contains(expected), "tiny popup omitted {expected}");
        }
        let text = rendered(30, 6, true);
        assert!(text.contains("Ctrl+Enter"));
        assert!(text.contains("Finish field"));
    }
}
