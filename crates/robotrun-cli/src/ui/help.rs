//! The help screen (design §9): a one-screen cheat sheet of what you do,
//! grouped by task, not a dump of the keymap. Dialogs, the picker and text
//! fields show their own keys in the footer, so they are not repeated here.
//! Every row names the bindings it documents, and a test checks each key
//! against `ui/keymap.rs`, so the sheet cannot drift from the keys.
use super::{chrome, keymap::Action, keymap::Context, theme};
use crate::app::Pane;
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::{Clear, Paragraph},
};

/// One row: the keys as printed, what they do, and the bindings behind them.
pub struct Row {
    pub keys: &'static str,
    pub label: &'static str,
    /// What the keys do in the keymap; read by the test that keeps the sheet true.
    #[cfg_attr(not(test), expect(dead_code))]
    pub bindings: &'static [(Context, Action)],
}
/// A group of rows under a heading.
pub struct Section {
    pub title: &'static str,
    pub rows: &'static [Row],
}

const fn row(
    keys: &'static str,
    label: &'static str,
    bindings: &'static [(Context, Action)],
) -> Row {
    Row {
        keys,
        label,
        bindings,
    }
}

use Action as A;
use Context as C;

/// The sheet, in reading order: left column first.
pub static SECTIONS: &[Section] = &[
    Section {
        title: "Run",
        rows: &[
            row(
                "t",
                "run what is under the cursor",
                &[(C::Global, A::RunCursor)],
            ),
            row(
                "r",
                "review, then run the selection",
                &[(C::Global, A::ReviewSelection)],
            ),
            row("F", "rerun what failed", &[(C::Global, A::RerunFailed)]),
            row("c", "cancel the running tests", &[(C::Global, A::Cancel)]),
            row(
                "A",
                "rerun failures automatically",
                &[(C::Global, A::CycleRerun)],
            ),
            row(
                "M",
                "monitor the run full screen",
                &[(C::Global, A::OpenMonitor)],
            ),
            row("s", "choose what r runs", &[(C::Explorer, A::CycleScope)]),
            row(
                "e",
                "pick the Python environment",
                &[(C::Global, A::OpenPicker)],
            ),
        ],
    },
    Section {
        title: "Select and filter",
        rows: &[
            row(
                "Space",
                "select or unselect",
                &[(C::Explorer, A::ToggleSelection)],
            ),
            row(
                "a  u",
                "select all matching · clear",
                &[
                    (C::Explorer, A::SelectAll),
                    (C::Explorer, A::ClearSelection),
                ],
            ),
            row("/", "search test names", &[(C::Global, A::Search)]),
            row(
                "f",
                "filter by tags, suite, directory",
                &[(C::Global, A::OpenFilters)],
            ),
        ],
    },
    Section {
        title: "Move",
        rows: &[
            row(
                "j  k",
                "down · up (or ↓ ↑)",
                &[(C::Explorer, A::Down), (C::Explorer, A::Up)],
            ),
            row(
                "h  l",
                "collapse · expand (or ← →)",
                &[(C::Explorer, A::CollapseOrParent), (C::Explorer, A::Expand)],
            ),
            row(
                "-  +",
                "collapse all · expand all",
                &[(C::Explorer, A::CollapseAll), (C::Explorer, A::ExpandAll)],
            ),
            row(
                "g  G",
                "first · last",
                &[(C::Explorer, A::Top), (C::Explorer, A::Bottom)],
            ),
            row(
                "PgUp  PgDn",
                "a page up · down",
                &[(C::Explorer, A::PageUp), (C::Explorer, A::PageDown)],
            ),
            row(
                "Enter",
                "open a test · toggle a group",
                &[(C::Explorer, A::Activate)],
            ),
        ],
    },
    Section {
        title: "Output",
        rows: &[
            row(
                "j  k",
                "scroll the console",
                &[(C::Output, A::Down), (C::Output, A::Up)],
            ),
            row(
                "g  G",
                "oldest line · follow the newest",
                &[(C::Output, A::Top), (C::Output, A::Bottom)],
            ),
            row("r", "run the last run again", &[(C::Output, A::RerunLast)]),
        ],
    },
    Section {
        title: "Panes",
        rows: &[
            row(
                "1  2  3",
                "Source · Output · History",
                &[
                    (C::Global, A::ShowPane(Pane::Source)),
                    (C::Global, A::ShowPane(Pane::Output)),
                    (C::Global, A::ShowPane(Pane::History)),
                ],
            ),
            row(
                "[  ]",
                "previous · next tab",
                &[(C::Global, A::PrevTab), (C::Global, A::NextTab)],
            ),
            row(
                "Tab",
                "focus the other pane",
                &[(C::Global, A::ToggleFocus)],
            ),
            row(
                "Esc",
                "back to the explorer",
                &[(C::Global, A::FocusExplorer)],
            ),
            row("z", "zoom the focused pane", &[(C::Global, A::Zoom)]),
            row(
                "\\",
                "split · stacked · explorer · detail",
                &[(C::Global, A::CycleLayout)],
            ),
            row(
                "<  >",
                "explorer narrower · wider",
                &[(C::Global, A::Shrink), (C::Global, A::Grow)],
            ),
        ],
    },
    Section {
        title: "History",
        rows: &[
            row(
                "Enter",
                "show a run's results in the tree",
                &[(C::HistoryList, A::ViewRun)],
            ),
            row(
                "l  h",
                "a run's details · back to the list",
                &[
                    (C::HistoryList, A::ShowDetail),
                    (C::HistoryDetail, A::ShowList),
                ],
            ),
            row(
                "o  O",
                "open report · log",
                &[
                    (C::HistoryDetail, A::OpenReport),
                    (C::HistoryDetail, A::OpenLog),
                ],
            ),
            row(
                "x",
                "failures only · every test",
                &[(C::HistoryDetail, A::FailuresOnly)],
            ),
            row(
                "Space  m",
                "mark runs · merge them",
                &[(C::HistoryList, A::Mark), (C::HistoryList, A::Merge)],
            ),
            row(
                "p  d",
                "pin · delete",
                &[(C::HistoryList, A::Pin), (C::HistoryList, A::Delete)],
            ),
            row("H", "jump to History", &[(C::Global, A::FocusHistory)]),
        ],
    },
    Section {
        title: "Monitor",
        rows: &[
            row(
                "Tab  z",
                "next card · zoom it",
                &[(C::Monitor, A::NextCard), (C::Monitor, A::Zoom)],
            ),
            row(
                "j  k",
                "pick a test (h l in the map)",
                &[(C::Monitor, A::Down), (C::Monitor, A::Up)],
            ),
            row(
                "Enter",
                "open the picked test",
                &[(C::Monitor, A::Activate)],
            ),
        ],
    },
    Section {
        title: "Anywhere",
        rows: &[
            row(
                "y  Y",
                "copy the name · the result message",
                &[(C::Global, A::Copy), (C::Source, A::CopyMessage)],
            ),
            row(
                "R",
                "rescan the project and history",
                &[(C::Global, A::Refresh)],
            ),
            row(
                "X",
                "clear shown results (keeps files)",
                &[(C::Global, A::ResetResults)],
            ),
            row("?", "this help", &[(C::Global, A::OpenHelp)]),
            row("q", "quit", &[(C::Global, A::Quit)]),
        ],
    },
];

/// Width of the keys column.
const KEYS: usize = 11;
/// The widest a column of the sheet gets: no label is longer than 35 cells.
const COLUMN: usize = KEYS + 35;
/// Space between two columns.
const GUTTER: usize = 3;

pub fn render(frame: &mut Frame<'_>, area: Rect, scroll: &mut usize) {
    // A centred card over the screen, two columns when they fit.
    let columns = if usize::from(area.width) >= 2 * COLUMN + GUTTER + 4 {
        2
    } else {
        1
    };
    let lines = sheet(columns);
    let card_width = (columns * COLUMN + (columns - 1) * GUTTER + 4) as u16;
    let card_height = lines.len() as u16 + 4;
    let card = Rect {
        x: area.x + area.width.saturating_sub(card_width) / 2,
        y: area.y + area.height.saturating_sub(card_height) / 2,
        width: card_width.min(area.width),
        height: card_height.min(area.height),
    };
    chrome::dim_background(frame, area);
    let border = theme::fg(theme::accent_color());
    let block = chrome::pane(true)
        .border_style(border)
        .title(chrome::lead(
            Line::styled(" Keys ", theme::accent()),
            border,
        ))
        .title_bottom(chrome::lead(
            Line::from(vec![
                Span::raw(" "),
                theme::keycap("Esc"),
                Span::styled(" close  ", theme::muted()),
                theme::keycap("j/k"),
                Span::styled(" scroll · dialogs show their keys below ", theme::muted()),
            ]),
            border,
        ));
    let inner = block.inner(card);
    frame.render_widget(Clear, card);
    frame.render_widget(block, card);
    if inner.is_empty() {
        return;
    }
    let content = super::layout::padded(inner);
    let content = Rect {
        y: content.y + u16::from(content.height > 2),
        height: content.height.saturating_sub(u16::from(content.height > 2)),
        ..content
    };
    let height = usize::from(content.height);
    let total = lines.len();
    *scroll = (*scroll).min(total.saturating_sub(height));
    let shown: Vec<Line> = lines.into_iter().skip(*scroll).take(height).collect();
    frame.render_widget(Paragraph::new(shown), content);
    chrome::scrollbar(frame, inner, *scroll, height, total, true);
}

/// The sheet laid out in `columns` columns of whole sections, balanced by rows.
fn sheet(columns: usize) -> Vec<Line<'static>> {
    let blocks: Vec<Vec<Line<'static>>> = SECTIONS.iter().map(section_lines).collect();
    if columns == 1 {
        return blocks.join(&Line::raw(""));
    }
    // Split where the left column holds about half of the rows.
    let total: usize = blocks.iter().map(|block| block.len() + 1).sum();
    let mut left: Vec<Line<'static>> = vec![];
    let mut right: Vec<Line<'static>> = vec![];
    for block in blocks {
        // Sections stay in order: once one goes right, the rest follow.
        let target = if right.is_empty() && left.len() + block.len() / 2 < total / 2 {
            &mut left
        } else {
            &mut right
        };
        if !target.is_empty() {
            target.push(Line::raw(""));
        }
        target.extend(block);
    }
    let rows = left.len().max(right.len());
    (0..rows)
        .map(|at| {
            let mut spans = vec![];
            let left = left.get(at).cloned().unwrap_or_default();
            let pad = (COLUMN + GUTTER).saturating_sub(left.width());
            spans.extend(left.spans);
            spans.push(Span::raw(" ".repeat(pad)));
            if let Some(right) = right.get(at) {
                spans.extend(right.spans.clone());
            }
            Line::from(spans)
        })
        .collect()
}

fn section_lines(section: &Section) -> Vec<Line<'static>> {
    let mut lines = vec![Line::styled(section.title.to_owned(), theme::special())];
    for row in section.rows {
        let pad = KEYS.saturating_sub(Span::raw(row.keys).width()).max(1);
        lines.push(Line::from(vec![
            Span::styled(row.keys, theme::key_style()),
            Span::raw(" ".repeat(pad)),
            Span::styled(row.label, theme::text()),
        ]));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::keymap::BINDINGS;
    use ratatui::{Terminal, backend::TestBackend};

    fn text(width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let mut scroll = 0;
        terminal
            .draw(|frame| render(frame, frame.area(), &mut scroll))
            .unwrap();
        crate::testing::rows(terminal.backend().buffer()).join("\n")
    }

    #[test]
    fn tiny_help_keeps_close_hint_visible() {
        let screen = text(30, 6);
        assert!(screen.contains("Esc"), "{screen}");
        assert!(screen.contains("close"), "{screen}");
    }

    #[test]
    fn every_key_on_the_sheet_is_bound_to_what_it_says() {
        for section in SECTIONS {
            for row in section.rows {
                let mut keys = vec![];
                for (context, action) in row.bindings {
                    let binding = BINDINGS
                        .iter()
                        .find(|b| b.context == *context && b.action == *action)
                        .unwrap_or_else(|| panic!("{:?} {action:?} is not bound", context));
                    keys.extend(binding.keys.iter().map(|key| key.label()));
                }
                for key in row.keys.split_whitespace() {
                    assert!(
                        keys.iter().any(|k| k == key),
                        "{key:?} of {:?}: {keys:?}",
                        row.label
                    );
                }
            }
        }
    }

    #[test]
    fn the_whole_sheet_fits_a_common_terminal_without_scrolling() {
        for section in SECTIONS {
            for row in section.rows {
                assert!(
                    KEYS + Span::raw(row.label).width() <= COLUMN,
                    "{}",
                    row.label
                );
                assert!(Span::raw(row.keys).width() < KEYS, "{}", row.keys);
            }
        }
        let screen = text(100, 34);
        for section in SECTIONS {
            assert!(
                screen.contains(section.title),
                "{}\n{screen}",
                section.title
            );
            for row in section.rows {
                assert!(screen.contains(row.label), "{}\n{screen}", row.label);
            }
        }
    }
}
