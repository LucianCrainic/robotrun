//! Help content for the workspace overlay; the owner draws its outer modal frame.
use super::theme;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};

pub fn render(frame: &mut Frame<'_>, area: Rect, scroll: usize) {
    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(2)])
        .split(area);
    frame.render_widget(
        Paragraph::new(lines())
            .wrap(Wrap { trim: false })
            .scroll((scroll.min(u16::MAX as usize) as u16, 0)),
        sections[0],
    );
    frame.render_widget(Paragraph::new(hints(area.width)), sections[1]);
}
/// The footer; keys are the spans in `theme::key_style()`.
pub(super) fn hints(width: u16) -> Vec<Line<'static>> {
    if width < 48 {
        vec![
            Line::from(vec![
                Span::styled(" ↑/↓ ", theme::key_style()),
                Span::styled(" Scroll", theme::muted()),
            ]),
            Line::from(vec![
                Span::styled(" Esc / ? ", theme::key_style()),
                Span::styled(" Close", theme::muted()),
            ]),
        ]
    } else {
        vec![
            Line::raw(""),
            Line::from(vec![
                Span::styled(" ↑/↓ PgUp/PgDn ", theme::key_style()),
                Span::styled(" Scroll   ", theme::muted()),
                Span::styled(" Esc / ? ", theme::key_style()),
                Span::styled(" Close", theme::muted()),
            ]),
        ]
    }
}
/// The help text; keys are the spans in `theme::key_style()`.
pub(super) fn lines() -> Vec<Line<'static>> {
    vec![
        Line::styled(
            "Browse on the left. Inspect and run on the right.",
            theme::subtle(),
        ),
        Line::raw(""),
        section("Workspace"),
        shortcut("j/k  ↑/↓", "Move in the focused pane"),
        shortcut("Tab", "Switch focus between explorer and right pane"),
        shortcut("1  2  3", "Show Source / Output / Results on the right"),
        shortcut("[  ]", "Previous / next tab"),
        shortcut("h/l  ←/→", "Collapse / expand explorer groups"),
        shortcut("-  +", "Collapse / expand every group"),
        shortcut("Enter", "Inspect a test or expand a group"),
        shortcut("Space", "Select a test, suite, or directory recursively"),
        shortcut("a / u", "Select all matching / clear selection"),
        shortcut(
            "PgUp/PgDn",
            "Scroll the inspector, output, or result message",
        ),
        shortcut("R", "Refresh source metadata"),
        Line::raw(""),
        section("Run"),
        shortcut("t", "Run the test, suite or directory under the cursor"),
        shortcut("r", "Review the current selection before execution"),
        shortcut("s", "Cycle execution scope while exploring"),
        shortcut("←/→", "Change scope in the execution review"),
        shortcut("Enter / Esc", "Execute / close the review"),
        shortcut("G", "Follow the newest output lines"),
        shortcut("c", "Cancel the active run, with confirmation"),
        shortcut("r in Output", "Review a rerun of the previous exact plan"),
        shortcut("t in Results", "Rerun the highlighted result (also Enter)"),
        shortcut("F", "Rerun the failures of the last run"),
        Line::raw(""),
        section("Filter popup"),
        shortcut("f", "Open filters without leaving the explorer"),
        shortcut("/  s  d", "Edit name, suite, or directory"),
        shortcut("e", "Edit the Boolean tag expression"),
        shortcut("j/k Space", "Choose a tag and add it to the expression"),
        shortcut("& | ! ( )", "Add AND, OR, NOT and parentheses"),
        shortcut("Tab", "Cycle editable fields and the tag list"),
        shortcut("Enter", "Finish an edit; outside text, apply the draft"),
        shortcut("Ctrl+Enter", "Apply directly from a text field"),
        shortcut("Esc", "Finish an edit; outside text, cancel the draft"),
        Line::styled(
            "Example: (smoke OR integration) AND NOT unstable",
            theme::muted(),
        ),
        Line::raw(""),
        section("General"),
        shortcut("? / Esc", "Open or close help / return explorer focus"),
        shortcut("q / Ctrl+C", "Quit; active runs require confirmation"),
        shortcut("Ctrl+U", "Clear the active text field"),
        Line::raw(""),
        Line::styled(
            "Browsing filters and execution selection remain independent.",
            theme::muted(),
        ),
        Line::styled(
            "t runs one target without changing your selection.",
            theme::muted(),
        ),
    ]
}
fn section(title: &str) -> Line<'static> {
    Line::styled(title.to_uppercase(), theme::accent())
}
fn shortcut(keys: &str, action: &'static str) -> Line<'static> {
    let pad = 14usize.saturating_sub(keys.chars().count() + 2);
    Line::from(vec![
        Span::styled(format!(" {keys} "), theme::key_style()),
        Span::raw(" ".repeat(pad)),
        Span::styled(action, theme::subtle()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};
    #[test]
    fn tiny_help_keeps_close_hint_visible() {
        let mut terminal = Terminal::new(TestBackend::new(30, 6)).unwrap();
        terminal
            .draw(|frame| render(frame, frame.area(), 0))
            .unwrap();
        let text: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(text.contains("Esc / ?"));
        assert!(text.contains("Close"));
    }
}
