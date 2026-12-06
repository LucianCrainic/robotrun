//! The environment picker modal (design §6).
//!
//! Phase 2b: the picker agent owns this file and `app/picker.rs`. Contract:
//! - `render(frame, app, screen)` is called by `ui::render` while
//!   `app.picker` is `Some`; `screen` is the region to dim and centre the
//!   modal in (open it with `chrome::modal`).
//! - The rows are `App::picker_rows(query)` (`app::picker::rows`), the same
//!   list the keys move over, drawn below their group headings; the
//!   environment in use is marked `»`, rows whose probe is `Probe::Pending`
//!   spin (`theme::spinner`), `no robot` and `probe failed` are dim. The
//!   cursor row's probe failure or missing Robot is explained in the bottom
//!   border.
//! - Paths collapse `$HOME` to `~` and lose their middle, never their start
//!   or the environment's own directory, when they are too long.
//! - Draw only the rows that fit; never block on probes; never read files.
use super::{chrome, theme};
use crate::app::{
    App,
    picker::{Choice, PickerRow, group},
};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use robotrun_core::environments::Probe;

/// Where robotrun looks, for the empty state.
pub const NONE_FOUND: &str = "No virtual environments found in the project, $VIRTUAL_ENV, \
     ~/.virtualenvs, pyenv, Poetry, Pipenv, conda or Hatch. Add directories to \
     environments.search_paths in ~/.config/robotrun/config.toml.";
/// The widest the name column gets; longer names end in `…`.
const NAME: usize = 22;
/// Gap between columns.
const GAP: usize = 2;

fn cells(c: char) -> usize {
    Span::raw(c.to_string()).width()
}
fn width(text: &str) -> usize {
    Span::raw(text).width()
}

/// `text` shortened to fit, and where its characters went: characters
/// `..keep` stay in place, `resume..` follow a `…`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortened {
    pub text: String,
    keep: usize,
    resume: usize,
}
impl Shortened {
    fn whole(text: &str) -> Self {
        let count = text.chars().count();
        Self {
            text: text.to_owned(),
            keep: count,
            resume: count,
        }
    }
    fn cut(chars: &[char], keep: usize, resume: usize, room: usize) -> Self {
        if room == 0 {
            return Self {
                text: String::new(),
                keep: 0,
                resume: chars.len(),
            };
        }
        let mut text: String = chars[..keep].iter().collect();
        text.push('…');
        text.extend(&chars[resume..]);
        Self { text, keep, resume }
    }
    /// Where character `at` of the original text is shown, if it is.
    fn position(&self, at: usize) -> Option<usize> {
        if at < self.keep {
            Some(at)
        } else if at >= self.resume {
            let ellipsis = usize::from(self.resume > self.keep);
            Some(self.keep + ellipsis + at - self.resume)
        } else {
            None
        }
    }
}

/// How many leading characters of `chars` fit in `room` cells.
fn fitting(chars: impl Iterator<Item = char>, room: usize) -> usize {
    let mut used = 0;
    let mut count = 0;
    for c in chars {
        used += cells(c);
        if used > room {
            break;
        }
        count += 1;
    }
    count
}

/// `text` cut at the end to `room` cells, ending in `…` when cut.
pub fn shorten_end(text: &str, room: usize) -> Shortened {
    if width(text) <= room {
        return Shortened::whole(text);
    }
    let chars: Vec<char> = text.chars().collect();
    let keep = fitting(chars.iter().copied(), room.saturating_sub(1));
    Shortened::cut(&chars, keep, chars.len(), room)
}

fn separator(c: char) -> bool {
    c == '/' || c == std::path::MAIN_SEPARATOR
}

/// A path cut in the middle to `room` cells: its start and its last
/// component stay, `~/Library/Caches/…/demo-py3.12`, the cut at a separator
/// when one is near; a last component too long for that keeps both ends of
/// the whole path.
pub fn shorten_path(text: &str, room: usize) -> Shortened {
    if width(text) <= room {
        return Shortened::whole(text);
    }
    let chars: Vec<char> = text.chars().collect();
    if room <= 1 {
        return Shortened::cut(&chars, 0, chars.len(), room);
    }
    // The last separator before a non-empty last component.
    let last = (0..chars.len().saturating_sub(1))
        .rev()
        .find(|&at| separator(chars[at]));
    if let Some(last) = last.filter(|&last| last > 0) {
        let tail: usize = chars[last..].iter().copied().map(cells).sum();
        if tail + 2 <= room {
            let head = room - tail - 1;
            let mut keep = fitting(chars[..last].iter().copied(), head);
            // End the head at a separator, unless that leaves too little.
            if let Some(at) = (1..keep).rev().find(|&at| separator(chars[at])) {
                keep = at + 1;
            }
            return Shortened::cut(&chars, keep, last, room);
        }
    }
    let room = room - 1;
    let start = fitting(chars.iter().copied(), room / 3);
    let used: usize = chars[..start].iter().copied().map(cells).sum();
    let end = fitting(chars.iter().rev().copied(), room - used);
    Shortened::cut(&chars, start, chars.len() - end, room + 1)
}

/// `shortened` as spans: `style`, with the shown `hits` in `hit`.
fn highlighted(
    shortened: &Shortened,
    hits: &[usize],
    style: Style,
    hit: Style,
) -> Vec<Span<'static>> {
    let shown: Vec<usize> = hits
        .iter()
        .filter_map(|&at| shortened.position(at))
        .collect();
    let mut spans: Vec<Span<'static>> = vec![];
    let mut run = String::new();
    let mut run_hit = false;
    for (at, c) in shortened.text.chars().enumerate() {
        let is_hit = shown.contains(&at);
        if is_hit != run_hit && !run.is_empty() {
            let style = if run_hit { hit } else { style };
            spans.push(Span::styled(std::mem::take(&mut run), style));
        }
        run_hit = is_hit;
        run.push(c);
    }
    if !run.is_empty() {
        spans.push(Span::styled(run, if run_hit { hit } else { style }));
    }
    spans
}

/// `text` broken at spaces into lines of at most `width` cells.
fn wrap(text: &str, room: usize) -> Vec<String> {
    let room = room.max(1);
    let mut lines = vec![];
    let mut line = String::new();
    for word in text.split(' ') {
        if !line.is_empty() && width(&line) + 1 + width(word) > room {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    lines.push(line);
    lines
}

/// The probe column of one row: the Python version (aligned), then Robot.
struct Probed {
    python: Option<(String, Style)>,
    tail: Vec<Span<'static>>,
}

fn probed(row: &PickerRow<'_>, spinner: &'static str) -> Probed {
    let Choice::Environment(environment) = row.choice else {
        return Probed {
            python: None,
            tail: vec![],
        };
    };
    match &environment.probe {
        Probe::Pending => Probed {
            python: None,
            tail: vec![
                Span::styled(spinner, theme::accent()),
                Span::styled(" probing", theme::dim()),
            ],
        },
        Probe::Failed(_) => Probed {
            python: None,
            tail: vec![Span::styled("probe failed", theme::dim())],
        },
        Probe::Ready {
            python,
            robot: Some(robot),
        } => Probed {
            python: Some((python.clone(), theme::muted())),
            tail: vec![Span::styled(format!("RF {robot}"), theme::text())],
        },
        Probe::Ready {
            python,
            robot: None,
        } => Probed {
            python: Some((python.clone(), theme::dim())),
            tail: vec![Span::styled("no robot", theme::dim())],
        },
    }
}

/// Column widths, measured over every row so scrolling never shifts them.
#[derive(Clone, Copy, Debug)]
struct Columns {
    name: usize,
    path: usize,
    python: usize,
    /// The whole probe column: Python, a gap and Robot, or a lone status.
    probe: usize,
}
impl Columns {
    fn measure(rows: &[PickerRow<'_>], probes: &[Probed]) -> Self {
        let name = (rows.iter().map(|row| width(&row.name)).max()).unwrap_or(0);
        let path = (rows.iter().map(|row| width(&row.path)).max()).unwrap_or(0);
        let python = (probes.iter())
            .filter_map(|probe| probe.python.as_ref().map(|(text, _)| width(text)))
            .max()
            .unwrap_or(0);
        let tail = |probe: &Probed| probe.tail.iter().map(Span::width).sum::<usize>();
        let probe = (probes.iter())
            .map(|probe| match probe.python {
                Some(_) => python + GAP + tail(probe),
                None => tail(probe),
            })
            .max()
            .unwrap_or(0);
        Self {
            name: name.min(NAME),
            path,
            python,
            probe,
        }
    }
    /// The width the rows want.
    fn natural(self) -> usize {
        2 + self.name + GAP + self.path + GAP + self.probe
    }
    /// Fit `room` cells: the path gives way first, then the name.
    fn fit(mut self, room: usize) -> Self {
        let fixed = |columns: &Self| 2 + columns.name + GAP + GAP + columns.probe;
        self.path = room.saturating_sub(fixed(&self)).min(self.path);
        if self.path < 12 {
            self.name = self
                .name
                .min(room.saturating_sub(2 + GAP + 12 + GAP + self.probe).max(8));
            self.path = room.saturating_sub(fixed(&self));
        }
        self
    }
}

fn row_line(
    app: &App,
    row: &PickerRow<'_>,
    probe: Probed,
    columns: Columns,
    room: usize,
    cursor: bool,
) -> Line<'static> {
    let icons = theme::icons(app.tui.icons);
    let hit = theme::accent().add_modifier(Modifier::UNDERLINED);
    let mut spans = vec![
        Span::styled(
            if row.current { icons.viewed } else { " " },
            theme::accent(),
        ),
        Span::raw(" "),
    ];
    let name = shorten_end(&row.name, columns.name);
    spans.extend(highlighted(
        &name,
        &row.name_hits,
        theme::bold(theme::FG),
        hit,
    ));
    spans.push(Span::raw(
        " ".repeat(columns.name.saturating_sub(width(&name.text)) + GAP),
    ));
    if columns.path > 0 {
        let path = shorten_path(&row.path, columns.path);
        spans.extend(highlighted(&path, &row.path_hits, theme::muted(), hit));
        spans.push(Span::raw(
            " ".repeat(columns.path.saturating_sub(width(&path.text)) + GAP),
        ));
    }
    if let Some((python, style)) = probe.python {
        let pad = columns.python.saturating_sub(width(&python)) + GAP;
        spans.push(Span::styled(python, style));
        spans.push(Span::raw(" ".repeat(pad)));
    }
    spans.extend(probe.tail);
    theme::row(Line::from(spans), room, cursor.then_some(true), None)
}

/// What the bottom border says about the cursor row, if anything.
fn note(row: Option<&PickerRow<'_>>) -> Option<String> {
    let Choice::Environment(environment) = row?.choice else {
        return None;
    };
    match &environment.probe {
        Probe::Failed(reason) => Some(format!("probe failed: {reason}")),
        Probe::Ready { robot: None, .. } => Some("Robot Framework is not installed here".into()),
        _ => None,
    }
}

pub fn render(frame: &mut Frame<'_>, app: &App, screen: Rect) {
    let Some(picker) = &app.picker else {
        return;
    };
    let session = &app.session;
    // Probes spin by the wall clock: no run needs to be active.
    let since = app.clock.wall().duration_since(std::time::UNIX_EPOCH);
    let spinner = theme::spinner(since.unwrap_or_default());
    let found = app.picker_rows(&picker.query);
    let cursor = picker.cursor.min(found.len().saturating_sub(1));
    // Sized for every row, so the modal and its columns hold still while
    // the query narrows the list and the cursor moves.
    let all = app.picker_rows("");
    let every: Vec<Probed> = all.iter().map(|row| probed(row, spinner)).collect();
    let columns = Columns::measure(&all, &every);
    let headings = {
        let mut groups: Vec<&str> = all.iter().map(|row| group(row.choice)).collect();
        groups.dedup();
        groups.len()
    };
    let notes = (all.iter().filter_map(|row| note(Some(row))))
        .map(|note| width(&note))
        .max();
    let keys = Line::from(vec![
        Span::raw(" "),
        theme::keycap("Enter"),
        Span::styled(" use · ", theme::muted()),
        theme::keycap("Ctrl+R"),
        Span::styled(" rescan · ", theme::muted()),
        theme::keycap("Esc"),
        Span::styled(" cancel ", theme::muted()),
    ]);

    // The explanation above the rows, if any. While discovery runs, an
    // empty list is not yet "none found": a spinner says it is looking.
    let none_found = session.environments().is_empty();
    let scanning = session.environments_scanning();
    let explain = if found.is_empty() {
        Some(format!("No environment matches '{}'", picker.query))
    } else if none_found && !scanning {
        Some(NONE_FOUND.to_owned())
    } else {
        None
    };
    let mut wanted = (columns.natural())
        .max(width(&picker.query) + 3)
        .max(keys.width() + 4);
    if let Some(note) = notes {
        wanted = wanted.max(keys.width() + note + 6);
    }
    if none_found {
        wanted = wanted.max(66);
    }
    // At most 90% of the screen, frame and padding included.
    let cap = (usize::from(screen.width) * 9 / 10).saturating_sub(4);
    let outer = u16::try_from(wanted.min(cap) + 4).unwrap_or(u16::MAX);
    // What `chrome::modal` will make of it, to wrap the explanation.
    let room = usize::from(
        outer
            .min(screen.width.saturating_sub(2))
            .max(screen.width.min(10))
            .saturating_sub(4),
    );
    let mut explain: Vec<Line<'static>> = (explain.map(|text| wrap(&text, room)))
        .unwrap_or_default()
        .into_iter()
        .map(|text| Line::styled(text, theme::dim()))
        .collect();
    if scanning {
        explain.insert(
            0,
            Line::from(vec![
                Span::styled(spinner, theme::accent()),
                Span::styled(" scanning…", theme::dim()),
            ]),
        );
    }

    // Group headings, then rows: `Some(row)` for a row.
    let mut items: Vec<(Option<usize>, Line<'static>)> = vec![];
    let mut heading = None;
    let columns = columns.fit(room);
    for (at, row) in found.iter().enumerate() {
        let group = group(row.choice);
        if heading != Some(group) {
            heading = Some(group);
            items.push((None, Line::styled(group, theme::muted())));
        }
        let probe = probed(row, spinner);
        let line = row_line(app, row, probe, columns, room, at == cursor);
        items.push((Some(at), line));
    }
    let blank = usize::from(!explain.is_empty() && !items.is_empty());
    let fixed = 1 + explain.len() + blank;
    let explained = usize::from(scanning)
        + if none_found {
            wrap(NONE_FOUND, room).len() + 1
        } else {
            0
        };
    let height = (1 + explained + all.len() + headings).max(fixed + items.len()) + 2;
    let tall = usize::from(screen.height) * 7 / 10;
    let cap = tall.max(usize::from(screen.height.saturating_sub(2)).min(16));
    let height = u16::try_from(height.min(cap)).unwrap_or(u16::MAX);

    // The frame: counts while filtering; keys, or the cursor row's note.
    let border = theme::fg(theme::accent_color());
    let mut block = chrome::modal_block("Environment");
    if !picker.query.is_empty() {
        let total = session.environments().len() + 1;
        let count = Line::styled(format!(" {} of {total} ", found.len()), theme::muted());
        block = block.title(chrome::trail(count, border));
    }
    // The bottom border between its corners and rules.
    let rule = room;
    match note(found.get(cursor)) {
        Some(note) if keys.width() + width(&note) + 4 <= rule => {
            let note = Line::styled(format!(" {note} "), theme::dim());
            block = block
                .title_bottom(chrome::lead(keys, border))
                .title_bottom(chrome::trail(note, border));
        }
        Some(note) => {
            let note = shorten_end(&note, rule.saturating_sub(3)).text;
            block = block.title_bottom(chrome::lead(
                Line::styled(format!(" {note} "), theme::dim()),
                border,
            ));
        }
        None => block = block.title_bottom(chrome::lead(keys, border)),
    }
    let inner = chrome::modal(frame, screen, outer, height, block);
    if inner.is_empty() {
        return;
    }

    let mut lines = vec![Line::from(vec![
        Span::styled("› ", theme::accent()),
        Span::styled(picker.query.clone(), theme::text()),
        Span::styled("▏", theme::accent()),
    ])];
    lines.extend(explain);
    if blank > 0 {
        lines.push(Line::raw(""));
    }
    let top = Rect {
        height: inner.height.min(u16::try_from(fixed).unwrap_or(u16::MAX)),
        ..inner
    };
    frame.render_widget(Paragraph::new(lines), top);

    // The rows that fit, the cursor kept near the middle.
    let viewport = usize::from(inner.height.saturating_sub(top.height));
    if viewport == 0 || items.is_empty() {
        return;
    }
    let total = items.len();
    let at = (items.iter())
        .position(|(row, _)| *row == Some(cursor))
        .unwrap_or(0);
    let offset = if total <= viewport {
        0
    } else {
        at.saturating_sub(viewport / 2).min(total - viewport)
    };
    let list = Rect {
        y: top.bottom(),
        height: u16::try_from(viewport).unwrap_or(u16::MAX),
        ..inner
    };
    let shown: Vec<Line> = (items.into_iter().skip(offset).take(viewport))
        .map(|(_, line)| line)
        .collect();
    frame.render_widget(Paragraph::new(shown), list);
    // On the right border, past the padding column.
    let track = Rect {
        width: list.width + 1,
        ..list
    };
    chrome::scrollbar(frame, track, offset, viewport, total, true);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::picker::tests::{environment, ready, with_environments},
        testing::{command, draw, event, press, rows, small, typing},
    };
    use crossterm::event::KeyCode;
    use ratatui::buffer::Buffer;
    use robotrun_core::{
        environments::EnvSource,
        protocol::{Command, CoreEvent},
    };
    use std::{
        path::PathBuf,
        time::{Duration, UNIX_EPOCH},
    };

    /// The picker open over the small project with `with_environments()`.
    fn open() -> (tempfile::TempDir, App) {
        let (directory, mut app) = with_environments();
        app.clock.wall = Some(UNIX_EPOCH + Duration::from_millis(240));
        press(&mut app, KeyCode::Char('e'));
        (directory, app)
    }
    fn screen(app: &mut App, width: u16, height: u16) -> Vec<String> {
        rows(&draw(app, width, height))
    }
    fn row_of(lines: &[String], text: &str) -> usize {
        (lines.iter().position(|line| line.contains(text)))
            .unwrap_or_else(|| panic!("no {text} in\n{}", lines.join("\n")))
    }
    /// The picker row of the environment `name` (the header names one too).
    fn entry<'a>(lines: &'a [String], name: &str) -> &'a str {
        let found = lines.iter().find(|line| {
            line.contains(&format!("│   {name} ")) || line.contains(&format!("│ » {name} "))
        });
        found.unwrap_or_else(|| panic!("no row {name} in\n{}", lines.join("\n")))
    }
    /// The style of the cell `skip` cells into the first `text` on screen.
    fn style_at(buffer: &Buffer, text: &str, skip: usize) -> Style {
        let lines = rows(buffer);
        let y = row_of(&lines, text);
        let x = width(&lines[y][..lines[y].find(text).unwrap()]) + skip;
        buffer[(u16::try_from(x).unwrap(), u16::try_from(y).unwrap())].style()
    }
    fn words(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn long_paths_keep_their_start_and_environment_directory() {
        let path = "~/Library/Caches/pypoetry/virtualenvs/demo-Xq3f9kLm-py3.12";
        assert_eq!(shorten_path(path, 80).text, path);
        assert_eq!(
            shorten_path(path, 40).text,
            "~/Library/Caches/…/demo-Xq3f9kLm-py3.12"
        );
        assert_eq!(shorten_path(path, 30).text, "~/…/demo-Xq3f9kLm-py3.12");
        // Too narrow for the whole last component: both ends of the path.
        assert_eq!(shorten_path(path, 10).text, "~/L…py3.12");
        assert_eq!(shorten_path(path, 1).text, "…");
        assert_eq!(shorten_path(path, 0).text, "");
        for room in 0..70 {
            assert!(width(&shorten_path(path, room).text) <= room, "{room}");
            assert!(width(&shorten_end(path, room).text) <= room, "{room}");
        }
        // Matched characters follow the cut.
        let cut = shorten_path(path, 40);
        let shown: Vec<char> = cut.text.chars().collect();
        assert_eq!(cut.position(2).map(|at| shown[at]), Some('L'));
        assert_eq!(cut.position(20), None);
        let demo = path.find("demo").unwrap();
        assert_eq!(cut.position(demo).map(|at| shown[at]), Some('d'));
        assert_eq!(shorten_end("demo-Xq3f9kLm-py3.12", 8).text, "demo-Xq…");
    }

    #[test]
    fn rows_sit_under_their_source_headings_with_home_as_tilde() {
        let (_directory, mut app) = open();
        let lines = screen(&mut app, 122, 35);
        let order: Vec<usize> = ["Project", "virtualenvwrapper", "pyenv", "conda", "PATH"]
            .iter()
            .map(|heading| row_of(&lines, &format!("│ {heading} ")))
            .collect();
        assert!(order.is_sorted(), "{order:?}");
        for (name, path) in [
            (".venv", "~/w/demo/.venv"),
            ("rf6", "~/.virtualenvs/rf6"),
            ("base", "/opt/miniconda3"),
            ("robot", "robot.command on PATH"),
        ] {
            let line = entry(&lines, name);
            assert!(line.contains(path), "{line}");
        }
        assert!(!lines.join("\n").contains("/home/user"));
        // Python and Robot versions line up.
        let columns = |name: &str| {
            let line = entry(&lines, name);
            let robot = line.find("RF ").or_else(|| line.find("no robot"));
            (line.find("3.1").unwrap(), robot.unwrap())
        };
        assert_eq!(columns(".venv"), columns("rf6"));
        assert_eq!(columns(".venv"), columns("venv"));
    }

    #[test]
    fn the_current_row_is_marked_and_the_cursor_starts_there() {
        let (_directory, mut app) = with_environments();
        let interpreter = "/home/user/.virtualenvs/rf6/bin/python".into();
        command(&mut app, Command::SelectEnvironment { interpreter });
        press(&mut app, KeyCode::Char('e'));
        let buffer = draw(&mut app, 122, 35);
        let lines = rows(&buffer);
        let marked: Vec<&String> = lines.iter().filter(|line| line.contains("│ » ")).collect();
        assert_eq!(marked.len(), 1);
        assert!(marked[0].contains("rf6"));
        // The cursor band is on the same row.
        let reversed = |text| {
            style_at(&buffer, text, 2)
                .add_modifier
                .contains(Modifier::REVERSED)
        };
        assert!(reversed("» rf6"));
        assert!(!reversed("  .venv"));
    }

    #[test]
    fn pending_probes_spin_and_finished_ones_settle() {
        let (_directory, mut app) = open();
        let spinning = |ms| format!("{} probing", theme::spinner(Duration::from_millis(ms)));
        let lines = screen(&mut app, 122, 35);
        assert!(entry(&lines, "3.12.3").contains(&spinning(240)));
        // The spinner advances with the clock, which ticks while probes run.
        assert!(app.animating());
        app.clock.wall = Some(UNIX_EPOCH + Duration::from_millis(320));
        assert_ne!(spinning(240), spinning(320));
        assert!(
            screen(&mut app, 122, 35)
                .join("\n")
                .contains(&spinning(320))
        );
        event(
            &mut app,
            CoreEvent::EnvironmentProbed {
                interpreter: "/home/user/.pyenv/versions/3.12.3/bin/python".into(),
                probe: ready("3.12.3", Some("7.0.1")),
            },
        );
        let lines = screen(&mut app, 122, 35);
        assert!(!lines.join("\n").contains("probing"));
        assert!(entry(&lines, "3.12.3").contains("RF 7.0.1"));
    }

    #[test]
    fn rows_without_robot_are_dim_but_selectable() {
        let (_directory, mut app) = open();
        let buffer = draw(&mut app, 122, 35);
        let dim = |text, skip| {
            style_at(&buffer, text, skip)
                .add_modifier
                .contains(Modifier::DIM)
        };
        assert!(dim("no robot", 0));
        // The name stays readable: it is still a choice.
        assert!(!dim(" venv ", 1));
        typing(&mut app, "venv");
        let text = screen(&mut app, 122, 35).join("\n");
        assert!(
            text.contains("Robot Framework is not installed here"),
            "{text}"
        );
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.picker, None);
    }

    #[test]
    fn a_failed_probe_says_why_on_the_cursor_row() {
        let (_directory, mut app) = open();
        let text = screen(&mut app, 122, 35).join("\n");
        assert!(text.contains("probe failed"));
        assert!(!text.contains("python did not answer"));
        assert!(text.contains("Enter use · Ctrl+R rescan · Esc cancel"));
        typing(&mut app, "base");
        let text = screen(&mut app, 122, 35).join("\n");
        assert!(
            text.contains("probe failed: python did not answer"),
            "{text}"
        );
        assert!(text.contains("Enter use · Ctrl+R rescan · Esc cancel"));
        // Too narrow for both: the reason wins (the footer has the keys).
        let text = screen(&mut app, 60, 20).join("\n");
        assert!(
            text.contains("probe failed: python did not answer"),
            "{text}"
        );
    }

    #[test]
    fn matched_characters_are_highlighted() {
        let (_directory, mut app) = open();
        typing(&mut app, "rf");
        let buffer = draw(&mut app, 122, 35);
        let lines = rows(&buffer);
        assert!(lines.iter().any(|line| line.contains("│ › rf▏")));
        let underlined = |skip| {
            let style = style_at(&buffer, " rf6 ", skip);
            style.add_modifier.contains(Modifier::UNDERLINED)
        };
        assert_eq!(
            [underlined(1), underlined(2), underlined(3)],
            [true, true, false]
        );
        // How many rows match while filtering.
        assert!(lines.join("\n").contains(" 1 of 6 "));
    }

    #[test]
    fn empty_states_say_where_robotrun_looked() {
        let (_directory, mut app) = small();
        press(&mut app, KeyCode::Char('e'));
        let lines = screen(&mut app, 122, 35);
        let inside: Vec<String> = (lines.iter()).map(|line| line.replace('│', " ")).collect();
        assert!(
            words(&inside.join(" ")).contains(&words(NONE_FOUND)),
            "{}",
            lines.join("\n")
        );
        // The PATH row is always there without a query.
        assert!(lines.iter().any(|line| line.contains("│ PATH ")));
        assert!(lines.iter().any(|line| line.contains("» robot")));
        typing(&mut app, "zzz");
        let text = screen(&mut app, 122, 35).join("\n");
        assert!(text.contains("No environment matches 'zzz'"), "{text}");
        assert!(!text.contains("No virtual environments"));
        // With environments, a query nothing matches says only that.
        let (_directory, mut app) = open();
        typing(&mut app, "zzz");
        let text = screen(&mut app, 80, 24).join("\n");
        assert!(text.contains("No environment matches 'zzz'"), "{text}");
        assert!(text.contains(" 0 of 6 "));
    }

    #[test]
    fn a_scan_under_way_spins_instead_of_saying_nothing_was_found() {
        let (_directory, mut app) = small();
        let root = app.session.project().root.clone();
        let restore = robotrun_core::session::Restore {
            discovery: Some(robotrun_core::environments::DiscoveryInput {
                project: root,
                home: PathBuf::from("/home/user"),
                vars: Default::default(),
                search_paths: vec![],
                include: vec![],
            }),
            ..Default::default()
        };
        app.restore(restore, std::time::Instant::now());
        app.clock.wall = Some(UNIX_EPOCH + Duration::from_millis(240));
        press(&mut app, KeyCode::Char('e'));
        assert!(app.animating(), "the spinner turns");
        let buffer = draw(&mut app, 122, 35);
        let text = rows(&buffer).join("\n");
        let spinner = theme::spinner(Duration::from_millis(240));
        assert!(text.contains(&format!("{spinner} scanning…")), "{text}");
        assert!(!text.contains("No virtual environments"), "{text}");
        assert!(
            style_at(&buffer, "scanning…", 0)
                .add_modifier
                .contains(Modifier::DIM)
        );
        // The scan ends empty: now nothing was found.
        event(&mut app, CoreEvent::EnvironmentsDiscovered(vec![]));
        let text = screen(&mut app, 122, 35).join("\n");
        assert!(!text.contains("scanning…"), "{text}");
        assert!(text.contains("No virtual environments"), "{text}");
    }

    #[test]
    fn the_modal_fits_narrow_and_wide_terminals() {
        let (_directory, mut app) = open();
        for (width, height) in [(80, 24), (122, 35), (200, 50)] {
            let lines = screen(&mut app, width, height);
            let text = lines.join("\n");
            // Every row and the frame show at once, inside the screen.
            for name in [".venv", "venv", "rf6", "3.12.3", "base", "robot"] {
                assert!(
                    text.contains(&format!(" {name} ")),
                    "{width}×{height}\n{text}"
                );
            }
            let top = row_of(&lines, "─ Environment ─");
            let bottom = row_of(&lines, "╰─ Enter");
            assert!(bottom < usize::from(height) - 1, "{text}");
            let left = lines[top].chars().position(|c| c == '╭').unwrap();
            let right = lines[top].chars().position(|c| c == '╮').unwrap();
            // As wide as the rows need, at most 90% of the screen.
            assert!(right - left < usize::from(width) * 9 / 10, "{text}");
            assert!(right - left < 90, "{text}");
            assert!(!text.contains('┃'), "no scrollbar needed:\n{text}");
        }
    }

    #[test]
    fn long_lists_scroll_with_the_cursor_and_a_scrollbar() {
        let (_directory, mut app) = small();
        let found: Vec<_> = (0..40)
            .map(|i| {
                let source = if i < 20 {
                    EnvSource::Pyenv
                } else {
                    EnvSource::Configured
                };
                let (name, root) = (format!("env{i:02}"), format!("/envs/env{i:02}"));
                environment(&name, source, &root, ready("3.12.0", Some("7.1")))
            })
            .collect();
        // Discovery with every probe settled and no choice made prompts: the
        // picker opens by itself.
        event(&mut app, CoreEvent::EnvironmentsDiscovered(found));
        assert!(app.picker.is_some());
        let text = screen(&mut app, 80, 24).join("\n");
        assert!(text.contains('┃'), "{text}");
        // The cursor (on PATH, in use) is visible, its heading too.
        assert!(
            text.contains("» robot") && text.contains("│ PATH "),
            "{text}"
        );
        assert!(!text.contains("env00"));
        press(&mut app, KeyCode::Down);
        let text = screen(&mut app, 80, 24).join("\n");
        assert!(
            text.contains("│ pyenv ") && text.contains("env00"),
            "{text}"
        );
        for _ in 0..25 {
            press(&mut app, KeyCode::Down);
        }
        let text = screen(&mut app, 80, 24).join("\n");
        assert!(text.contains("env25") && !text.contains("env00"), "{text}");
        assert!(text.contains("│ Configured "), "{text}");
    }

    #[test]
    fn narrow_terminals_cut_long_paths_in_the_middle() {
        let (_directory, mut app) = open();
        let mut found = crate::app::picker::tests::discovered();
        found.push(environment(
            "demo-Xq3f9kLm-py3.12",
            EnvSource::Poetry,
            "/home/user/Library/Caches/pypoetry/virtualenvs/demo-Xq3f9kLm-py3.12",
            ready("3.12.7", Some("7.1.1")),
        ));
        event(&mut app, CoreEvent::EnvironmentsDiscovered(found));
        let wide = screen(&mut app, 200, 50);
        let path = "~/Library/Caches/pypoetry/virtualenvs/demo-Xq3f9kLm-py3.12";
        assert!(entry(&wide, "demo-Xq3f9kLm-py3.12").contains(path));
        let narrow = screen(&mut app, 80, 24);
        let line = entry(&narrow, "demo-Xq3f9kLm-py3.12");
        assert!(line.contains("  ~/…/demo-Xq3f9kLm-py3.12  "), "{line}");
        assert!(line.contains("3.12.7  RF 7.1.1"), "{line}");
        // Every heading and row still shows at 80×24.
        for name in [".venv", "venv", "rf6", "3.12.3", "base", "robot"] {
            entry(&narrow, name);
        }
        for heading in [
            "Project",
            "virtualenvwrapper",
            "pyenv",
            "Poetry",
            "conda",
            "PATH",
        ] {
            row_of(&narrow, &format!("│ {heading} "));
        }
    }

    #[test]
    fn tiny_areas_never_panic() {
        let (_directory, mut app) = open();
        typing(&mut app, "e");
        for width in 1..=60 {
            for height in 1..=20 {
                draw(&mut app, width, height);
            }
        }
        let (_directory, mut app) = small();
        press(&mut app, KeyCode::Char('e'));
        for width in [1, 10, 38, 40, 50] {
            for height in [1, 5, 12, 13] {
                draw(&mut app, width, height);
            }
        }
    }
}
