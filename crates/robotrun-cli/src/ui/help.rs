//! The help screen (design §9): the keymap table grouped by context,
//! generated from `ui/keymap.rs`, in as many columns as fit.
use super::{chrome, keymap, theme};
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::Paragraph,
};

/// Width of the keys column.
const KEYS: usize = 14;
/// Width of one column of groups.
const COLUMN: usize = KEYS + 34;

pub fn render(frame: &mut Frame<'_>, area: Rect, scroll: &mut usize) {
    let border = theme::border(true);
    let block = chrome::pane(true)
        .title(chrome::lead(
            Line::styled(" Keyboard guide ", theme::accent()),
            border,
        ))
        .title_bottom(chrome::lead(
            Line::from(vec![
                Span::raw(" "),
                theme::keycap("Esc"),
                Span::styled(" close · ", theme::muted()),
                theme::keycap("j/k"),
                Span::styled(" scroll ", theme::muted()),
            ]),
            border,
        ));
    let inner = block.inner(area);
    frame.render_widget(ratatui::widgets::Clear, area);
    frame.render_widget(block, area);
    if inner.is_empty() {
        return;
    }
    let content = super::layout::padded(inner);
    let columns = (usize::from(content.width) / COLUMN).max(1);
    let mut stacks: Vec<Vec<Line<'static>>> = vec![vec![]; columns];
    for (title, rows) in groups() {
        // Each group goes to the shortest column, so columns stay balanced.
        let stack = stacks
            .iter_mut()
            .min_by_key(|stack| stack.len())
            .expect("one column");
        if !stack.is_empty() {
            stack.push(Line::raw(""));
        }
        stack.push(Line::styled(title.to_uppercase(), theme::accent()));
        for (keys, label) in rows {
            let pad = KEYS.saturating_sub(Span::raw(keys.as_str()).width());
            stack.push(Line::from(vec![
                Span::styled(keys, theme::key_style()),
                Span::raw(" ".repeat(pad.max(1))),
                Span::styled(label, theme::text()),
            ]));
        }
    }
    let height = usize::from(content.height);
    let total = stacks.iter().map(Vec::len).max().unwrap_or(0);
    *scroll = (*scroll).min(total.saturating_sub(height));
    let width = content.width / columns as u16;
    for (at, stack) in stacks.into_iter().enumerate() {
        let rect = Rect {
            x: content.x + width * at as u16,
            width,
            ..content
        };
        let lines: Vec<Line> = stack.into_iter().skip(*scroll).take(height).collect();
        frame.render_widget(Paragraph::new(lines), rect);
    }
    chrome::scrollbar(frame, inner, *scroll, height, total, true);
}

/// The help groups: a context's title and its (keys, label) rows.
pub fn groups() -> Vec<(&'static str, Vec<(String, &'static str)>)> {
    keymap::help()
        .into_iter()
        .map(|(context, rows)| (context.title(), rows))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};
    #[test]
    fn tiny_help_keeps_close_hint_visible() {
        let mut terminal = Terminal::new(TestBackend::new(30, 6)).unwrap();
        let mut scroll = 0;
        terminal
            .draw(|frame| render(frame, frame.area(), &mut scroll))
            .unwrap();
        let text: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(text.contains("Esc"));
        assert!(text.contains("close"));
    }
}
