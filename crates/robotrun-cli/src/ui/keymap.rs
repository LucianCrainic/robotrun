//! The keymap (ADR 0002 §6) as one declarative table. `App::map_key`
//! resolves a key through it to an `Action`; the footer and the help screen
//! are generated from it, so a key cannot be documented without existing or
//! exist without being documented.
use crate::app::{App, Pane};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use robotrun_core::{
    execution::{PlanKind, results::Status},
    protocol::{FilterField, Operator},
};

/// Where a key is read. A state activates one or more contexts, most
/// specific first (`App::contexts`); the first binding that matches wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Context {
    /// No modal and no text field: every pane.
    Global,
    Explorer,
    Source,
    Output,
    HistoryList,
    HistoryDetail,
    /// Monitor mode, full screen.
    Monitor,
    Picker,
    DeleteConfirm,
    Review,
    Cancel,
    Filters,
    /// A filter field (the popup's or the explorer's search) in edit.
    FilterInput,
    Help,
    /// The run environment editor (`E`).
    Overrides,
    /// A text field of the run environment editor in edit.
    OverrideInput,
    /// The list of other runs in progress (`a` in History).
    Attach,
}
impl Context {
    /// Help-screen order.
    pub const ALL: [Context; 17] = [
        Context::Global,
        Context::Explorer,
        Context::Source,
        Context::Output,
        Context::HistoryList,
        Context::HistoryDetail,
        Context::Monitor,
        Context::Picker,
        Context::DeleteConfirm,
        Context::Review,
        Context::Cancel,
        Context::Filters,
        Context::FilterInput,
        Context::Overrides,
        Context::OverrideInput,
        Context::Attach,
        Context::Help,
    ];
    /// The help screen's group title.
    pub fn title(self) -> &'static str {
        match self {
            Context::Global => "Anywhere",
            Context::Explorer => "Explorer",
            Context::Source => "Source",
            Context::Output => "Output",
            Context::HistoryList => "History list",
            Context::HistoryDetail => "History detail",
            Context::Monitor => "Monitor",
            Context::Picker => "Environment picker",
            Context::DeleteConfirm => "Delete confirm",
            Context::Review => "Review",
            Context::Cancel => "Stop dialog",
            Context::Filters => "Filters",
            Context::FilterInput => "Filter text",
            Context::Help => "Help",
            Context::Overrides => "Run environment",
            Context::OverrideInput => "Run environment text",
            Context::Attach => "Runs in progress",
        }
    }
}

/// One key chord. Characters ignore Shift (it is part of the character);
/// Ctrl and Alt must match exactly. (AltGr reaches a macOS or Linux terminal
/// as the character it produces, without modifiers.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Code(KeyCode),
    CtrlCode(KeyCode),
    /// Any printable character without Ctrl or Alt (text input).
    AnyChar,
}
impl Key {
    pub fn matches(self, event: &KeyEvent) -> bool {
        let ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
        let alt = event.modifiers.contains(KeyModifiers::ALT);
        match self {
            Key::Char(c) => !ctrl && !alt && event.code == KeyCode::Char(c),
            Key::Ctrl(c) => {
                ctrl && !alt && matches!(event.code, KeyCode::Char(x) if x.eq_ignore_ascii_case(&c))
            }
            Key::Code(code) => !ctrl && !alt && event.code == code,
            Key::CtrlCode(code) => ctrl && !alt && event.code == code,
            Key::AnyChar => !ctrl && !alt && matches!(event.code, KeyCode::Char(_)),
        }
    }
    /// A key event that matches this key (tests and examples).
    pub fn event(self) -> KeyEvent {
        match self {
            Key::Char(c) => KeyEvent::from(KeyCode::Char(c)),
            Key::Ctrl(c) => KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL),
            Key::Code(code) => KeyEvent::from(code),
            Key::CtrlCode(code) => KeyEvent::new(code, KeyModifiers::CONTROL),
            Key::AnyChar => KeyEvent::from(KeyCode::Char('x')),
        }
    }
    /// How the help screen and footer print the key.
    pub fn label(self) -> String {
        fn code(code: KeyCode) -> String {
            match code {
                KeyCode::Enter => "Enter".into(),
                KeyCode::Esc => "Esc".into(),
                KeyCode::Tab => "Tab".into(),
                KeyCode::BackTab => "Shift+Tab".into(),
                KeyCode::Backspace => "Backspace".into(),
                KeyCode::Up => "↑".into(),
                KeyCode::Down => "↓".into(),
                KeyCode::Left => "←".into(),
                KeyCode::Right => "→".into(),
                KeyCode::PageUp => "PgUp".into(),
                KeyCode::PageDown => "PgDn".into(),
                KeyCode::Home => "Home".into(),
                KeyCode::End => "End".into(),
                KeyCode::Char(' ') => "Space".into(),
                KeyCode::Char(c) => c.to_string(),
                other => format!("{other:?}"),
            }
        }
        match self {
            Key::Char(c) => code(KeyCode::Char(c)),
            Key::Ctrl(c) => format!("Ctrl+{}", c.to_ascii_uppercase()),
            Key::Code(c) => code(c),
            Key::CtrlCode(c) => format!("Ctrl+{}", code(c)),
            Key::AnyChar => "type".into(),
        }
    }
}

/// What a binding does; `App::perform` interprets it in its context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    // ---- anywhere ----
    Quit,
    OpenHelp,
    ShowPane(Pane),
    PrevTab,
    NextTab,
    FocusHistory,
    OpenPicker,
    ResetResults,
    Zoom,
    CycleLayout,
    Shrink,
    Grow,
    ToggleFocus,
    FocusExplorer,
    OpenFilters,
    Search,
    ReviewSelection,
    RunCursor,
    RerunFailed,
    Refresh,
    Cancel,
    /// `y`: put a name or path on the clipboard (OSC 52).
    Copy,
    /// `M`: monitor mode.
    OpenMonitor,
    /// The run environment editor.
    OpenOverrides,
    /// `A`: how many times failures are rerun automatically.
    CycleRerun,
    // ---- movement, read by the context ----
    Down,
    Up,
    PageDown,
    PageUp,
    Top,
    Bottom,
    // ---- explorer ----
    CollapseOrParent,
    Expand,
    Activate,
    CollapseAll,
    ExpandAll,
    ToggleSelection,
    SelectAll,
    ClearSelection,
    CycleScope,
    // ---- source ----
    OpenResult,
    CopyMessage,
    // ---- output ----
    RerunLast,
    // ---- history list ----
    ViewRun,
    Mark,
    Merge,
    Pin,
    Delete,
    ShowDetail,
    // ---- history detail ----
    FailuresOnly,
    OpenReport,
    OpenLog,
    ShowList,
    // ---- picker ----
    PickerType,
    PickerErase,
    PickerSelect,
    PickerRescan,
    PickerClose,
    // ---- delete confirm ----
    ConfirmDelete,
    KeepRuns,
    // ---- review ----
    ConfirmRun,
    CloseReview,
    ScopeBack,
    ScopeForward,
    // ---- stop dialog ----
    StopRun,
    KeepRunning,
    /// Quit, and the run goes on (ADR 0003 D6).
    LeaveRunning,
    // ---- run environment ----
    CloseOverrides,
    /// Switch between the next-run and every-run layers.
    OverridesScope,
    OverridesOnlyChanged,
    OverridesAdd,
    OverridesEdit,
    OverridesUnset,
    /// Remove the row's override from the layer.
    OverridesReset,
    /// Remove every override of the layer.
    OverridesClear,
    /// Remove every override of both layers.
    OverridesRestore,
    InputType,
    InputErase,
    InputApply,
    InputCancel,
    // ---- runs in progress ----
    OpenAttach,
    AttachRun,
    CloseAttach,
    // ---- filters ----
    CancelFilters,
    ApplyFilters,
    AddTag,
    EditField(FilterField),
    NextField,
    Operator(Operator),
    RemoveTerm,
    ClearFilters,
    // ---- filter text ----
    ApplyFromField,
    FinishField,
    Erase,
    ClearField,
    Type,
    // ---- help ----
    CloseHelp,
    // ---- monitor ----
    CloseMonitor,
    NextCard,
    PrevCard,
    Left,
    Right,
}

/// When a binding is worth a footer slot (it always works when its keys match).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Always,
    /// A run is active.
    Running,
    /// No run is active.
    Idle,
    /// The viewed run has failures.
    Failures,
    /// The viewed run has failures and History is not in front.
    FailuresElsewhere,
    /// The explorer has focus.
    ExplorerFocused,
    /// The detail pane has focus.
    DetailFocused,
    /// The filter popup is open (not the explorer's search).
    FilterPopup,
    /// The open review can start.
    Runnable,
    /// The open review merges earlier runs (`PlanKind::Merge`).
    Merging,
    /// The open review has a scope to change (not a fixed target).
    Scoped,
    /// The stop dialog was opened by quitting.
    Quitting,
    /// Other runs of the project are in progress.
    LiveRuns,
    /// The editor's cursor is on an environment variable.
    EnvRow,
    /// The editor's text field filters the variables.
    Searching,
    /// The monitor has a test selected.
    MonitorTest,
    /// A card of the monitor fills the screen.
    MonitorZoomed,
}
impl When {
    pub fn holds(self, app: &App) -> bool {
        let session = &app.session;
        match self {
            When::Always => true,
            When::Running => session.run().active(),
            When::Idle => !session.run().active(),
            When::Failures => {
                !session.run().active()
                    && (0..session.project().tests.len())
                        .any(|test| session.status_of(test) == Some(Status::Fail))
            }
            When::FailuresElsewhere => {
                !(app.detail_focus && app.pane == Pane::History) && When::Failures.holds(app)
            }
            When::FilterPopup => app.view == crate::app::View::Filters,
            When::ExplorerFocused => !app.detail_focus,
            When::DetailFocused => app.detail_focus,
            When::Runnable => session.review().is_some_and(|review| review.plan.is_ok()),
            When::Merging => session.review().is_some_and(|review| {
                matches!(&review.plan, Ok(plan) if matches!(plan.kind, PlanKind::Merge { .. }))
            }),
            When::Scoped => session
                .review()
                .is_some_and(|review| review.target.is_none()),
            When::Quitting => session.cancel_prompt().is_some_and(|prompt| prompt.quit),
            When::LiveRuns => !session.live_runs().is_empty(),
            When::EnvRow => (app.overrides.as_ref()).is_some_and(|view| {
                matches!(
                    app.override_rows().get(view.cursor),
                    Some(crate::app::overrides::Row::Env(_))
                )
            }),
            When::MonitorTest => app.monitor.selected.is_some(),
            When::MonitorZoomed => app.monitor.zoomed,
            When::Searching => (app.overrides.as_ref())
                .and_then(|view| view.input.as_ref())
                .is_some_and(|input| input.target == crate::app::overrides::Target::Search),
        }
    }
}

/// One row of ADR 0002 §6.
#[derive(Debug)]
pub struct Binding {
    pub context: Context,
    pub keys: &'static [Key],
    pub action: Action,
    pub label: &'static str,
    /// Footer priority: 1 is the first to get a slot; 0 never shows.
    pub footer: u8,
    /// The footer's key text when it differs from the keys (e.g. `j/k`).
    pub hint: &'static str,
    pub when: When,
    /// Another label while a condition holds: the same key does what the
    /// state makes of it (`Enter merge` for a merge review).
    pub relabel: Option<(When, &'static str)>,
}
impl Binding {
    /// The footer's label for `app`'s state.
    pub fn label_for(&self, app: &App) -> &'static str {
        match self.relabel {
            Some((when, label)) if when.holds(app) => label,
            _ => self.label,
        }
    }
    /// The help screen's label: every label the binding can show.
    pub fn help_label(&self) -> String {
        match self.relabel {
            Some((_, label)) => format!("{} / {label}", self.label),
            None => self.label.to_owned(),
        }
    }
    /// The same binding labelled `label` while `when` holds.
    const fn or(mut self, when: When, label: &'static str) -> Self {
        self.relabel = Some((when, label));
        self
    }
    /// The keys as the help screen prints them.
    pub fn keys_label(&self) -> String {
        let labels: Vec<String> = self.keys.iter().map(|key| key.label()).collect();
        labels.join(" ")
    }
    /// The key text of the footer.
    pub fn hint(&self) -> String {
        if self.hint.is_empty() {
            self.keys.first().map(|key| key.label()).unwrap_or_default()
        } else {
            self.hint.to_owned()
        }
    }
}

use Action as A;
use Context as C;
use Key::{AnyChar, Char as Ch, Code, Ctrl, CtrlCode};
use KeyCode::{
    BackTab, Backspace, Down, End, Enter, Esc, Home, Left, PageDown, PageUp, Right, Tab, Up,
};

const fn b(
    context: Context,
    keys: &'static [Key],
    action: Action,
    label: &'static str,
    footer: u8,
) -> Binding {
    Binding {
        context,
        keys,
        action,
        label,
        footer,
        hint: "",
        when: When::Always,
        relabel: None,
    }
}
const fn f(
    context: Context,
    keys: &'static [Key],
    action: Action,
    label: &'static str,
    footer: u8,
    hint: &'static str,
    when: When,
) -> Binding {
    Binding {
        context,
        keys,
        action,
        label,
        footer,
        hint,
        when,
        relabel: None,
    }
}

/// Every key of the TUI. Within a context, earlier rows win.
pub static BINDINGS: &[Binding] = &[
    // ---- anywhere (no modal, no text field) ----
    f(
        C::Global,
        &[Ch('c')],
        A::Cancel,
        "cancel run",
        1,
        "",
        When::Running,
    ),
    f(
        C::Global,
        &[Ch('F')],
        A::RerunFailed,
        "rerun failed",
        2,
        "",
        When::Failures,
    ),
    f(
        C::Global,
        &[Ch('H')],
        A::FocusHistory,
        "history",
        3,
        "",
        When::FailuresElsewhere,
    ),
    f(
        C::Global,
        &[Ch('t')],
        A::RunCursor,
        "run",
        5,
        "",
        When::ExplorerFocused,
    ),
    f(
        C::Global,
        &[Ch('r')],
        A::ReviewSelection,
        "review",
        6,
        "",
        When::ExplorerFocused,
    ),
    f(
        C::Global,
        &[Ch('f')],
        A::OpenFilters,
        "filter",
        7,
        "",
        When::ExplorerFocused,
    ),
    f(
        C::Global,
        &[Ch('/')],
        A::Search,
        "search",
        8,
        "",
        When::ExplorerFocused,
    ),
    f(
        C::Global,
        &[Ch('e')],
        A::OpenPicker,
        "env",
        9,
        "",
        When::ExplorerFocused,
    ),
    f(
        C::Global,
        &[Code(Tab)],
        A::ToggleFocus,
        "switch pane",
        10,
        "",
        When::DetailFocused,
    ),
    b(
        C::Global,
        &[Code(Esc)],
        A::FocusExplorer,
        "focus explorer",
        0,
    ),
    f(
        C::Global,
        &[Ch('?')],
        A::OpenHelp,
        "help",
        2,
        "",
        When::Always,
    ),
    f(
        C::Global,
        &[Ch('q'), Ctrl('c')],
        A::Quit,
        "quit",
        30,
        "q",
        When::Always,
    ),
    b(
        C::Global,
        &[Ch('1')],
        A::ShowPane(Pane::Source),
        "Source",
        0,
    ),
    b(
        C::Global,
        &[Ch('2')],
        A::ShowPane(Pane::Output),
        "Output",
        0,
    ),
    b(
        C::Global,
        &[Ch('3'), Ch('4')],
        A::ShowPane(Pane::History),
        "History",
        0,
    ),
    f(
        C::Global,
        &[Ch('[')],
        A::PrevTab,
        "previous tab",
        0,
        "",
        When::Always,
    ),
    f(
        C::Global,
        &[Ch(']')],
        A::NextTab,
        "next tab",
        0,
        "",
        When::Always,
    ),
    b(
        C::Global,
        &[Ch('X')],
        A::ResetResults,
        "reset results (deletes nothing)",
        0,
    ),
    b(
        C::Global,
        &[Ch('z')],
        A::Zoom,
        "zoom the focused pane / restore",
        0,
    ),
    b(C::Global, &[Ch('\\')], A::CycleLayout, "cycle layout", 0),
    b(C::Global, &[Ch('<')], A::Shrink, "explorer 5% smaller", 0),
    b(C::Global, &[Ch('>')], A::Grow, "explorer 5% larger", 0),
    b(
        C::Global,
        &[Ch('R')],
        A::Refresh,
        "refresh project and history",
        0,
    ),
    b(
        C::Global,
        &[Ch('y')],
        A::Copy,
        "copy test name / run directory",
        0,
    ),
    f(
        C::Global,
        &[Ch('M')],
        A::OpenMonitor,
        "monitor",
        4,
        "",
        When::Running,
    ),
    f(
        C::Global,
        &[Ch('E')],
        A::OpenOverrides,
        "run env",
        11,
        "",
        When::ExplorerFocused,
    ),
    b(
        C::Global,
        &[Ch('A')],
        A::CycleRerun,
        "rerun failures automatically: off · 1 · 2 · 3 times",
        0,
    ),
    // ---- explorer ----
    f(
        C::Explorer,
        &[Ch(' ')],
        A::ToggleSelection,
        "select",
        4,
        "",
        When::Always,
    ),
    b(C::Explorer, &[Ch('j'), Code(Down)], A::Down, "move", 0),
    b(C::Explorer, &[Ch('k'), Code(Up)], A::Up, "move", 0),
    b(C::Explorer, &[Code(PageDown)], A::PageDown, "page", 0),
    b(C::Explorer, &[Code(PageUp)], A::PageUp, "page", 0),
    b(C::Explorer, &[Ch('g'), Code(Home)], A::Top, "first", 0),
    b(C::Explorer, &[Ch('G'), Code(End)], A::Bottom, "last", 0),
    b(
        C::Explorer,
        &[Ch('h'), Code(Left)],
        A::CollapseOrParent,
        "collapse / parent",
        0,
    ),
    b(C::Explorer, &[Ch('l'), Code(Right)], A::Expand, "expand", 0),
    b(
        C::Explorer,
        &[Code(Enter)],
        A::Activate,
        "test → Source, group → toggle",
        0,
    ),
    b(C::Explorer, &[Ch('-')], A::CollapseAll, "collapse all", 0),
    b(
        C::Explorer,
        &[Ch('+'), Ch('=')],
        A::ExpandAll,
        "expand all",
        0,
    ),
    b(
        C::Explorer,
        &[Ch('a')],
        A::SelectAll,
        "select all matching",
        0,
    ),
    b(
        C::Explorer,
        &[Ch('u')],
        A::ClearSelection,
        "clear selection",
        0,
    ),
    b(C::Explorer, &[Ch('s')], A::CycleScope, "cycle run scope", 0),
    // ---- source ----
    f(
        C::Source,
        &[Ch('j'), Code(Down)],
        A::Down,
        "scroll",
        4,
        "j/k",
        When::Always,
    ),
    b(C::Source, &[Ch('k'), Code(Up)], A::Up, "scroll", 0),
    b(C::Source, &[Code(PageDown)], A::PageDown, "page", 0),
    b(C::Source, &[Code(PageUp)], A::PageUp, "page", 0),
    b(C::Source, &[Ch('g'), Code(Home)], A::Top, "top", 0),
    b(C::Source, &[Ch('G'), Code(End)], A::Bottom, "bottom", 0),
    f(
        C::Source,
        &[Code(Enter)],
        A::OpenResult,
        "history",
        5,
        "",
        When::Always,
    ),
    b(
        C::Source,
        &[Ch('Y')],
        A::CopyMessage,
        "copy the result message",
        0,
    ),
    // ---- output ----
    f(
        C::Output,
        &[Ch('r')],
        A::RerunLast,
        "rerun",
        3,
        "",
        When::Idle,
    ),
    f(
        C::Output,
        &[Ch('j'), Code(Down)],
        A::Down,
        "scroll",
        4,
        "j/k",
        When::Always,
    ),
    b(C::Output, &[Ch('k'), Code(Up)], A::Up, "scroll", 0),
    b(C::Output, &[Code(PageDown)], A::PageDown, "page", 0),
    b(C::Output, &[Code(PageUp)], A::PageUp, "page", 0),
    b(C::Output, &[Ch('g'), Code(Home)], A::Top, "oldest", 0),
    f(
        C::Output,
        &[Ch('G'), Code(End)],
        A::Bottom,
        "follow",
        5,
        "G",
        When::Always,
    ),
    // ---- history list ----
    f(
        C::HistoryList,
        &[Code(Enter)],
        A::ViewRun,
        "view",
        3,
        "",
        When::Always,
    ),
    f(
        C::HistoryList,
        &[Ch(' ')],
        A::Mark,
        "mark",
        4,
        "",
        When::Always,
    ),
    f(
        C::HistoryList,
        &[Ch('m')],
        A::Merge,
        "merge",
        5,
        "",
        When::Always,
    ),
    f(
        C::HistoryList,
        &[Ch('p')],
        A::Pin,
        "pin",
        6,
        "",
        When::Always,
    ),
    f(
        C::HistoryList,
        &[Ch('d')],
        A::Delete,
        "delete",
        7,
        "",
        When::Always,
    ),
    f(
        C::HistoryList,
        &[Ch('l'), Code(Right)],
        A::ShowDetail,
        "detail",
        8,
        "l",
        When::Always,
    ),
    f(
        C::HistoryList,
        &[Ch('a')],
        A::OpenAttach,
        "attach",
        2,
        "",
        When::LiveRuns,
    ),
    b(C::HistoryList, &[Ch('j'), Code(Down)], A::Down, "move", 0),
    b(C::HistoryList, &[Ch('k'), Code(Up)], A::Up, "move", 0),
    b(C::HistoryList, &[Ch('g'), Code(Home)], A::Top, "newest", 0),
    b(
        C::HistoryList,
        &[Ch('G'), Code(End)],
        A::Bottom,
        "oldest",
        0,
    ),
    // ---- history detail ----
    f(
        C::HistoryDetail,
        &[Ch('x')],
        A::FailuresOnly,
        "failures",
        3,
        "",
        When::Always,
    ),
    f(
        C::HistoryDetail,
        &[Ch('o')],
        A::OpenReport,
        "report",
        4,
        "",
        When::Always,
    ),
    f(
        C::HistoryDetail,
        &[Ch('O')],
        A::OpenLog,
        "log",
        5,
        "",
        When::Always,
    ),
    f(
        C::HistoryDetail,
        &[Ch('h'), Code(Left)],
        A::ShowList,
        "list",
        6,
        "h",
        When::Always,
    ),
    f(
        C::HistoryDetail,
        &[Ch('j'), Code(Down)],
        A::Down,
        "scroll",
        7,
        "j/k",
        When::Always,
    ),
    b(C::HistoryDetail, &[Ch('k'), Code(Up)], A::Up, "scroll", 0),
    b(C::HistoryDetail, &[Code(PageDown)], A::PageDown, "page", 0),
    b(C::HistoryDetail, &[Code(PageUp)], A::PageUp, "page", 0),
    // ---- monitor ----
    f(
        C::Monitor,
        &[Code(Esc), Ch('M'), Ch('q')],
        A::CloseMonitor,
        "close",
        1,
        "Esc",
        When::Always,
    )
    .or(When::MonitorZoomed, "back"),
    f(
        C::Monitor,
        &[Ch('c')],
        A::Cancel,
        "cancel run",
        2,
        "",
        When::Running,
    ),
    f(
        C::Monitor,
        &[Ch('F')],
        A::RerunFailed,
        "rerun failed",
        3,
        "",
        When::Failures,
    ),
    f(
        C::Monitor,
        &[Ch('r')],
        A::ReviewSelection,
        "run",
        4,
        "",
        When::Idle,
    ),
    f(
        C::Monitor,
        &[Code(Enter)],
        A::Activate,
        "open test",
        5,
        "",
        When::MonitorTest,
    ),
    f(
        C::Monitor,
        &[Code(Tab)],
        A::NextCard,
        "next card",
        6,
        "",
        When::Always,
    ),
    f(
        C::Monitor,
        &[Ch('j'), Code(Down)],
        A::Down,
        "select",
        7,
        "j/k",
        When::Always,
    ),
    f(C::Monitor, &[Ch('z')], A::Zoom, "zoom", 8, "", When::Always)
        .or(When::MonitorZoomed, "all cards"),
    f(
        C::Monitor,
        &[Ch('A')],
        A::CycleRerun,
        "auto-rerun",
        9,
        "",
        When::Always,
    ),
    f(
        C::Monitor,
        &[Ch('?')],
        A::OpenHelp,
        "help",
        10,
        "",
        When::Always,
    ),
    b(
        C::Monitor,
        &[Code(BackTab)],
        A::PrevCard,
        "previous card",
        0,
    ),
    b(C::Monitor, &[Ch('k'), Code(Up)], A::Up, "select", 0),
    b(C::Monitor, &[Ch('h'), Code(Left)], A::Left, "select", 0),
    b(C::Monitor, &[Ch('l'), Code(Right)], A::Right, "select", 0),
    b(C::Monitor, &[Code(PageDown)], A::PageDown, "page", 0),
    b(C::Monitor, &[Code(PageUp)], A::PageUp, "page", 0),
    b(C::Monitor, &[Ch('g'), Code(Home)], A::Top, "first", 0),
    b(C::Monitor, &[Ch('G'), Code(End)], A::Bottom, "last", 0),
    b(C::Monitor, &[Ctrl('c')], A::Quit, "quit", 0),
    // ---- environment picker ----
    f(
        C::Picker,
        &[Code(Enter)],
        A::PickerSelect,
        "use",
        1,
        "",
        When::Always,
    ),
    f(
        C::Picker,
        &[Code(Down), Ctrl('n')],
        A::Down,
        "move",
        2,
        "↑/↓",
        When::Always,
    ),
    b(C::Picker, &[Code(Up), Ctrl('p')], A::Up, "move", 0),
    f(
        C::Picker,
        &[Ctrl('r')],
        A::PickerRescan,
        "rescan",
        3,
        "",
        When::Always,
    ),
    f(
        C::Picker,
        &[Code(Esc)],
        A::PickerClose,
        "cancel",
        4,
        "",
        When::Always,
    ),
    b(C::Picker, &[Code(Backspace)], A::PickerErase, "erase", 0),
    f(
        C::Picker,
        &[AnyChar],
        A::PickerType,
        "filter",
        5,
        "type",
        When::Always,
    ),
    // ---- delete confirm ----
    // `y` only: Enter (a habit, or the end of a paste) never deletes.
    f(
        C::DeleteConfirm,
        &[Ch('y')],
        A::ConfirmDelete,
        "delete",
        1,
        "",
        When::Always,
    ),
    f(
        C::DeleteConfirm,
        &[Ch('n'), Code(Esc)],
        A::KeepRuns,
        "keep",
        2,
        "n/Esc",
        When::Always,
    ),
    f(
        C::DeleteConfirm,
        &[Code(Down), Ch('j')],
        A::Down,
        "scroll",
        3,
        "↑/↓",
        When::Always,
    ),
    b(C::DeleteConfirm, &[Code(Up), Ch('k')], A::Up, "scroll", 0),
    b(C::DeleteConfirm, &[Code(PageDown)], A::PageDown, "page", 0),
    b(C::DeleteConfirm, &[Code(PageUp)], A::PageUp, "page", 0),
    // ---- review ----
    f(
        C::Review,
        &[Code(Enter)],
        A::ConfirmRun,
        "run",
        1,
        "",
        When::Runnable,
    )
    .or(When::Merging, "merge"),
    f(
        C::Review,
        &[Code(Esc), Ch('q')],
        A::CloseReview,
        "cancel",
        2,
        "Esc",
        When::Always,
    ),
    f(
        C::Review,
        &[Code(Left), Ch('h')],
        A::ScopeBack,
        "scope",
        3,
        "←/→",
        When::Scoped,
    ),
    b(
        C::Review,
        &[Code(Right), Ch('l'), Code(Tab), Ch('s')],
        A::ScopeForward,
        "scope",
        0,
    ),
    f(
        C::Review,
        &[Code(Down), Ch('j')],
        A::Down,
        "scroll",
        4,
        "↑/↓",
        When::Always,
    ),
    b(C::Review, &[Code(Up), Ch('k')], A::Up, "scroll", 0),
    b(C::Review, &[Code(PageDown)], A::PageDown, "page", 0),
    b(C::Review, &[Code(PageUp)], A::PageUp, "page", 0),
    b(
        C::Review,
        &[Ch('A')],
        A::CycleRerun,
        "rerun failures automatically",
        0,
    ),
    // ---- stop dialog ----
    f(
        C::Cancel,
        &[Code(Enter), Ch('y')],
        A::StopRun,
        "stop run",
        1,
        "Enter/y",
        When::Always,
    ),
    f(
        C::Cancel,
        &[Ch('l')],
        A::LeaveRunning,
        "quit, leave it running",
        2,
        "l",
        When::Quitting,
    ),
    f(
        C::Cancel,
        &[Code(Esc), Ch('n')],
        A::KeepRunning,
        "keep running",
        3,
        "Esc/n",
        When::Always,
    ),
    // ---- filters ----
    f(
        C::Filters,
        &[Ch(' ')],
        A::AddTag,
        "add tag",
        1,
        "",
        When::Always,
    ),
    f(
        C::Filters,
        &[Ch('e')],
        A::EditField(FilterField::Expression),
        "expression",
        2,
        "",
        When::Always,
    ),
    f(
        C::Filters,
        &[Code(Enter)],
        A::ApplyFilters,
        "apply",
        3,
        "",
        When::Always,
    ),
    f(
        C::Filters,
        &[Code(Esc), Ch('q'), Ch('f')],
        A::CancelFilters,
        "cancel",
        4,
        "Esc",
        When::Always,
    ),
    f(
        C::Filters,
        &[Code(Tab), Code(BackTab)],
        A::NextField,
        "fields",
        5,
        "Tab",
        When::Always,
    ),
    b(C::Filters, &[Ch('j'), Code(Down)], A::Down, "tag", 0),
    b(C::Filters, &[Ch('k'), Code(Up)], A::Up, "tag", 0),
    b(
        C::Filters,
        &[Ch('/')],
        A::EditField(FilterField::Search),
        "edit name",
        0,
    ),
    b(
        C::Filters,
        &[Ch('s')],
        A::EditField(FilterField::Suite),
        "edit suite",
        0,
    ),
    b(
        C::Filters,
        &[Ch('d')],
        A::EditField(FilterField::Directory),
        "edit directory",
        0,
    ),
    b(C::Filters, &[Ch('&')], A::Operator(Operator::And), "AND", 0),
    b(C::Filters, &[Ch('|')], A::Operator(Operator::Or), "OR", 0),
    b(C::Filters, &[Ch('!')], A::Operator(Operator::Not), "NOT", 0),
    b(
        C::Filters,
        &[Ch('(')],
        A::Operator(Operator::Open),
        "group",
        0,
    ),
    b(
        C::Filters,
        &[Ch(')')],
        A::Operator(Operator::Close),
        "group",
        0,
    ),
    b(
        C::Filters,
        &[Code(Backspace)],
        A::RemoveTerm,
        "remove the last term",
        0,
    ),
    b(
        C::Filters,
        &[Ch('u')],
        A::ClearFilters,
        "reset every field",
        0,
    ),
    b(C::Filters, &[Ctrl('c')], A::Quit, "quit", 0),
    // ---- filter text ----
    f(
        C::FilterInput,
        &[Code(Enter), Code(Esc)],
        A::FinishField,
        "done",
        1,
        "Enter",
        When::Always,
    ),
    f(
        C::FilterInput,
        &[CtrlCode(Enter)],
        A::ApplyFromField,
        "apply",
        2,
        "",
        When::FilterPopup,
    ),
    f(
        C::FilterInput,
        &[Ctrl('u')],
        A::ClearField,
        "clear",
        3,
        "",
        When::Always,
    ),
    f(
        C::FilterInput,
        &[Code(Tab)],
        A::NextField,
        "next field",
        4,
        "",
        When::FilterPopup,
    ),
    b(C::FilterInput, &[Code(Backspace)], A::Erase, "erase", 0),
    b(C::FilterInput, &[AnyChar], A::Type, "edit", 0),
    // ---- help ----
    f(
        C::Help,
        &[Code(Esc), Ch('q'), Ch('?')],
        A::CloseHelp,
        "close",
        1,
        "Esc",
        When::Always,
    ),
    f(
        C::Help,
        &[Ch('j'), Code(Down)],
        A::Down,
        "scroll",
        2,
        "j/k",
        When::Always,
    ),
    b(C::Help, &[Ch('k'), Code(Up)], A::Up, "scroll", 0),
    b(C::Help, &[Code(PageDown)], A::PageDown, "page", 0),
    b(C::Help, &[Code(PageUp)], A::PageUp, "page", 0),
    b(C::Help, &[Ch('g'), Code(Home)], A::Top, "top", 0),
    b(C::Help, &[Ch('G'), Code(End)], A::Bottom, "bottom", 0),
    b(C::Help, &[Ctrl('c')], A::Quit, "quit", 0),
    // ---- run environment ----
    f(
        C::Overrides,
        &[Code(Enter)],
        A::OverridesEdit,
        "edit",
        1,
        "",
        When::Always,
    ),
    f(
        C::Overrides,
        &[Code(Tab)],
        A::OverridesScope,
        "next run / every run",
        2,
        "",
        When::Always,
    ),
    f(
        C::Overrides,
        &[Ch('a')],
        A::OverridesAdd,
        "add variable",
        3,
        "",
        When::Always,
    ),
    f(
        C::Overrides,
        &[Ch('u')],
        A::OverridesUnset,
        "unset",
        5,
        "",
        When::EnvRow,
    ),
    f(
        C::Overrides,
        &[Ch('x')],
        A::OverridesReset,
        "reset",
        6,
        "",
        When::Always,
    ),
    f(
        C::Overrides,
        &[Ch('/')],
        A::Search,
        "filter",
        7,
        "",
        When::Always,
    ),
    f(
        C::Overrides,
        &[Ch('o')],
        A::OverridesOnlyChanged,
        "only overridden",
        8,
        "",
        When::Always,
    ),
    f(
        C::Overrides,
        &[Ch('C')],
        A::OverridesClear,
        "clear this layer",
        10,
        "",
        When::Always,
    ),
    b(
        C::Overrides,
        &[Ch('X')],
        A::OverridesRestore,
        "restore original (clear both layers)",
        0,
    ),
    f(
        C::Overrides,
        &[Ch('j'), Code(Down)],
        A::Down,
        "move",
        9,
        "j/k",
        When::Always,
    ),
    b(C::Overrides, &[Ch('k'), Code(Up)], A::Up, "move", 0),
    b(C::Overrides, &[Code(PageDown)], A::PageDown, "page", 0),
    b(C::Overrides, &[Code(PageUp)], A::PageUp, "page", 0),
    b(C::Overrides, &[Ch('g'), Code(Home)], A::Top, "top", 0),
    b(C::Overrides, &[Ch('G'), Code(End)], A::Bottom, "bottom", 0),
    f(
        C::Overrides,
        &[Ch('?')],
        A::OpenHelp,
        "help",
        11,
        "",
        When::Always,
    ),
    f(
        C::Overrides,
        &[Code(Esc), Ch('E'), Ch('q')],
        A::CloseOverrides,
        "close",
        4,
        "Esc",
        When::Always,
    ),
    b(C::Overrides, &[Ctrl('c')], A::Quit, "quit", 0),
    // ---- run environment text ----
    f(
        C::OverrideInput,
        &[Code(Enter)],
        A::InputApply,
        "apply",
        1,
        "",
        When::Always,
    )
    .or(When::Searching, "done"),
    f(
        C::OverrideInput,
        &[Code(Esc)],
        A::InputCancel,
        "cancel",
        2,
        "",
        When::Always,
    )
    .or(When::Searching, "clear the filter"),
    b(
        C::OverrideInput,
        &[Code(Backspace)],
        A::InputErase,
        "erase",
        0,
    ),
    f(
        C::OverrideInput,
        &[AnyChar],
        A::InputType,
        "text",
        3,
        "type",
        When::Always,
    ),
    // ---- runs in progress ----
    f(
        C::Attach,
        &[Code(Enter)],
        A::AttachRun,
        "attach",
        1,
        "",
        When::Always,
    ),
    f(
        C::Attach,
        &[Ch('j'), Code(Down), Ctrl('n')],
        A::Down,
        "move",
        2,
        "↑/↓",
        When::Always,
    ),
    b(C::Attach, &[Ch('k'), Code(Up), Ctrl('p')], A::Up, "move", 0),
    f(
        C::Attach,
        &[Code(Esc), Ch('q')],
        A::CloseAttach,
        "close",
        3,
        "Esc",
        When::Always,
    ),
];

/// The first binding of `contexts` (in order) whose keys match `key`.
pub fn resolve(contexts: &[Context], key: &KeyEvent) -> Option<&'static Binding> {
    contexts.iter().find_map(|&context| {
        BINDINGS
            .iter()
            .filter(|binding| binding.context == context)
            .find(|binding| binding.keys.iter().any(|k| k.matches(key)))
    })
}

/// Footer candidates for `app`: bindings of its active contexts with a
/// footer priority whose condition holds and whose keys are not taken by a
/// more specific context, by priority (ties keep table order).
pub fn footer(app: &App) -> Vec<&'static Binding> {
    let contexts = app.contexts();
    let mut shown: Vec<&Binding> = vec![];
    for (at, &context) in contexts.iter().enumerate() {
        for binding in BINDINGS.iter().filter(|b| b.context == context) {
            let shadowed = binding.keys.iter().all(|key| {
                let event = key.event();
                contexts[..at]
                    .iter()
                    .any(|&earlier| resolve(&[earlier], &event).is_some())
            });
            if binding.footer > 0 && !shadowed && binding.when.holds(app) {
                shown.push(binding);
            }
        }
    }
    shown.sort_by_key(|binding| binding.footer);
    shown
}

/// The help screen: one group per context, rows of (keys, label); adjacent
/// bindings with the same label share a row.
pub fn help() -> Vec<(Context, Vec<(String, String)>)> {
    Context::ALL
        .iter()
        .map(|&context| {
            let mut rows: Vec<(String, String)> = vec![];
            for binding in BINDINGS.iter().filter(|b| b.context == context) {
                let help = binding.help_label();
                match rows.last_mut() {
                    Some((keys, label)) if *label == help => {
                        keys.push(' ');
                        keys.push_str(&binding.keys_label());
                    }
                    _ => rows.push((binding.keys_label(), help)),
                }
            }
            (context, rows)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{command, footer_row, press};
    use crate::ui::history::tests::{passed, scanned};
    use robotrun_core::protocol::Command;

    #[test]
    fn enter_says_merge_for_a_merge_review_and_run_otherwise() {
        let (_directory, mut app) =
            scanned(|root| vec![passed(root, "run-b", 60), passed(root, "run-a", 7200)]);
        let ids = vec!["run-b".into(), "run-a".into()];
        command(&mut app, Command::MergeRuns { ids });
        let footer = footer_row(&mut app, 120);
        assert!(footer.starts_with("REVIEW "), "{footer}");
        assert!(footer.contains("Enter merge"), "{footer}");
        assert!(!footer.contains("Enter run"), "{footer}");
        press(&mut app, KeyCode::Esc);
        command(&mut app, Command::SelectAllMatching);
        command(&mut app, Command::ReviewSelection);
        let footer = footer_row(&mut app, 120);
        assert!(footer.starts_with("REVIEW "), "{footer}");
        assert!(footer.contains("Enter run"), "{footer}");
        assert!(!footer.contains("merge"), "{footer}");
        // The help screen names both.
        let review = help()
            .into_iter()
            .find(|(context, _)| *context == C::Review);
        let rows = review.unwrap().1;
        assert!(
            rows.contains(&("Enter".into(), "run / merge".into())),
            "{rows:?}"
        );
    }
    #[test]
    fn ctrl_and_alt_chords_never_type_characters() {
        let both = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL | KeyModifiers::ALT);
        assert!(!Ch('[').matches(&both('[')));
        assert!(!AnyChar.matches(&both('@')));
        assert!(!Ctrl('c').matches(&both('c')));
        let alt = KeyEvent::new(KeyCode::Char('['), KeyModifiers::ALT);
        assert!(!Ch('[').matches(&alt));
        let control = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL);
        assert!(!AnyChar.matches(&control));
        let enter = KeyEvent::new(Enter, KeyModifiers::CONTROL | KeyModifiers::ALT);
        assert!(!Code(Enter).matches(&enter));
        let (_directory, mut app) = crate::testing::small();
        press(&mut app, KeyCode::Char('/'));
        for c in "@|\\[]{}".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        assert_eq!(app.session.filter().search, "@|\\[]{}");
    }

    #[test]
    fn every_context_has_bindings_and_no_key_is_bound_twice_in_one() {
        for context in Context::ALL {
            let bindings: Vec<_> = BINDINGS.iter().filter(|b| b.context == context).collect();
            assert!(!bindings.is_empty(), "{context:?}");
            for (i, binding) in bindings.iter().enumerate() {
                for key in binding.keys {
                    if *key == AnyChar {
                        continue;
                    }
                    let first = resolve(&[context], &key.event()).unwrap();
                    assert!(
                        std::ptr::eq(first, *binding),
                        "{context:?} {key:?} is bound twice ({i})"
                    );
                }
            }
        }
    }
}
