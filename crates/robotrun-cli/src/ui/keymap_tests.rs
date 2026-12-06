//! Every documented shortcut, table-driven: in a given context, a key sends
//! these commands and changes the view state like this.
use super::{help, shortcuts, theme};
use crate::{
    app::{App, Pane, View},
    testing::{NAMES, console, finish, result, results, root, small_project, start},
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use robotrun_core::{
    config::Config,
    execution::results::Status,
    protocol::{Command, FilterField, Operator},
    session::Session,
};
use std::{collections::BTreeSet, time::Instant};
use tempfile::TempDir;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum At {
    /// Explorer focus on `Test 0`.
    Tree,
    /// Explorer focus on the expanded `Suite`.
    Group,
    Source,
    Output,
    Results,
    /// An active run, its output focused.
    Running,
    Filters,
    /// A filter popup field (the expression) in edit.
    FilterInput,
    /// The explorer search field in edit.
    SearchInput,
    Help,
    /// A review of the selection.
    Review,
    /// A review of one target.
    Target,
    /// The stop dialog of an active run.
    Cancel,
}
const ALL: [At; 13] = [
    At::Tree,
    At::Group,
    At::Source,
    At::Output,
    At::Results,
    At::Running,
    At::Filters,
    At::FilterInput,
    At::SearchInput,
    At::Help,
    At::Review,
    At::Target,
    At::Cancel,
];

/// The view state a key may change.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Viewed {
    view: View,
    pane: Pane,
    focus: bool,
    input: Option<FilterField>,
    cursor: usize,
    inspector_scroll: usize,
    help_scroll: usize,
    log_scroll: usize,
    follow_output: bool,
    result_cursor: usize,
    result_scroll: usize,
    dialog_scroll: usize,
    tag_cursor: usize,
}
impl Viewed {
    fn of(app: &App) -> Self {
        Self {
            view: app.view,
            pane: app.pane,
            focus: app.inspector_focus,
            input: app.input,
            cursor: app.cursor,
            inspector_scroll: app.inspector_scroll,
            help_scroll: app.help_scroll,
            log_scroll: app.log_scroll,
            follow_output: app.follow_output,
            result_cursor: app.result_cursor,
            result_scroll: app.result_scroll,
            dialog_scroll: app.dialog_scroll,
            tag_cursor: app.tag_cursor,
        }
    }
}

fn press(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::from(code), Instant::now());
}
/// Three tests below `sub/` and two tags; scroll positions away from zero so
/// that resets show.
fn context(at: At) -> (TempDir, App) {
    let (directory, root) = root();
    let mut project = small_project(&root, &NAMES);
    for tag in ["regression", "smoke"] {
        project.tags.insert(tag.into(), vec![0]);
    }
    let mut app = App::new(Session::new(project, Config::default(), true));
    let lines: Vec<_> = (0..30).map(|i| format!("line {i}")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    match at {
        At::Running | At::Cancel => {
            start(&mut app, "sub/");
            console(&mut app, false, &lines);
        }
        At::Results => {
            start(&mut app, "sub/");
            let statuses = [Status::Pass, Status::Fail, Status::Pass];
            let tests = (NAMES.iter().zip(statuses))
                .map(|(name, status)| result(&format!("Project.Suite.{name}"), status))
                .collect();
            finish(&mut app, results(tests));
        }
        _ => {
            console(&mut app, false, &lines);
        }
    }
    app.cursor = if at == At::Group { 1 } else { 2 };
    app.inspector_scroll = 3;
    app.help_scroll = 3;
    app.dialog_scroll = 4;
    app.log_scroll = 5;
    app.follow_output = false;
    match at {
        At::Tree | At::Group => {}
        At::Source => app.show_pane(Pane::Inspector),
        At::Output | At::Running => app.show_pane(Pane::Execution),
        At::Results => {
            app.show_pane(Pane::Results);
            app.result_cursor = 1;
            app.result_scroll = 4;
        }
        At::Filters => press(&mut app, KeyCode::Char('f')),
        At::FilterInput => {
            press(&mut app, KeyCode::Char('f'));
            press(&mut app, KeyCode::Char('e'));
            crate::testing::typing(&mut app, "smoke");
        }
        At::SearchInput => {
            press(&mut app, KeyCode::Char('/'));
            crate::testing::typing(&mut app, "Te");
        }
        At::Help => {
            press(&mut app, KeyCode::Char('?'));
            app.help_scroll = 3;
        }
        At::Review | At::Target => {
            press(&mut app, KeyCode::Char('a'));
            let open = if at == At::Review { 'r' } else { 't' };
            press(&mut app, KeyCode::Char(open));
            assert!(app.session.review().unwrap().plan.is_ok());
            app.dialog_scroll = 4;
        }
        At::Cancel => press(&mut app, KeyCode::Char('c')),
    }
    (directory, app)
}

struct Case {
    /// The help keycaps and shortcut-bar keys this case exercises.
    docs: &'static [&'static str],
    at: At,
    key: KeyEvent,
    sends: fn(&App) -> Vec<Command>,
    view: fn(&mut Viewed),
}
fn case(
    docs: &'static [&'static str],
    at: At,
    key: KeyEvent,
    sends: fn(&App) -> Vec<Command>,
    view: fn(&mut Viewed),
) -> Case {
    Case {
        docs,
        at,
        key,
        sends,
        view,
    }
}
fn k(code: KeyCode) -> KeyEvent {
    KeyEvent::from(code)
}
fn c(c: char) -> KeyEvent {
    KeyEvent::from(KeyCode::Char(c))
}
fn ctrl(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::CONTROL)
}
fn nothing(_: &App) -> Vec<Command> {
    vec![]
}
fn same(_: &mut Viewed) {}
fn node(app: &App) -> String {
    app.current_node().unwrap().key.clone()
}

#[rustfmt::skip]
fn cases() -> Vec<Case> {
    use KeyCode::*;
    vec![
        // ---- Workspace ----
        case(&["j/k  ↑/↓"], At::Tree, c('j'), nothing, |v| (v.cursor, v.inspector_scroll) = (3, 0)),
        case(&["j/k  ↑/↓"], At::Tree, c('k'), nothing, |v| (v.cursor, v.inspector_scroll) = (1, 0)),
        case(&["j/k  ↑/↓"], At::Tree, k(Down), nothing, |v| (v.cursor, v.inspector_scroll) = (3, 0)),
        case(&["j/k  ↑/↓"], At::Tree, k(Up), nothing, |v| (v.cursor, v.inspector_scroll) = (1, 0)),
        case(&["j/k  ↑/↓", "↑/↓"], At::Source, c('j'), nothing, |v| v.inspector_scroll = 4),
        case(&["j/k  ↑/↓", "↑/↓"], At::Source, k(Up), nothing, |v| v.inspector_scroll = 2),
        case(&["j/k  ↑/↓", "↑/↓"], At::Output, k(Down), nothing, |v| v.log_scroll = 4),
        case(&["j/k  ↑/↓", "↑/↓"], At::Output, c('k'), nothing, |v| v.log_scroll = 6),
        case(&["j/k  ↑/↓", "↑/↓"], At::Running, k(Up), nothing, |v| v.log_scroll = 6),
        case(&["j/k  ↑/↓", "↑/↓"], At::Results, k(Down), nothing, |v| (v.result_cursor, v.result_scroll) = (2, 0)),
        case(&["j/k  ↑/↓", "↑/↓"], At::Results, c('k'), nothing, |v| (v.result_cursor, v.result_scroll) = (0, 0)),
        case(&["Tab"], At::Tree, k(Tab), nothing, |v| v.focus = true),
        case(&["Tab"], At::Source, k(Tab), nothing, |v| v.focus = false),
        case(&["Tab"], At::Output, k(Tab), nothing, |v| v.focus = false),
        case(&["Tab"], At::Running, k(Tab), nothing, |v| v.focus = false),
        case(&["Tab"], At::Results, k(Tab), nothing, |v| v.focus = false),
        case(&["1  2  3"], At::Tree, c('1'), nothing, |v| v.focus = true),
        case(&["1  2  3"], At::Tree, c('2'), nothing, |v| (v.pane, v.focus) = (Pane::Execution, true)),
        case(&["1  2  3"], At::Tree, c('3'), nothing, |v| (v.pane, v.focus) = (Pane::Results, true)),
        case(&["1  2  3"], At::Tree, c('4'), nothing, |v| (v.pane, v.focus) = (Pane::Results, true)),
        case(&["[  ]", "[ ]"], At::Source, c('['), nothing, |v| v.pane = Pane::Results),
        case(&["[  ]", "[ ]"], At::Source, c(']'), nothing, |v| v.pane = Pane::Execution),
        case(&["[  ]", "[ ]"], At::Output, c(']'), nothing, |v| v.pane = Pane::Results),
        case(&["[  ]", "[ ]"], At::Running, c('['), nothing, |v| v.pane = Pane::Inspector),
        case(&["[  ]", "[ ]"], At::Results, c(']'), nothing, |v| v.pane = Pane::Inspector),
        case(&["[  ]"], At::Tree, c(']'), nothing, |v| (v.pane, v.focus) = (Pane::Execution, true)),
        case(&["h/l  ←/→"], At::Group, c('h'), |a| vec![Command::SetExpanded { key: node(a), expanded: false }], same),
        case(&["h/l  ←/→"], At::Group, k(Left), |a| vec![Command::SetExpanded { key: node(a), expanded: false }], same),
        case(&["h/l  ←/→"], At::Tree, c('h'), nothing, |v| (v.cursor, v.inspector_scroll) = (1, 0)),
        case(&["h/l  ←/→"], At::Group, c('l'), |a| vec![Command::SetExpanded { key: node(a), expanded: true }], |v| v.inspector_scroll = 0),
        case(&["h/l  ←/→"], At::Group, k(Right), |a| vec![Command::SetExpanded { key: node(a), expanded: true }], |v| v.inspector_scroll = 0),
        case(&["-  +"], At::Tree, c('-'), |_| vec![Command::CollapseAll], |v| (v.cursor, v.inspector_scroll) = (0, 0)),
        case(&["-  +"], At::Tree, c('+'), |_| vec![Command::ExpandAll], |v| v.inspector_scroll = 0),
        case(&["-  +"], At::Tree, c('='), |_| vec![Command::ExpandAll], |v| v.inspector_scroll = 0),
        case(&["Enter"], At::Tree, k(Enter), nothing, |v| v.focus = true),
        case(&["Enter"], At::Group, k(Enter), |a| vec![Command::ToggleExpanded { key: node(a) }], |v| v.inspector_scroll = 0),
        case(&["Space"], At::Tree, c(' '), |a| vec![Command::ToggleSelection { key: node(a) }], same),
        case(&["Space"], At::Group, c(' '), |a| vec![Command::ToggleSelection { key: node(a) }], same),
        case(&["a / u", "a/u"], At::Tree, c('a'), |_| vec![Command::SelectAllMatching], same),
        case(&["a / u", "a/u"], At::Tree, c('u'), |_| vec![Command::ClearSelection], same),
        case(&["PgUp/PgDn"], At::Tree, k(PageDown), nothing, |v| (v.cursor, v.inspector_scroll) = (4, 0)),
        case(&["PgUp/PgDn"], At::Tree, k(PageUp), nothing, |v| (v.cursor, v.inspector_scroll) = (0, 0)),
        case(&["PgUp/PgDn"], At::Source, k(PageDown), nothing, |v| v.inspector_scroll = 15),
        case(&["PgUp/PgDn"], At::Source, k(PageUp), nothing, |v| v.inspector_scroll = 0),
        case(&["PgUp/PgDn"], At::Output, k(PageUp), nothing, |v| v.log_scroll = 17),
        case(&["PgUp/PgDn"], At::Output, k(PageDown), nothing, |v| (v.log_scroll, v.follow_output) = (0, true)),
        case(&["PgUp/PgDn"], At::Results, k(PageDown), nothing, |v| v.result_scroll = 16),
        case(&["PgUp/PgDn"], At::Results, k(PageUp), nothing, |v| v.result_scroll = 0),
        case(&["R"], At::Tree, c('R'), |_| vec![Command::Refresh], same),
        case(&["R"], At::Source, c('R'), |_| vec![Command::Refresh], same),
        // Unlisted siblings of documented keys.
        case(&[], At::Tree, c('g'), nothing, |v| (v.cursor, v.inspector_scroll) = (0, 0)),
        case(&[], At::Tree, k(Home), nothing, |v| (v.cursor, v.inspector_scroll) = (0, 0)),
        case(&[], At::Tree, c('G'), nothing, |v| (v.cursor, v.inspector_scroll) = (4, 0)),
        case(&[], At::Tree, k(End), nothing, |v| (v.cursor, v.inspector_scroll) = (4, 0)),
        case(&[], At::Source, c('g'), nothing, |v| v.inspector_scroll = 0),
        case(&[], At::Source, k(End), nothing, |v| v.inspector_scroll = 16),
        case(&[], At::Results, k(Home), nothing, |v| (v.result_cursor, v.result_scroll) = (0, 0)),
        case(&[], At::Results, k(End), nothing, |v| (v.result_cursor, v.result_scroll) = (2, 0)),
        // ---- Run ----
        case(&["t"], At::Tree, c('t'), |a| vec![Command::ReviewNode { key: node(a) }], |v| v.dialog_scroll = 0),
        case(&["t"], At::Group, c('t'), |a| vec![Command::ReviewNode { key: node(a) }], |v| v.dialog_scroll = 0),
        case(&["t"], At::Source, c('t'), |a| vec![Command::ReviewNode { key: node(a) }], |v| v.dialog_scroll = 0),
        case(&["r"], At::Tree, c('r'), |_| vec![Command::ReviewSelection], |v| v.dialog_scroll = 0),
        case(&["r"], At::Source, c('r'), |_| vec![Command::ReviewSelection], |v| v.dialog_scroll = 0),
        case(&["r"], At::Running, c('r'), |_| vec![Command::ReviewLastRun], |v| v.dialog_scroll = 0),
        case(&["s"], At::Tree, c('s'), |_| vec![Command::CycleScope { forward: true }], same),
        case(&["←/→"], At::Review, k(Left), |_| vec![Command::CycleScope { forward: false }], |v| v.dialog_scroll = 0),
        case(&["←/→"], At::Review, k(Right), |_| vec![Command::CycleScope { forward: true }], |v| v.dialog_scroll = 0),
        case(&["←/→"], At::Review, c('h'), |_| vec![Command::CycleScope { forward: false }], |v| v.dialog_scroll = 0),
        case(&["←/→"], At::Review, c('l'), |_| vec![Command::CycleScope { forward: true }], |v| v.dialog_scroll = 0),
        case(&["←/→"], At::Review, k(Tab), |_| vec![Command::CycleScope { forward: true }], |v| v.dialog_scroll = 0),
        case(&["←/→"], At::Review, c('s'), |_| vec![Command::CycleScope { forward: true }], |v| v.dialog_scroll = 0),
        case(&["←/→"], At::Target, k(Left), nothing, same),
        case(&["←/→"], At::Target, k(Right), nothing, same),
        case(&["Enter / Esc", "⏎"], At::Review, k(Enter), |_| vec![Command::ConfirmRun], same),
        case(&["Enter / Esc", "⏎"], At::Target, k(Enter), |_| vec![Command::ConfirmRun], same),
        case(&["Enter / Esc", "Esc"], At::Review, k(Esc), |_| vec![Command::CloseReview], same),
        case(&["Enter / Esc", "Esc"], At::Target, k(Esc), |_| vec![Command::CloseReview], same),
        case(&[], At::Review, c('q'), |_| vec![Command::CloseReview], same),
        case(&["↑/↓"], At::Review, k(Down), nothing, |v| v.dialog_scroll = 5),
        case(&["↑/↓"], At::Review, c('k'), nothing, |v| v.dialog_scroll = 3),
        case(&["↑/↓"], At::Target, k(Up), nothing, |v| v.dialog_scroll = 3),
        case(&["↑/↓"], At::Target, c('j'), nothing, |v| v.dialog_scroll = 5),
        case(&[], At::Review, k(PageDown), nothing, |v| v.dialog_scroll = 19),
        case(&[], At::Review, k(PageUp), nothing, |v| v.dialog_scroll = 0),
        case(&["G"], At::Output, c('G'), nothing, |v| (v.log_scroll, v.follow_output) = (0, true)),
        case(&["G"], At::Running, c('G'), nothing, |v| (v.log_scroll, v.follow_output) = (0, true)),
        case(&["G"], At::Output, k(End), nothing, |v| (v.log_scroll, v.follow_output) = (0, true)),
        case(&[], At::Output, c('g'), nothing, |v| v.log_scroll = 29),
        case(&[], At::Running, k(Home), nothing, |v| v.log_scroll = 29),
        case(&["c"], At::Running, c('c'), |_| vec![Command::RequestCancel], same),
        case(&["c"], At::Tree, c('c'), |_| vec![Command::RequestCancel], same),
        case(&["r in Output", "r"], At::Output, c('r'), |_| vec![Command::ReviewLastRun], |v| v.dialog_scroll = 0),
        case(&["t in Results", "t/⏎"], At::Results, c('t'), |_| vec![Command::ReviewResult { index: 1 }], |v| v.dialog_scroll = 0),
        case(&["t in Results", "t/⏎"], At::Results, k(Enter), |_| vec![Command::ReviewResult { index: 1 }], |v| v.dialog_scroll = 0),
        case(&["F"], At::Results, c('F'), |_| vec![Command::ReviewFailed], |v| v.dialog_scroll = 0),
        case(&["F"], At::Tree, c('F'), |_| vec![Command::ReviewFailed], |v| v.dialog_scroll = 0),
        // ---- Filter popup ----
        case(&["f"], At::Tree, c('f'), |_| vec![Command::BeginFilterEdit], |v| v.view = View::Filters),
        case(&["f"], At::Source, c('f'), |_| vec![Command::BeginFilterEdit], |v| v.view = View::Filters),
        case(&["f"], At::Filters, c('f'), |_| vec![Command::CancelFilterEdit], |v| v.view = View::Explorer),
        case(&["/  s  d", "/"], At::Tree, c('/'), nothing, |v| v.input = Some(FilterField::Search)),
        case(&["/  s  d"], At::Filters, c('/'), nothing, |v| v.input = Some(FilterField::Search)),
        case(&["/  s  d"], At::Filters, c('s'), nothing, |v| v.input = Some(FilterField::Suite)),
        case(&["/  s  d"], At::Filters, c('d'), nothing, |v| v.input = Some(FilterField::Directory)),
        case(&["e"], At::Filters, c('e'), nothing, |v| v.input = Some(FilterField::Expression)),
        case(&["j/k Space"], At::Filters, c('j'), nothing, |v| v.tag_cursor = 1),
        case(&["j/k Space"], At::Filters, c('k'), nothing, same),
        case(&["j/k Space", "Space"], At::Filters, c(' '), |_| vec![Command::AddTag { tag: "regression".into() }], same),
        case(&["& | ! ( )"], At::Filters, c('&'), |_| vec![Command::AppendOperator(Operator::And)], same),
        case(&["& | ! ( )"], At::Filters, c('|'), |_| vec![Command::AppendOperator(Operator::Or)], same),
        case(&["& | ! ( )"], At::Filters, c('!'), |_| vec![Command::AppendOperator(Operator::Not)], same),
        case(&["& | ! ( )"], At::Filters, c('('), |_| vec![Command::AppendOperator(Operator::Open)], same),
        case(&["& | ! ( )"], At::Filters, c(')'), |_| vec![Command::AppendOperator(Operator::Close)], same),
        case(&[], At::Filters, k(Backspace), |_| vec![Command::RemoveLastTerm], same),
        case(&[], At::Filters, c('u'), |_| vec![Command::ClearFilter], same),
        case(&["Tab"], At::Filters, k(Tab), nothing, |v| v.input = Some(FilterField::Search)),
        case(&["Tab"], At::Filters, k(BackTab), nothing, |v| v.input = Some(FilterField::Search)),
        case(&["Tab"], At::FilterInput, k(Tab), nothing, |v| v.input = None),
        case(&["Enter", "⏎"], At::Filters, k(Enter), |_| vec![Command::ApplyFilterEdit], |v| v.view = View::Explorer),
        case(&["Enter", "⏎"], At::FilterInput, k(Enter), nothing, |v| v.input = None),
        case(&["⏎"], At::SearchInput, k(Enter), nothing, |v| v.input = None),
        case(&["Ctrl+Enter"], At::FilterInput, ctrl(Enter), |_| vec![Command::ApplyFilterEdit], |v| (v.view, v.input) = (View::Explorer, None)),
        case(&["Ctrl+Enter"], At::SearchInput, ctrl(Enter), nothing, |v| v.input = None),
        case(&["Esc"], At::FilterInput, k(Esc), nothing, |v| v.input = None),
        case(&["Esc"], At::SearchInput, k(Esc), nothing, |v| v.input = None),
        case(&["Esc"], At::Filters, k(Esc), |_| vec![Command::CancelFilterEdit], |v| v.view = View::Explorer),
        case(&[], At::Filters, c('q'), |_| vec![Command::CancelFilterEdit], |v| v.view = View::Explorer),
        case(&[], At::FilterInput, c('q'), |_| vec![Command::SetFilterField { field: FilterField::Expression, value: "smokeq".into() }], same),
        case(&[], At::FilterInput, k(Backspace), |_| vec![Command::SetFilterField { field: FilterField::Expression, value: "smok".into() }], same),
        case(&[], At::SearchInput, c('j'), |_| vec![Command::SetFilterField { field: FilterField::Search, value: "Tej".into() }], same),
        // ---- General ----
        case(&["? / Esc", "?"], At::Tree, c('?'), nothing, |v| (v.view, v.help_scroll) = (View::Help, 0)),
        case(&["? / Esc", "?"], At::Source, c('?'), nothing, |v| (v.view, v.help_scroll) = (View::Help, 0)),
        case(&["?"], At::Output, c('?'), nothing, |v| (v.view, v.help_scroll) = (View::Help, 0)),
        case(&["?"], At::Running, c('?'), nothing, |v| (v.view, v.help_scroll) = (View::Help, 0)),
        case(&["?"], At::Results, c('?'), nothing, |v| (v.view, v.help_scroll) = (View::Help, 0)),
        case(&["? / Esc", "Esc / ?"], At::Help, c('?'), nothing, |v| v.view = View::Explorer),
        case(&["? / Esc", "Esc / ?", "Esc"], At::Help, k(Esc), nothing, |v| v.view = View::Explorer),
        case(&["? / Esc"], At::Source, k(Esc), nothing, |v| v.focus = false),
        case(&["q / Ctrl+C", "q"], At::Tree, c('q'), |_| vec![Command::Quit], same),
        case(&["q / Ctrl+C", "q"], At::Source, c('q'), |_| vec![Command::Quit], same),
        case(&["q"], At::Output, c('q'), |_| vec![Command::Quit], same),
        case(&["q / Ctrl+C", "q"], At::Running, c('q'), |_| vec![Command::Quit], same),
        case(&["q"], At::Results, c('q'), |_| vec![Command::Quit], same),
        case(&["q / Ctrl+C"], At::Tree, ctrl(Char('c')), |_| vec![Command::Quit], same),
        case(&["q / Ctrl+C"], At::Running, ctrl(Char('c')), |_| vec![Command::Quit], same),
        case(&["q / Ctrl+C"], At::Filters, ctrl(Char('c')), |_| vec![Command::Quit], same),
        case(&["q / Ctrl+C"], At::Help, ctrl(Char('c')), |_| vec![Command::Quit], same),
        case(&["q / Ctrl+C"], At::SearchInput, ctrl(Char('c')), nothing, same),
        case(&["q / Ctrl+C"], At::Review, ctrl(Char('c')), nothing, same),
        case(&[], At::Help, c('q'), nothing, |v| v.view = View::Explorer),
        case(&["Ctrl+U"], At::FilterInput, ctrl(Char('u')), |_| vec![Command::SetFilterField { field: FilterField::Expression, value: String::new() }], same),
        case(&["Ctrl+U"], At::SearchInput, ctrl(Char('u')), |_| vec![Command::SetFilterField { field: FilterField::Search, value: String::new() }], same),
        // ---- Help footer ----
        case(&["↑/↓ PgUp/PgDn", "↑/↓"], At::Help, k(Down), nothing, |v| v.help_scroll = 4),
        case(&["↑/↓ PgUp/PgDn", "↑/↓"], At::Help, c('k'), nothing, |v| v.help_scroll = 2),
        case(&["↑/↓ PgUp/PgDn"], At::Help, k(PageDown), nothing, |v| v.help_scroll = 15),
        case(&["↑/↓ PgUp/PgDn"], At::Help, k(PageUp), nothing, |v| v.help_scroll = 0),
        case(&[], At::Help, c('G'), nothing, |v| v.help_scroll = 45),
        case(&[], At::Help, k(Home), nothing, |v| v.help_scroll = 0),
        // ---- Stop dialog ----
        case(&["⏎/y"], At::Cancel, k(Enter), |_| vec![Command::ConfirmCancel], same),
        case(&["⏎/y"], At::Cancel, c('y'), |_| vec![Command::ConfirmCancel], same),
        case(&["Esc/n"], At::Cancel, k(Esc), |_| vec![Command::DismissCancel], same),
        case(&["Esc/n"], At::Cancel, c('n'), |_| vec![Command::DismissCancel], same),
        case(&[], At::Cancel, c('q'), nothing, same),
        case(&[], At::Cancel, c('c'), nothing, same),
    ]
}

#[test]
fn every_shortcut_sends_its_commands_and_changes_only_its_view_state() {
    for case in cases() {
        let (_directory, mut app) = context(case.at);
        let before = Viewed::of(&app);
        let expected = (case.sends)(&app);
        let what = format!("{:?} {:?} ({:?})", case.at, case.key.code, case.docs);
        assert_eq!(app.map_key(case.key), expected, "{what}");
        let mut view = before;
        (case.view)(&mut view);
        assert_eq!(Viewed::of(&app), view, "{what}");
    }
}

/// The keys printed in `theme::key_style()` spans.
fn keycaps(lines: Vec<ratatui::text::Line<'static>>) -> Vec<String> {
    (lines.into_iter())
        .flat_map(|line| line.spans)
        .filter(|span| span.style == theme::key_style())
        .map(|span| span.content.trim().to_owned())
        .collect()
}

#[test]
fn every_key_in_the_help_screen_has_a_case() {
    let covered: BTreeSet<&str> = cases()
        .iter()
        .flat_map(|c| c.docs.iter().copied())
        .collect();
    let mut documented = keycaps(help::lines());
    assert!(documented.len() > 30, "{documented:?}");
    documented.extend(keycaps(help::hints(80)));
    documented.extend(keycaps(help::hints(30)));
    let missing: Vec<_> = (documented.iter())
        .filter(|key| !covered.contains(key.as_str()))
        .collect();
    assert!(missing.is_empty(), "help keys without a case: {missing:?}");
}

#[test]
fn every_key_in_each_shortcut_bar_has_a_case_in_that_context() {
    // `Group` shows the same bar as `Tree`.
    for at in ALL.into_iter().filter(|at| *at != At::Group) {
        let (_directory, app) = context(at);
        let (mode, _, keys) = shortcuts(&app);
        for (key, _) in keys {
            let found = cases()
                .iter()
                .any(|case| case.at == at && case.docs.contains(&key));
            assert!(found, "{mode} ({at:?}) shows {key:?} without a case");
        }
    }
}
