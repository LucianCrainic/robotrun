//! Every key of the keymap table, table-driven: in a given context, a key
//! sends these commands and changes the view state like this. The coverage
//! tests check that every binding (so every key the help screen lists) and
//! every key a footer shows has a case.
use super::keymap::{self, BINDINGS, Binding, Key};
use crate::{
    app::{
        App, Card, HistoryFocus, Pane, PickerView, View,
        overrides::{OverrideInput, Target},
    },
    config::Layout,
    testing::{NAMES, app_for, console, finish, result, results, root, small_project, start},
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use robotrun_core::{
    execution::results::Status,
    overrides::{OverrideScope, Overrides},
    protocol::{Command, FilterField, Operator},
    state::FrontendState,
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
    /// History's list, three runs, the cursor on the middle one.
    History,
    /// History's detail of the middle run.
    HistoryDetail,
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
    /// The stop dialog quitting opened.
    QuitPrompt,
    /// The environment picker.
    Picker,
    /// The confirmation of a delete from History.
    Delete,
    /// Monitor mode, no run.
    Monitor,
    /// Monitor mode during a run.
    MonitorRunning,
    /// Monitor mode after a run with a failure.
    MonitorFailures,
    /// The run environment editor: five overridden rows, the cursor on the second.
    Overrides,
    /// The editor with its cursor on an environment variable.
    OverrideEnv,
    /// The editor's text field, editing the log title.
    OverrideInput,
    /// History with other runs in progress.
    HistoryLive,
    /// The list of runs in progress.
    Attach,
}
const ALL: [At; 25] = [
    At::Tree,
    At::Group,
    At::Source,
    At::Output,
    At::History,
    At::HistoryDetail,
    At::Running,
    At::Filters,
    At::FilterInput,
    At::SearchInput,
    At::Help,
    At::Review,
    At::Target,
    At::Cancel,
    At::QuitPrompt,
    At::Picker,
    At::Delete,
    At::Monitor,
    At::MonitorRunning,
    At::MonitorFailures,
    At::Overrides,
    At::OverrideEnv,
    At::OverrideInput,
    At::HistoryLive,
    At::Attach,
];

/// The view state a key may change.
#[derive(Clone, Debug, PartialEq)]
struct Viewed {
    view: View,
    pane: Pane,
    focus: bool,
    input: Option<FilterField>,
    cursor: usize,
    source_scroll: usize,
    help_scroll: usize,
    log_scroll: usize,
    follow_output: bool,
    result_cursor: usize,
    result_scroll: usize,
    history_focus: HistoryFocus,
    marks: Vec<String>,
    failures_only: bool,
    picker: Option<PickerView>,
    layout: Option<Layout>,
    zoomed: bool,
    split: u16,
    dialog_scroll: usize,
    tag_cursor: usize,
    overrides: Option<Seen>,
    attach: Option<usize>,
    /// The monitor's focused card, whether it is zoomed, the selected test.
    monitor: (Option<Card>, bool, Option<String>),
}
/// What the keys change of the run environment editor.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    scope: OverrideScope,
    cursor: usize,
    query: String,
    only_overridden: bool,
    input: Option<OverrideInput>,
}
impl Seen {
    fn opened() -> Self {
        Self {
            scope: OverrideScope::Run,
            cursor: 0,
            query: String::new(),
            only_overridden: false,
            input: None,
        }
    }
}
impl Viewed {
    fn ov(&mut self) -> &mut Seen {
        self.overrides.as_mut().expect("the editor is open")
    }
    fn editing(&mut self, target: Target, text: &str) {
        self.ov().input = Some(OverrideInput {
            target,
            text: text.into(),
            error: None,
        });
    }
    fn of(app: &App) -> Self {
        Self {
            view: app.view,
            pane: app.pane,
            focus: app.detail_focus,
            input: app.input,
            cursor: app.cursor,
            source_scroll: app.source_scroll,
            help_scroll: app.help_scroll,
            log_scroll: app.log_scroll,
            follow_output: app.follow_output,
            result_cursor: app.history.cursor,
            result_scroll: app.history.detail_scroll,
            history_focus: app.history.focus,
            marks: app.history.marks.clone(),
            failures_only: app.history.failures_only,
            picker: app.picker.clone(),
            layout: app.layout.chosen,
            zoomed: app.layout.zoomed(),
            split: app.layout.split,
            dialog_scroll: app.dialog_scroll,
            tag_cursor: app.tag_cursor,
            overrides: app.overrides.as_ref().map(|view| Seen {
                scope: view.scope,
                cursor: view.cursor,
                query: view.query.clone(),
                only_overridden: view.only_overridden,
                input: view.input.clone(),
            }),
            attach: app.attach,
            monitor: (
                app.monitor.focus,
                app.monitor.zoomed,
                app.monitor.selected.clone(),
            ),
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
    let mut app = app_for(project);
    let lines: Vec<_> = (0..30).map(|i| format!("line {i}")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    match at {
        At::Running | At::Cancel | At::QuitPrompt | At::MonitorRunning => {
            start(&mut app, "sub/");
            console(&mut app, false, &lines);
        }
        At::History | At::HistoryDetail | At::Delete | At::MonitorFailures => {
            for _ in 0..3 {
                start(&mut app, "sub/");
                let statuses = [Status::Pass, Status::Fail, Status::Pass];
                let tests = (NAMES.iter().zip(statuses))
                    .map(|(name, status)| result(&format!("Project.Suite.{name}"), status))
                    .collect();
                finish(&mut app, results(tests));
            }
            assert_eq!(app.session.history().len(), 3);
        }
        _ => {
            console(&mut app, false, &lines);
        }
    }
    app.cursor = if at == At::Group { 1 } else { 2 };
    app.source_scroll = 3;
    app.help_scroll = 3;
    app.dialog_scroll = 4;
    app.log_scroll = 5;
    app.follow_output = false;
    match at {
        At::Tree | At::Group => {}
        At::Source => app.show_pane(Pane::Source),
        At::Output | At::Running => app.show_pane(Pane::Output),
        At::History | At::HistoryDetail | At::Delete => {
            app.show_pane(Pane::History);
            app.history.cursor = 1;
            app.history.detail_scroll = 4;
            if at == At::HistoryDetail {
                app.history.focus = HistoryFocus::Detail;
            }
            if at == At::Delete {
                press(&mut app, KeyCode::Char('d'));
                assert!(app.session.pending_delete().is_some());
                crate::testing::after_pause(&mut app);
            }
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
        At::Overrides | At::OverrideEnv | At::OverrideInput => {
            let layer = run_layer();
            app.apply(
                vec![Command::SetOverrides {
                    scope: OverrideScope::Run,
                    overrides: Box::new(layer),
                }],
                Instant::now(),
            );
            press(&mut app, KeyCode::Char('E'));
            press(&mut app, KeyCode::Char('o'));
            let moves = if at == At::OverrideEnv { 3 } else { 1 };
            for _ in 0..moves {
                press(&mut app, KeyCode::Down);
            }
            if at == At::OverrideInput {
                press(&mut app, KeyCode::Enter);
                assert!(app.overrides.as_ref().unwrap().input.is_some());
            }
        }
        At::HistoryLive | At::Attach => {
            crate::testing::live_runs(&mut app, 2);
            app.show_pane(Pane::History);
            if at == At::Attach {
                press(&mut app, KeyCode::Char('a'));
                assert_eq!(app.attach, Some(0));
            }
        }
        At::QuitPrompt => {
            press(&mut app, KeyCode::Char('q'));
            assert!(
                app.session
                    .cancel_prompt()
                    .is_some_and(|prompt| prompt.quit)
            );
        }
        At::Picker => {
            press(&mut app, KeyCode::Char('e'));
            assert!(app.picker.is_some());
        }
        At::Monitor | At::MonitorRunning | At::MonitorFailures => {
            press(&mut app, KeyCode::Char('M'));
            assert_eq!(app.view, View::Monitor);
            // The keys move in the cards the last frame drew.
            crate::testing::draw(&mut app, 120, 35);
        }
    }
    (directory, app)
}

struct Case {
    at: At,
    key: KeyEvent,
    sends: fn(&App) -> Vec<Command>,
    view: fn(&mut Viewed),
}
fn case(at: At, key: KeyEvent, sends: fn(&App) -> Vec<Command>, view: fn(&mut Viewed)) -> Case {
    Case {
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
/// The next-run layer of the editor's contexts: five rows when only
/// overridden rows show (three settings, two environment variables).
fn run_layer() -> Overrides {
    let mut layer = Overrides {
        loglevel: Some("DEBUG".into()),
        log_title: Some("Run log".into()),
        report_title: Some("Run report".into()),
        ..Overrides::default()
    };
    layer.env.insert("ROBOTRUN_KEYMAP_A".into(), "1".into());
    layer.env.insert("ROBOTRUN_KEYMAP_B".into(), "2".into());
    layer
}
/// `SetOverrides` of the next-run layer, changed by `change`.
fn run_set(app: &App, change: fn(&mut Overrides)) -> Vec<Command> {
    let mut layer = app.session.overrides(OverrideScope::Run).clone();
    change(&mut layer);
    vec![Command::SetOverrides {
        scope: OverrideScope::Run,
        overrides: Box::new(layer),
    }]
}
fn nothing(_: &App) -> Vec<Command> {
    vec![]
}
fn same(_: &mut Viewed) {}
fn node(app: &App) -> String {
    app.current_node().unwrap().key.clone()
}
/// The History run on `row`.
fn run(app: &App, row: usize) -> String {
    app.session.history()[row].id.clone()
}
/// The `frontends.tui` table sent when the view changes from the defaults.
fn saved(layout: Option<&str>, split: i64, tab: &str) -> Vec<Command> {
    let mut table = toml::Table::new();
    if let Some(layout) = layout {
        table.insert("layout".into(), layout.into());
    }
    table.insert("split".into(), split.into());
    table.insert("detail_tab".into(), tab.into());
    vec![Command::SetFrontendState {
        frontend: "tui".into(),
        state: FrontendState(table),
    }]
}

#[rustfmt::skip]
fn cases() -> Vec<Case> {
    use KeyCode::*;
    vec![
        // ---- anywhere ----
        case(At::Tree, c('q'), |_| vec![Command::Quit], same),
        case(At::Source, c('q'), |_| vec![Command::Quit], same),
        case(At::Output, c('q'), |_| vec![Command::Quit], same),
        case(At::Running, c('q'), |_| vec![Command::Quit], same),
        case(At::History, c('q'), |_| vec![Command::Quit], same),
        case(At::HistoryDetail, c('q'), |_| vec![Command::Quit], same),
        case(At::Tree, ctrl(Char('c')), |_| vec![Command::Quit], same),
        case(At::Running, ctrl(Char('c')), |_| vec![Command::Quit], same),
        case(At::Tree, c('?'), nothing, |v| (v.view, v.help_scroll) = (View::Help, 0)),
        case(At::Source, c('?'), nothing, |v| (v.view, v.help_scroll) = (View::Help, 0)),
        case(At::Output, c('?'), nothing, |v| (v.view, v.help_scroll) = (View::Help, 0)),
        case(At::Running, c('?'), nothing, |v| (v.view, v.help_scroll) = (View::Help, 0)),
        case(At::History, c('?'), nothing, |v| (v.view, v.help_scroll) = (View::Help, 0)),
        case(At::HistoryDetail, c('?'), nothing, |v| (v.view, v.help_scroll) = (View::Help, 0)),
        case(At::Tree, c('1'), nothing, |v| v.focus = true),
        case(At::Tree, c('2'), |_| saved(None, 42, "output"), |v| (v.pane, v.focus) = (Pane::Output, true)),
        case(At::Tree, c('3'), |_| saved(None, 42, "history"), |v| (v.pane, v.focus) = (Pane::History, true)),
        case(At::Tree, c('4'), |_| saved(None, 42, "history"), |v| (v.pane, v.focus) = (Pane::History, true)),
        case(At::Source, c('['), |_| saved(None, 42, "history"), |v| v.pane = Pane::History),
        case(At::Source, c(']'), |_| saved(None, 42, "output"), |v| v.pane = Pane::Output),
        case(At::Output, c(']'), |_| saved(None, 42, "history"), |v| v.pane = Pane::History),
        case(At::Running, c('['), nothing, |v| v.pane = Pane::Source),
        case(At::History, c(']'), nothing, |v| v.pane = Pane::Source),
        case(At::Tree, c(']'), |_| saved(None, 42, "output"), |v| (v.pane, v.focus) = (Pane::Output, true)),
        case(At::Tree, c('H'), |_| saved(None, 42, "history"), |v| (v.pane, v.focus) = (Pane::History, true)),
        case(At::HistoryDetail, c('H'), |_| saved(None, 42, "history"), |v| v.history_focus = HistoryFocus::List),
        case(At::Tree, c('e'), nothing, |v| v.picker = Some(PickerView::default())),
        case(At::Source, c('e'), nothing, |v| v.picker = Some(PickerView::default())),
        case(At::Tree, c('X'), |_| vec![Command::ResetResults], same),
        case(At::History, c('X'), |_| vec![Command::ResetResults], same),
        // A zoom is not remembered, so it saves nothing.
        case(At::Tree, c('z'), nothing, |v| (v.layout, v.zoomed) = (Some(Layout::Explorer), true)),
        case(At::Source, c('z'), nothing, |v| (v.layout, v.zoomed) = (Some(Layout::Detail), true)),
        case(At::Tree, c('\\'), |_| saved(Some("stacked"), 42, "source"), |v| v.layout = Some(Layout::Stacked)),
        case(At::Tree, c('<'), |_| saved(None, 37, "source"), |v| v.split = 37),
        case(At::Tree, c('>'), |_| saved(None, 47, "source"), |v| v.split = 47),
        case(At::Tree, k(Tab), nothing, |v| v.focus = true),
        case(At::Source, k(Tab), nothing, |v| v.focus = false),
        case(At::Output, k(Tab), nothing, |v| v.focus = false),
        case(At::Running, k(Tab), nothing, |v| v.focus = false),
        case(At::History, k(Tab), nothing, |v| v.focus = false),
        case(At::HistoryDetail, k(Tab), nothing, |v| v.focus = false),
        case(At::Source, k(Esc), nothing, |v| v.focus = false),
        case(At::History, k(Esc), nothing, |v| v.focus = false),
        case(At::Tree, c('f'), |_| vec![Command::BeginFilterEdit], |v| v.view = View::Filters),
        case(At::Source, c('f'), |_| vec![Command::BeginFilterEdit], |v| v.view = View::Filters),
        case(At::Tree, c('/'), nothing, |v| v.input = Some(FilterField::Search)),
        case(At::Tree, c('r'), |_| vec![Command::ReviewSelection], |v| v.dialog_scroll = 0),
        case(At::Source, c('r'), |_| vec![Command::ReviewSelection], |v| v.dialog_scroll = 0),
        case(At::Tree, c('t'), |a| vec![Command::ReviewNode { key: node(a) }], |v| v.dialog_scroll = 0),
        case(At::Group, c('t'), |a| vec![Command::ReviewNode { key: node(a) }], |v| v.dialog_scroll = 0),
        case(At::Source, c('t'), |a| vec![Command::ReviewNode { key: node(a) }], |v| v.dialog_scroll = 0),
        case(At::Tree, c('F'), |_| vec![Command::ReviewFailed], |v| v.dialog_scroll = 0),
        case(At::History, c('F'), |_| vec![Command::ReviewFailed], |v| v.dialog_scroll = 0),
        case(At::HistoryDetail, c('F'), |_| vec![Command::ReviewFailed], |v| v.dialog_scroll = 0),
        case(At::Tree, c('R'), |_| vec![Command::Refresh, Command::RefreshHistory], same),
        case(At::Source, c('R'), |_| vec![Command::Refresh, Command::RefreshHistory], same),
        // A run refreshes nothing; the session says why.
        case(At::Running, c('R'), |_| vec![Command::Refresh], same),
        case(At::Running, c('c'), |_| vec![Command::RequestCancel], same),
        case(At::Tree, c('c'), |_| vec![Command::RequestCancel], same),
        case(At::Tree, c('M'), nothing, |v| v.view = View::Monitor),
        case(At::Running, c('M'), nothing, |v| v.view = View::Monitor),
        case(At::Tree, c('A'), |_| vec![Command::SetRerunFailed { attempts: 1 }], same),
        case(At::History, c('A'), |_| vec![Command::SetRerunFailed { attempts: 1 }], same),
        // The clipboard is an escape sequence and a toast, not view state.
        case(At::Tree, c('y'), nothing, same),
        case(At::Output, c('y'), nothing, same),
        case(At::History, c('y'), nothing, same),
        case(At::HistoryDetail, c('y'), nothing, same),
        // ---- explorer ----
        case(At::Tree, c('j'), nothing, |v| (v.cursor, v.source_scroll) = (3, 0)),
        case(At::Tree, c('k'), nothing, |v| (v.cursor, v.source_scroll) = (1, 0)),
        case(At::Tree, k(Down), nothing, |v| (v.cursor, v.source_scroll) = (3, 0)),
        case(At::Tree, k(Up), nothing, |v| (v.cursor, v.source_scroll) = (1, 0)),
        case(At::Tree, k(PageDown), nothing, |v| (v.cursor, v.source_scroll) = (4, 0)),
        case(At::Tree, k(PageUp), nothing, |v| (v.cursor, v.source_scroll) = (0, 0)),
        case(At::Tree, c('g'), nothing, |v| (v.cursor, v.source_scroll) = (0, 0)),
        case(At::Tree, k(Home), nothing, |v| (v.cursor, v.source_scroll) = (0, 0)),
        case(At::Tree, c('G'), nothing, |v| (v.cursor, v.source_scroll) = (4, 0)),
        case(At::Tree, k(End), nothing, |v| (v.cursor, v.source_scroll) = (4, 0)),
        case(At::Group, c('h'), |a| vec![Command::SetExpanded { key: node(a), expanded: false }], same),
        case(At::Group, k(Left), |a| vec![Command::SetExpanded { key: node(a), expanded: false }], same),
        case(At::Tree, c('h'), nothing, |v| (v.cursor, v.source_scroll) = (1, 0)),
        case(At::Group, c('l'), |a| vec![Command::SetExpanded { key: node(a), expanded: true }], |v| v.source_scroll = 0),
        case(At::Group, k(Right), |a| vec![Command::SetExpanded { key: node(a), expanded: true }], |v| v.source_scroll = 0),
        case(At::Tree, k(Enter), nothing, |v| v.focus = true),
        case(At::Group, k(Enter), |a| vec![Command::ToggleExpanded { key: node(a) }], |v| v.source_scroll = 0),
        case(At::Tree, c('-'), |_| vec![Command::CollapseAll], |v| (v.cursor, v.source_scroll) = (0, 0)),
        case(At::Tree, c('+'), |_| vec![Command::ExpandAll], |v| v.source_scroll = 0),
        case(At::Tree, c('='), |_| vec![Command::ExpandAll], |v| v.source_scroll = 0),
        case(At::Tree, c(' '), |a| vec![Command::ToggleSelection { key: node(a) }], same),
        case(At::Group, c(' '), |a| vec![Command::ToggleSelection { key: node(a) }], same),
        case(At::Tree, c('a'), |_| vec![Command::SelectAllMatching], same),
        case(At::Tree, c('u'), |_| vec![Command::ClearSelection], same),
        case(At::Tree, c('s'), |_| vec![Command::CycleScope { forward: true }], same),
        // ---- source ----
        case(At::Source, c('j'), nothing, |v| v.source_scroll = 4),
        case(At::Source, k(Down), nothing, |v| v.source_scroll = 4),
        case(At::Source, c('k'), nothing, |v| v.source_scroll = 2),
        case(At::Source, k(Up), nothing, |v| v.source_scroll = 2),
        case(At::Source, k(PageDown), nothing, |v| v.source_scroll = 15),
        case(At::Source, k(PageUp), nothing, |v| v.source_scroll = 0),
        case(At::Source, c('g'), nothing, |v| v.source_scroll = 0),
        case(At::Source, k(Home), nothing, |v| v.source_scroll = 0),
        case(At::Source, c('G'), nothing, |v| v.source_scroll = usize::from(u16::MAX)),
        case(At::Source, k(End), nothing, |v| v.source_scroll = usize::from(u16::MAX)),
        // No run is viewed: a toast says so.
        case(At::Source, k(Enter), nothing, same),
        case(At::Source, c('Y'), nothing, same),
        // ---- output ----
        case(At::Output, c('r'), |_| vec![Command::ReviewLastRun], |v| v.dialog_scroll = 0),
        case(At::Running, c('r'), |_| vec![Command::ReviewLastRun], |v| v.dialog_scroll = 0),
        case(At::Output, k(Down), nothing, |v| v.log_scroll = 4),
        case(At::Output, c('j'), nothing, |v| v.log_scroll = 4),
        case(At::Output, c('k'), nothing, |v| v.log_scroll = 6),
        case(At::Running, k(Up), nothing, |v| v.log_scroll = 6),
        case(At::Running, c('j'), nothing, |v| v.log_scroll = 4),
        case(At::Output, k(PageUp), nothing, |v| v.log_scroll = 17),
        case(At::Output, k(PageDown), nothing, |v| (v.log_scroll, v.follow_output) = (0, true)),
        case(At::Output, c('g'), nothing, |v| v.log_scroll = 29),
        case(At::Running, k(Home), nothing, |v| v.log_scroll = 29),
        case(At::Output, c('G'), nothing, |v| (v.log_scroll, v.follow_output) = (0, true)),
        case(At::Running, c('G'), nothing, |v| (v.log_scroll, v.follow_output) = (0, true)),
        case(At::Output, k(End), nothing, |v| (v.log_scroll, v.follow_output) = (0, true)),
        // ---- history list ----
        case(At::History, k(Enter), |a| vec![Command::ViewRun { id: run(a, 1) }], same),
        case(At::History, c(' '), nothing, |v| v.marks = vec![]),
        case(At::History, c('m'), |_| vec![Command::MergeRuns { ids: vec![] }], |v| v.dialog_scroll = 0),
        case(At::History, c('p'), |a| vec![Command::TogglePin { id: run(a, 1) }], same),
        case(At::History, c('d'), |a| vec![Command::DeleteRuns { ids: vec![run(a, 1)] }], same),
        case(At::History, c('l'), nothing, |v| v.history_focus = HistoryFocus::Detail),
        case(At::History, k(Right), nothing, |v| v.history_focus = HistoryFocus::Detail),
        case(At::History, c('j'), |a| vec![Command::FocusRun { id: run(a, 2) }], |v| (v.result_cursor, v.result_scroll) = (2, 0)),
        case(At::History, k(Down), |a| vec![Command::FocusRun { id: run(a, 2) }], |v| (v.result_cursor, v.result_scroll) = (2, 0)),
        case(At::History, c('k'), |a| vec![Command::FocusRun { id: run(a, 0) }], |v| (v.result_cursor, v.result_scroll) = (0, 0)),
        case(At::History, k(Up), |a| vec![Command::FocusRun { id: run(a, 0) }], |v| (v.result_cursor, v.result_scroll) = (0, 0)),
        case(At::History, c('g'), |a| vec![Command::FocusRun { id: run(a, 0) }], |v| (v.result_cursor, v.result_scroll) = (0, 0)),
        case(At::History, k(Home), |a| vec![Command::FocusRun { id: run(a, 0) }], |v| (v.result_cursor, v.result_scroll) = (0, 0)),
        case(At::History, c('G'), |a| vec![Command::FocusRun { id: run(a, 2) }], |v| (v.result_cursor, v.result_scroll) = (2, 0)),
        case(At::History, k(End), |a| vec![Command::FocusRun { id: run(a, 2) }], |v| (v.result_cursor, v.result_scroll) = (2, 0)),
        // ---- history detail ----
        case(At::HistoryDetail, c('x'), nothing, |v| (v.failures_only, v.result_scroll) = (true, 0)),
        // The demo runs never wrote a report: a toast says so, nothing opens.
        case(At::HistoryDetail, c('o'), nothing, same),
        case(At::HistoryDetail, c('O'), nothing, same),
        case(At::HistoryDetail, c('h'), nothing, |v| v.history_focus = HistoryFocus::List),
        case(At::HistoryDetail, k(Left), nothing, |v| v.history_focus = HistoryFocus::List),
        case(At::HistoryDetail, c('j'), nothing, |v| v.result_scroll = 5),
        case(At::HistoryDetail, k(Down), nothing, |v| v.result_scroll = 5),
        case(At::HistoryDetail, c('k'), nothing, |v| v.result_scroll = 3),
        case(At::HistoryDetail, k(Up), nothing, |v| v.result_scroll = 3),
        case(At::HistoryDetail, k(PageDown), nothing, |v| v.result_scroll = 16),
        case(At::HistoryDetail, k(PageUp), nothing, |v| v.result_scroll = 0),
        // ---- monitor ----
        case(At::Monitor, k(Esc), nothing, |v| v.view = View::Explorer),
        case(At::MonitorRunning, k(Esc), nothing, |v| v.view = View::Explorer),
        case(At::MonitorFailures, k(Esc), nothing, |v| v.view = View::Explorer),
        case(At::Monitor, c('M'), nothing, |v| v.view = View::Explorer),
        // `q` closes the monitor; it does not quit.
        case(At::Monitor, c('q'), nothing, |v| v.view = View::Explorer),
        case(At::MonitorRunning, c('c'), |_| vec![Command::RequestCancel], same),
        case(At::MonitorFailures, c('F'), |_| vec![Command::ReviewFailed], |v| v.dialog_scroll = 0),
        case(At::Monitor, c('A'), |_| vec![Command::SetRerunFailed { attempts: 1 }], same),
        case(At::MonitorRunning, c('A'), |_| vec![Command::SetRerunFailed { attempts: 1 }], same),
        case(At::MonitorFailures, c('A'), |_| vec![Command::SetRerunFailed { attempts: 1 }], same),
        case(At::Monitor, c('?'), nothing, |v| (v.view, v.help_scroll) = (View::Help, 0)),
        case(At::MonitorRunning, c('?'), nothing, |v| (v.view, v.help_scroll) = (View::Help, 0)),
        case(At::MonitorFailures, c('?'), nothing, |v| (v.view, v.help_scroll) = (View::Help, 0)),
        case(At::MonitorRunning, ctrl(Char('c')), |_| vec![Command::Quit], same),
        // Workspace keys do nothing there.
        case(At::MonitorFailures, c('r'), |_| vec![Command::ReviewSelection], |v| v.dialog_scroll = 0),
        case(At::Monitor, c('r'), |_| vec![Command::ReviewSelection], |v| v.dialog_scroll = 0),
        case(At::Monitor, k(Tab), nothing, |v| v.monitor.0 = Some(Card::Map)),
        case(At::MonitorRunning, k(Tab), nothing, |v| v.monitor.0 = Some(Card::Map)),
        case(At::MonitorFailures, k(Tab), nothing, |v| v.monitor.0 = Some(Card::Map)),
        case(At::Monitor, k(BackTab), nothing, |v| v.monitor.0 = Some(Card::Pace)),
        case(At::Monitor, c('z'), nothing, |v| v.monitor = (Some(Card::Map), true, None)),
        case(At::MonitorRunning, c('z'), nothing, |v| v.monitor = (Some(Card::Map), true, None)),
        case(At::MonitorFailures, c('z'), nothing, |v| v.monitor = (Some(Card::Map), true, None)),
        // The failures take the keys first, the map when there are none.
        case(At::MonitorFailures, c('j'), nothing, |v| v.monitor = (Some(Card::Failures), false, Some("id1".into()))),
        case(At::MonitorRunning, c('j'), nothing, |v| v.monitor = (Some(Card::Map), false, Some("id0".into()))),
        case(At::Monitor, c('j'), nothing, |v| v.monitor = (Some(Card::Map), false, Some("id0".into()))),
        case(At::Monitor, k(Down), nothing, |v| v.monitor = (Some(Card::Map), false, Some("id0".into()))),
        case(At::Monitor, c('k'), nothing, |v| v.monitor = (Some(Card::Map), false, Some("id0".into()))),
        case(At::Monitor, k(Up), nothing, |v| v.monitor = (Some(Card::Map), false, Some("id0".into()))),
        case(At::Monitor, c('h'), nothing, |v| v.monitor = (Some(Card::Map), false, Some("id0".into()))),
        case(At::Monitor, k(Left), nothing, |v| v.monitor = (Some(Card::Map), false, Some("id0".into()))),
        case(At::Monitor, c('l'), nothing, |v| v.monitor = (Some(Card::Map), false, Some("id0".into()))),
        case(At::Monitor, k(Right), nothing, |v| v.monitor = (Some(Card::Map), false, Some("id0".into()))),
        case(At::Monitor, k(PageDown), nothing, |v| v.monitor = (Some(Card::Map), false, Some("id0".into()))),
        case(At::Monitor, k(PageUp), nothing, |v| v.monitor = (Some(Card::Map), false, Some("id0".into()))),
        case(At::Monitor, c('g'), nothing, |v| v.monitor = (Some(Card::Map), false, Some("id0".into()))),
        case(At::Monitor, k(Home), nothing, |v| v.monitor = (Some(Card::Map), false, Some("id0".into()))),
        case(At::Monitor, c('G'), nothing, |v| v.monitor = (Some(Card::Map), false, Some("id2".into()))),
        case(At::Monitor, k(End), nothing, |v| v.monitor = (Some(Card::Map), false, Some("id2".into()))),
        // Nothing is selected yet, so there is nothing to open.
        case(At::Monitor, k(Enter), nothing, same),
        case(At::Monitor, c('t'), nothing, same),
        // ---- environment picker ----
        case(At::Picker, k(Enter), |_| vec![Command::SelectRobotCommand], |v| v.picker = None),
        case(At::Picker, k(Down), nothing, same),
        case(At::Picker, ctrl(Char('n')), nothing, same),
        case(At::Picker, k(Up), nothing, same),
        case(At::Picker, ctrl(Char('p')), nothing, same),
        case(At::Picker, ctrl(Char('r')), |_| vec![Command::RefreshEnvironments], same),
        case(At::Picker, k(Esc), nothing, |v| v.picker = None),
        case(At::Picker, k(Backspace), nothing, same),
        // Typing filters: no key quits or moves.
        case(At::Picker, c('q'), nothing, |v| v.picker = Some(PickerView { query: "q".into(), cursor: 0 })),
        case(At::Picker, c('j'), nothing, |v| v.picker = Some(PickerView { query: "j".into(), cursor: 0 })),
        // ---- delete confirm ----
        case(At::Delete, c('y'), |_| vec![Command::ConfirmDelete], same),
        // Enter (a habit, the end of a paste) never deletes.
        case(At::Delete, k(Enter), nothing, same),
        case(At::Delete, c('n'), |_| vec![Command::DismissDelete], same),
        case(At::Delete, k(Esc), |_| vec![Command::DismissDelete], same),
        case(At::Delete, c('q'), nothing, same),
        case(At::Delete, c('j'), nothing, |v| v.dialog_scroll = 1),
        case(At::Delete, k(Down), nothing, |v| v.dialog_scroll = 1),
        case(At::Delete, c('k'), nothing, same),
        case(At::Delete, k(Up), nothing, same),
        case(At::Delete, k(PageDown), nothing, |v| v.dialog_scroll = 12),
        case(At::Delete, k(PageUp), nothing, same),
        // ---- review ----
        case(At::Review, k(Left), |_| vec![Command::CycleScope { forward: false }], |v| v.dialog_scroll = 0),
        case(At::Review, k(Right), |_| vec![Command::CycleScope { forward: true }], |v| v.dialog_scroll = 0),
        case(At::Review, c('h'), |_| vec![Command::CycleScope { forward: false }], |v| v.dialog_scroll = 0),
        case(At::Review, c('l'), |_| vec![Command::CycleScope { forward: true }], |v| v.dialog_scroll = 0),
        case(At::Review, k(Tab), |_| vec![Command::CycleScope { forward: true }], |v| v.dialog_scroll = 0),
        case(At::Review, c('s'), |_| vec![Command::CycleScope { forward: true }], |v| v.dialog_scroll = 0),
        case(At::Target, k(Left), nothing, same),
        case(At::Target, k(Right), nothing, same),
        case(At::Review, k(Enter), |_| vec![Command::ConfirmRun], same),
        case(At::Target, k(Enter), |_| vec![Command::ConfirmRun], same),
        case(At::Review, k(Esc), |_| vec![Command::CloseReview], same),
        case(At::Target, k(Esc), |_| vec![Command::CloseReview], same),
        case(At::Review, c('q'), |_| vec![Command::CloseReview], same),
        case(At::Review, k(Down), nothing, |v| v.dialog_scroll = 5),
        case(At::Review, c('k'), nothing, |v| v.dialog_scroll = 3),
        case(At::Target, k(Up), nothing, |v| v.dialog_scroll = 3),
        case(At::Target, c('j'), nothing, |v| v.dialog_scroll = 5),
        case(At::Review, k(PageDown), nothing, |v| v.dialog_scroll = 19),
        case(At::Review, k(PageUp), nothing, |v| v.dialog_scroll = 0),
        case(At::Review, ctrl(Char('c')), nothing, same),
        case(At::Review, c('A'), |_| vec![Command::SetRerunFailed { attempts: 1 }], same),
        // ---- stop dialog ----
        case(At::Cancel, k(Enter), |_| vec![Command::ConfirmCancel], same),
        case(At::Cancel, c('y'), |_| vec![Command::ConfirmCancel], same),
        case(At::Cancel, k(Esc), |_| vec![Command::DismissCancel], same),
        case(At::Cancel, c('n'), |_| vec![Command::DismissCancel], same),
        case(At::Cancel, c('q'), nothing, same),
        case(At::Cancel, c('c'), nothing, same),
        // ---- run environment ----
        case(At::Tree, c('E'), nothing, |v| v.overrides = Some(Seen::opened())),
        case(At::Source, c('E'), nothing, |v| v.overrides = Some(Seen::opened())),
        case(At::Overrides, k(Enter), nothing, |v| v.editing(Target::Setting("logTitle"), "Run log")),
        case(At::OverrideEnv, k(Enter), nothing, |v| v.editing(Target::Env("ROBOTRUN_KEYMAP_A".into()), "1")),
        case(At::Overrides, k(Tab), nothing, |v| v.ov().scope = OverrideScope::Persistent),
        case(At::Overrides, c('a'), nothing, |v| v.editing(Target::NewVariable, "")),
        case(At::OverrideEnv, c('a'), nothing, |v| v.editing(Target::NewEnv, "")),
        case(At::Overrides, c('u'), nothing, same),
        case(At::OverrideEnv, c('u'), |app| run_set(app, |l| {
            l.env.remove("ROBOTRUN_KEYMAP_A");
            l.unset_env.insert("ROBOTRUN_KEYMAP_A".into());
        }), same),
        case(At::Overrides, c('x'), |app| run_set(app, |l| l.log_title = None), same),
        case(At::OverrideEnv, c('x'), |app| run_set(app, |l| {
            l.env.remove("ROBOTRUN_KEYMAP_A");
        }), same),
        case(At::Overrides, c('/'), nothing, |v| v.editing(Target::Search, "")),
        case(At::Overrides, c('o'), nothing, |v| (v.ov().only_overridden, v.ov().cursor) = (false, 0)),
        case(At::Overrides, c('C'), |_| vec![Command::ResetOverrides { scope: Some(OverrideScope::Run) }], same),
        case(At::Overrides, c('X'), |_| vec![Command::ResetOverrides { scope: None }], same),
        case(At::Overrides, c('j'), nothing, |v| v.ov().cursor = 2),
        case(At::Overrides, k(Down), nothing, |v| v.ov().cursor = 2),
        case(At::Overrides, c('k'), nothing, |v| v.ov().cursor = 0),
        case(At::Overrides, k(Up), nothing, |v| v.ov().cursor = 0),
        case(At::Overrides, k(PageDown), nothing, |v| v.ov().cursor = 4),
        case(At::Overrides, k(PageUp), nothing, |v| v.ov().cursor = 0),
        case(At::Overrides, c('g'), nothing, |v| v.ov().cursor = 0),
        case(At::Overrides, k(Home), nothing, |v| v.ov().cursor = 0),
        case(At::Overrides, c('G'), nothing, |v| v.ov().cursor = 4),
        case(At::Overrides, k(End), nothing, |v| v.ov().cursor = 4),
        case(At::Overrides, c('?'), nothing, |v| (v.view, v.help_scroll) = (View::Help, 0)),
        case(At::Overrides, k(Esc), nothing, |v| v.overrides = None),
        case(At::Overrides, c('E'), nothing, |v| v.overrides = None),
        case(At::Overrides, c('q'), nothing, |v| v.overrides = None),
        case(At::Overrides, ctrl(Char('c')), |_| vec![Command::Quit], same),
        case(At::OverrideEnv, k(Tab), nothing, |v| v.ov().scope = OverrideScope::Persistent),
        case(At::OverrideEnv, k(Esc), nothing, |v| v.overrides = None),
        case(At::OverrideEnv, c('/'), nothing, |v| v.editing(Target::Search, "")),
        case(At::OverrideEnv, c('o'), nothing, |v| (v.ov().only_overridden, v.ov().cursor) = (false, 0)),
        case(At::OverrideEnv, c('j'), nothing, |v| v.ov().cursor = 4),
        case(At::OverrideEnv, c('C'), |_| vec![Command::ResetOverrides { scope: Some(OverrideScope::Run) }], same),
        case(At::OverrideEnv, c('?'), nothing, |v| (v.view, v.help_scroll) = (View::Help, 0)),
        // Keys of other contexts do nothing here.
        case(At::Overrides, c('r'), nothing, same),
        case(At::Overrides, c(' '), nothing, same),
        // ---- run environment text ----
        case(At::OverrideInput, c('!'), nothing, |v| v.editing(Target::Setting("logTitle"), "Run log!")),
        case(At::OverrideInput, c('q'), nothing, |v| v.editing(Target::Setting("logTitle"), "Run logq")),
        case(At::OverrideInput, k(Backspace), nothing, |v| v.editing(Target::Setting("logTitle"), "Run lo")),
        case(At::OverrideInput, k(Esc), nothing, |v| v.ov().input = None),
        // Unchanged: nothing to send.
        case(At::OverrideInput, k(Enter), nothing, |v| v.ov().input = None),
        // ---- runs in progress ----
        case(At::HistoryLive, c('a'), nothing, |v| v.attach = Some(0)),
        case(At::History, c('a'), nothing, same),
        case(At::Attach, k(Enter), |app| vec![Command::AttachRun { id: app.session.live_runs()[0].id.clone() }], |v| v.attach = None),
        case(At::Attach, c('j'), nothing, |v| v.attach = Some(0)),
        case(At::Attach, k(Down), nothing, |v| v.attach = Some(0)),
        case(At::Attach, ctrl(Char('n')), nothing, |v| v.attach = Some(0)),
        case(At::Attach, c('k'), nothing, |v| v.attach = Some(0)),
        case(At::Attach, k(Up), nothing, |v| v.attach = Some(0)),
        case(At::Attach, ctrl(Char('p')), nothing, |v| v.attach = Some(0)),
        case(At::Attach, k(Esc), nothing, |v| v.attach = None),
        case(At::Attach, c('q'), nothing, |v| v.attach = None),
        // Only a quit leaves the run going.
        case(At::Cancel, c('l'), nothing, same),
        case(At::QuitPrompt, c('l'), |_| vec![Command::QuitLeavingRun], same),
        case(At::QuitPrompt, k(Enter), |_| vec![Command::ConfirmCancel], same),
        case(At::QuitPrompt, k(Esc), |_| vec![Command::DismissCancel], same),
        // ---- filters ----
        case(At::Filters, c('f'), |_| vec![Command::CancelFilterEdit], |v| v.view = View::Explorer),
        case(At::Filters, c('/'), nothing, |v| v.input = Some(FilterField::Search)),
        case(At::Filters, c('s'), nothing, |v| v.input = Some(FilterField::Suite)),
        case(At::Filters, c('d'), nothing, |v| v.input = Some(FilterField::Directory)),
        case(At::Filters, c('e'), nothing, |v| v.input = Some(FilterField::Expression)),
        case(At::Filters, c('j'), nothing, |v| v.tag_cursor = 1),
        case(At::Filters, k(Down), nothing, |v| v.tag_cursor = 1),
        case(At::Filters, c('k'), nothing, same),
        case(At::Filters, k(Up), nothing, same),
        case(At::Filters, c(' '), |_| vec![Command::AddTag { tag: "regression".into() }], same),
        case(At::Filters, c('&'), |_| vec![Command::AppendOperator(Operator::And)], same),
        case(At::Filters, c('|'), |_| vec![Command::AppendOperator(Operator::Or)], same),
        case(At::Filters, c('!'), |_| vec![Command::AppendOperator(Operator::Not)], same),
        case(At::Filters, c('('), |_| vec![Command::AppendOperator(Operator::Open)], same),
        case(At::Filters, c(')'), |_| vec![Command::AppendOperator(Operator::Close)], same),
        case(At::Filters, k(Backspace), |_| vec![Command::RemoveLastTerm], same),
        case(At::Filters, c('u'), |_| vec![Command::ClearFilter], same),
        case(At::Filters, k(Tab), nothing, |v| v.input = Some(FilterField::Search)),
        case(At::Filters, k(BackTab), nothing, |v| v.input = Some(FilterField::Search)),
        case(At::Filters, k(Enter), |_| vec![Command::ApplyFilterEdit], |v| v.view = View::Explorer),
        case(At::Filters, k(Esc), |_| vec![Command::CancelFilterEdit], |v| v.view = View::Explorer),
        case(At::Filters, c('q'), |_| vec![Command::CancelFilterEdit], |v| v.view = View::Explorer),
        case(At::Filters, ctrl(Char('c')), |_| vec![Command::Quit], same),
        // ---- filter text ----
        case(At::FilterInput, k(Tab), nothing, |v| v.input = None),
        case(At::FilterInput, k(Enter), nothing, |v| v.input = None),
        case(At::SearchInput, k(Enter), nothing, |v| v.input = None),
        case(At::FilterInput, ctrl(Enter), |_| vec![Command::ApplyFilterEdit], |v| (v.view, v.input) = (View::Explorer, None)),
        case(At::SearchInput, ctrl(Enter), nothing, |v| v.input = None),
        case(At::SearchInput, k(Tab), nothing, same),
        case(At::FilterInput, k(Esc), nothing, |v| v.input = None),
        case(At::SearchInput, k(Esc), nothing, |v| v.input = None),
        case(At::FilterInput, c('q'), |_| vec![Command::SetFilterField { field: FilterField::Expression, value: "smokeq".into() }], same),
        case(At::FilterInput, k(Backspace), |_| vec![Command::SetFilterField { field: FilterField::Expression, value: "smok".into() }], same),
        case(At::SearchInput, c('j'), |_| vec![Command::SetFilterField { field: FilterField::Search, value: "Tej".into() }], same),
        case(At::SearchInput, ctrl(Char('c')), nothing, same),
        case(At::FilterInput, ctrl(Char('u')), |_| vec![Command::SetFilterField { field: FilterField::Expression, value: String::new() }], same),
        case(At::SearchInput, ctrl(Char('u')), |_| vec![Command::SetFilterField { field: FilterField::Search, value: String::new() }], same),
        // ---- help ----
        case(At::Help, c('?'), nothing, |v| v.view = View::Explorer),
        case(At::Help, k(Esc), nothing, |v| v.view = View::Explorer),
        case(At::Help, c('q'), nothing, |v| v.view = View::Explorer),
        case(At::Help, k(Down), nothing, |v| v.help_scroll = 4),
        case(At::Help, c('j'), nothing, |v| v.help_scroll = 4),
        case(At::Help, c('k'), nothing, |v| v.help_scroll = 2),
        case(At::Help, k(Up), nothing, |v| v.help_scroll = 2),
        case(At::Help, k(PageDown), nothing, |v| v.help_scroll = 15),
        case(At::Help, k(PageUp), nothing, |v| v.help_scroll = 0),
        case(At::Help, c('g'), nothing, |v| v.help_scroll = 0),
        case(At::Help, k(Home), nothing, |v| v.help_scroll = 0),
        case(At::Help, c('G'), nothing, |v| v.help_scroll = usize::from(u16::MAX)),
        case(At::Help, k(End), nothing, |v| v.help_scroll = usize::from(u16::MAX)),
        case(At::Help, ctrl(Char('c')), |_| vec![Command::Quit], same),
    ]
}

#[test]
fn every_shortcut_sends_its_commands_and_changes_only_its_view_state() {
    for case in cases() {
        let (_directory, mut app) = context(case.at);
        let before = Viewed::of(&app);
        let expected = (case.sends)(&app);
        let what = format!("{:?} {:?} {:?}", case.at, case.key.code, case.key.modifiers);
        assert_eq!(app.map_key(case.key), expected, "{what}");
        let mut view = before;
        (case.view)(&mut view);
        // A mark toggles the cursor's run.
        if case.at == At::History && case.key == c(' ') {
            view.marks = vec![run(&app, 1)];
        }
        assert_eq!(Viewed::of(&app), view, "{what}");
    }
}

/// Every (binding, key) a case reaches, and the bindings each context's cases reach.
type Reached = BTreeSet<(usize, usize)>;
fn coverage() -> (Reached, Reached) {
    let index = |binding: &Binding| {
        BINDINGS
            .iter()
            .position(|b| std::ptr::eq(b, binding))
            .unwrap()
    };
    let mut keys = BTreeSet::new();
    let mut contexts = BTreeSet::new();
    for case in cases() {
        let (_directory, app) = context(case.at);
        let Some(binding) = keymap::resolve(&app.contexts(), &case.key) else {
            continue;
        };
        let at = ALL.iter().position(|at| *at == case.at).unwrap();
        contexts.insert((at, index(binding)));
        for (key, k) in binding.keys.iter().enumerate() {
            if k.matches(&case.key) {
                keys.insert((index(binding), key));
            }
        }
    }
    (keys, contexts)
}

#[test]
fn every_key_in_the_help_screen_has_a_case() {
    // The keymap table lists every binding's keys; each key needs a case.
    let rows: usize = super::keymap::help()
        .iter()
        .map(|(_, rows)| rows.len())
        .sum();
    assert!(rows > 60, "{rows}");
    let (covered, _) = coverage();
    let mut missing = vec![];
    for (at, binding) in BINDINGS.iter().enumerate() {
        for (key, k) in binding.keys.iter().enumerate() {
            if !covered.contains(&(at, key)) {
                missing.push(format!("{:?} {}", binding.context, k.label()));
            }
        }
    }
    assert!(missing.is_empty(), "help keys without a case: {missing:?}");
    // The generated table lists exactly the bindings.
    let listed: usize = (super::keymap::help().iter())
        .flat_map(|(_, rows)| rows.iter())
        .map(|(keys, _)| keys.split(' ').filter(|key| !key.is_empty()).count())
        .sum();
    let keys: usize = BINDINGS.iter().map(|binding| binding.keys.len()).sum();
    assert!(listed >= keys, "{listed} < {keys}");
    assert!(BINDINGS.iter().all(|b| {
        b.keys
            .iter()
            .all(|k| *k == Key::AnyChar || !k.label().is_empty())
    }));
}

#[test]
fn every_key_in_each_shortcut_bar_has_a_case_in_that_context() {
    let (_, reached) = coverage();
    let mut missing = vec![];
    // `Group` shows the same bar as `Tree`, `HistoryLive` History's and `a`.
    for (at, place) in ALL
        .into_iter()
        .enumerate()
        .filter(|(_, at)| !matches!(at, At::Group | At::HistoryLive))
    {
        let (_directory, app) = context(place);
        for binding in keymap::footer(&app) {
            let index = BINDINGS
                .iter()
                .position(|b| std::ptr::eq(b, binding))
                .unwrap();
            if !reached.contains(&(at, index)) {
                missing.push(format!(
                    "{} ({place:?}) shows {:?}",
                    app.mode(),
                    binding.hint()
                ));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "footer keys without a case: {missing:#?}"
    );
}
