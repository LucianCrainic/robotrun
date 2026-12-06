//! Front-end state and the keymap. Keys become `Command`s for the core
//! `Session`; everything kept here is view state (ADR 0001 §4).
use crate::config::TuiConfig;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use robotrun_core::{
    config::Config,
    execution::results::Status,
    filter::Filter,
    model::{Project, Test},
    protocol::{Command, CoreEvent, Effect, FilterField, Notice, Operator, RunOutcome},
    session::{Restore, Session},
    tree::{Node, NodeKind},
};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Explorer,
    Filters,
    Help,
}
/// Content of the persistent right-hand detail pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Inspector,
    Execution,
    Results,
}
impl Pane {
    pub const ALL: [Pane; 3] = [Pane::Inspector, Pane::Execution, Pane::Results];
    pub fn label(self) -> &'static str {
        match self {
            Pane::Inspector => "Source",
            Pane::Execution => "Output",
            Pane::Results => "Results",
        }
    }
    pub fn key(self) -> char {
        match self {
            Pane::Inspector => '1',
            Pane::Execution => '2',
            Pane::Results => '3',
        }
    }
}

/// How long a status change stays highlighted in the explorer and results.
pub const FLASH: Duration = Duration::from_millis(1400);

/// Where the workspace was when the filter popup opened; Esc returns there.
#[derive(Clone, Copy, Debug)]
struct ViewSnapshot {
    cursor: usize,
    tree_offset: usize,
    inspector_scroll: usize,
}

pub struct App {
    pub session: Session,
    pub view: View,
    pub pane: Pane,
    pub cursor: usize,
    pub tree_offset: usize,
    pub inspector_scroll: usize,
    pub result_scroll: usize,
    pub help_scroll: usize,
    pub log_scroll: usize,
    pub follow_output: bool,
    pub result_cursor: usize,
    pub inspector_focus: bool,
    pub input: Option<FilterField>,
    pub tag_cursor: usize,
    pub dialog_scroll: usize,
    pub notice: String,
    /// Recent status changes, rendered as a fading highlight.
    pub flashes: HashMap<String, (Status, Instant)>,
    pub finished_at: Option<Instant>,
    /// The effective `[tui]` configuration.
    pub tui: TuiConfig,
    filter_view: Option<ViewSnapshot>,
}

impl App {
    pub fn new(session: Session) -> Self {
        Self::with_config(session, TuiConfig::default())
    }
    pub fn with_config(session: Session, tui: TuiConfig) -> Self {
        Self {
            tui,
            session,
            view: View::Explorer,
            pane: Pane::Inspector,
            cursor: 0,
            tree_offset: 0,
            inspector_scroll: 0,
            result_scroll: 0,
            help_scroll: 0,
            log_scroll: 0,
            follow_output: true,
            result_cursor: 0,
            inspector_focus: false,
            input: None,
            tag_cursor: 0,
            dialog_scroll: 0,
            notice: "Select tests with Space · r reviews a run · ? shows help".into(),
            flashes: HashMap::new(),
            finished_at: None,
            filter_view: None,
        }
    }

    pub fn current_node(&self) -> Option<&Node> {
        self.session.tree().row(self.cursor)
    }
    pub fn current_test(&self) -> Option<&Test> {
        let node = self.current_node()?;
        (node.kind == NodeKind::Test).then(|| &self.session.project().tests[node.tests[0]])
    }
    /// The highlight strength of a recent status change, from 1.0 down to 0.0.
    pub fn flash(&self, id: &str) -> Option<(Status, f32)> {
        let (status, at) = self.flashes.get(id)?;
        let age = at.elapsed().as_secs_f32() / FLASH.as_secs_f32();
        (age < 1.0).then_some((*status, 1.0 - age))
    }
    /// Whether the screen needs periodic redraws for spinners or highlights.
    pub fn animating(&self) -> bool {
        self.session.run().active() || !self.flashes.is_empty()
    }
    pub fn tick(&mut self) {
        self.flashes.retain(|_, (_, at)| at.elapsed() < FLASH);
    }
    pub fn show_pane(&mut self, pane: Pane) {
        self.pane = pane;
        self.view = View::Explorer;
        self.inspector_focus = true;
    }

    /// map_key + apply.
    pub fn key(&mut self, key: KeyEvent, now: Instant) -> Vec<Effect> {
        let commands = self.map_key(key);
        self.apply(commands, now)
    }
    /// Apply commands to the session, react to front-end effects; returns engine effects and `Exit`.
    pub fn apply(&mut self, commands: Vec<Command>, now: Instant) -> Vec<Effect> {
        let mut out = vec![];
        for command in commands {
            let cancel = command == Command::CancelFilterEdit;
            let focus = self.focus();
            let effects = self.session.apply(command, now);
            self.react(effects, now, &mut out);
            self.refocus(focus);
            // Esc in the filter popup also returns the workspace to where it was.
            if cancel && let Some(view) = self.filter_view.take() {
                let rows = self.session.tree().visible().len();
                self.cursor = view.cursor.min(rows.saturating_sub(1));
                self.tree_offset = view.tree_offset;
                self.inspector_scroll = view.inspector_scroll;
            }
        }
        out
    }
    /// Feed an engine event to the session, react to front-end effects; returns engine effects and `Exit`.
    pub fn handle(&mut self, event: CoreEvent, now: Instant) -> Vec<Effect> {
        let mut out = vec![];
        let focus = self.focus();
        let effects = self.session.handle(event, now);
        self.react(effects, now, &mut out);
        self.refocus(focus);
        out
    }
    /// `Session::restore` once at startup, reacting like `handle`; returns engine effects.
    pub fn restore(&mut self, restore: Restore, now: Instant) -> Vec<Effect> {
        let mut out = vec![];
        let focus = self.focus();
        let effects = self.session.restore(restore, now);
        self.react(effects, now, &mut out);
        self.refocus(focus);
        out
    }

    /// The focused key and tree generation, to follow the cursor across a rebuild.
    fn focus(&self) -> (Option<String>, u64) {
        let key = self.current_node().map(|node| node.key.clone());
        (key, self.session.tree().generation())
    }
    fn refocus(&mut self, (key, generation): (Option<String>, u64)) {
        let tree = self.session.tree();
        if tree.generation() != generation {
            self.cursor = tree.refocus(key.as_deref(), self.cursor);
            self.inspector_scroll = 0;
        }
    }
    fn react(&mut self, effects: Vec<Effect>, now: Instant, out: &mut Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Notify(notice) => self.notice = notice_text(&notice),
                Effect::StatusChanged { id, status } => {
                    self.flashes.insert(id, (status, Instant::now()));
                }
                Effect::RunStarted => {
                    self.flashes.clear();
                    self.finished_at = None;
                    self.result_cursor = 0;
                    self.result_scroll = 0;
                    self.log_scroll = 0;
                    self.follow_output = true;
                    self.show_pane(Pane::Execution);
                }
                Effect::RunEnded => {
                    self.result_cursor = 0;
                    self.result_scroll = 0;
                    self.finished_at = Some(now);
                }
                Effect::ShowOutput => self.show_pane(Pane::Execution),
                // The environment picker does not exist yet.
                Effect::PromptEnvironment => {}
                // Engine work and Exit belong to the loop.
                effect => out.push(effect),
            }
        }
    }

    /// Pure input mapping: updates view-only state and returns the commands to send.
    pub fn map_key(&mut self, key: KeyEvent) -> Vec<Command> {
        if key.kind == KeyEventKind::Release {
            return vec![];
        }
        if let Some(field) = self.input {
            return self.input_key(field, key);
        }
        if self.session.cancel_prompt().is_some() {
            return match key.code {
                KeyCode::Esc | KeyCode::Char('n') => vec![Command::DismissCancel],
                KeyCode::Enter | KeyCode::Char('y') => vec![Command::ConfirmCancel],
                _ => vec![],
            };
        }
        if let Some(review) = self.session.review() {
            // A target has a fixed scope: exactly its tests.
            let scoped = review.target.is_none();
            let runnable = review.plan.is_ok();
            return match key.code {
                KeyCode::Char('j') | KeyCode::Down => {
                    self.dialog_scroll = self.dialog_scroll.saturating_add(1);
                    vec![]
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    self.dialog_scroll = self.dialog_scroll.saturating_sub(1);
                    vec![]
                }
                KeyCode::PageDown => {
                    self.dialog_scroll = self.dialog_scroll.saturating_add(15);
                    vec![]
                }
                KeyCode::PageUp => {
                    self.dialog_scroll = self.dialog_scroll.saturating_sub(15);
                    vec![]
                }
                KeyCode::Esc | KeyCode::Char('q') => vec![Command::CloseReview],
                KeyCode::Left | KeyCode::Char('h') if scoped => {
                    self.dialog_scroll = 0;
                    vec![Command::CycleScope { forward: false }]
                }
                KeyCode::Right | KeyCode::Char('l') | KeyCode::Tab | KeyCode::Char('s')
                    if scoped =>
                {
                    self.dialog_scroll = 0;
                    vec![Command::CycleScope { forward: true }]
                }
                KeyCode::Enter if runnable => vec![Command::ConfirmRun],
                _ => vec![],
            };
        }
        let ctrl_c =
            key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl_c || key.code == KeyCode::Char('q') && self.view == View::Explorer {
            return vec![Command::Quit];
        }
        match self.view {
            View::Filters => self.filter_key(key),
            View::Help => {
                self.help_key(key);
                vec![]
            }
            View::Explorer => self.explorer_key(key),
        }
    }

    fn input_key(&mut self, field: FilterField, key: KeyEvent) -> Vec<Command> {
        let mut value = field_value(self.session.filter(), field).to_owned();
        match key.code {
            KeyCode::Enter
                if self.view == View::Filters && key.modifiers.contains(KeyModifiers::CONTROL) =>
            {
                return self.apply_filters();
            }
            KeyCode::Tab if self.view == View::Filters => self.next_filter_field(),
            KeyCode::Esc | KeyCode::Enter => self.input = None,
            KeyCode::Backspace => {
                value.pop();
                return vec![Command::SetFilterField { field, value }];
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                let value = String::new();
                return vec![Command::SetFilterField { field, value }];
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                value.push(c);
                return vec![Command::SetFilterField { field, value }];
            }
            _ => {}
        }
        vec![]
    }
    fn help_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?') => self.view = View::Explorer,
            KeyCode::Char('j') | KeyCode::Down => {
                self.help_scroll = self.help_scroll.saturating_add(1)
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.help_scroll = self.help_scroll.saturating_sub(1)
            }
            KeyCode::PageDown => self.help_scroll = self.help_scroll.saturating_add(12),
            KeyCode::PageUp => self.help_scroll = self.help_scroll.saturating_sub(12),
            KeyCode::Home | KeyCode::Char('g') => self.help_scroll = 0,
            KeyCode::End | KeyCode::Char('G') => self.help_scroll = 45,
            _ => {}
        }
    }
    fn explorer_key(&mut self, key: KeyEvent) -> Vec<Command> {
        match key.code {
            KeyCode::Char('1') => self.show_pane(Pane::Inspector),
            KeyCode::Char('2') => self.show_pane(Pane::Execution),
            KeyCode::Char('3') | KeyCode::Char('4') => self.show_pane(Pane::Results),
            KeyCode::Char(']') => self.cycle_pane(true),
            KeyCode::Char('[') => self.cycle_pane(false),
            KeyCode::Char('f') => return self.open_filters(),
            KeyCode::Char('?') => {
                self.view = View::Help;
                self.help_scroll = 0;
            }
            KeyCode::Esc => self.inspector_focus = false,
            KeyCode::Tab => self.inspector_focus = !self.inspector_focus,
            // The session ignores a refresh while refreshing or running.
            KeyCode::Char('R') => return vec![Command::Refresh],
            KeyCode::Char('r') if self.inspector_focus && self.pane == Pane::Execution => {
                self.dialog_scroll = 0;
                return vec![Command::ReviewLastRun];
            }
            KeyCode::Char('r') => {
                self.dialog_scroll = 0;
                return vec![Command::ReviewSelection];
            }
            KeyCode::Char('t') => return self.run_current(),
            KeyCode::Enter if self.inspector_focus && self.pane == Pane::Results => {
                return self.run_current();
            }
            KeyCode::Char('F') => {
                self.dialog_scroll = 0;
                return vec![Command::ReviewFailed];
            }
            // Only an active run asks; otherwise nothing happens.
            KeyCode::Char('c') => return vec![Command::RequestCancel],
            KeyCode::Char('/') => self.input = Some(FilterField::Search),
            _ if self.inspector_focus => self.pane_key(key),
            _ => return self.tree_key(key),
        }
        vec![]
    }
    /// Run whatever the focused pane points at: an explorer node, the
    /// inspected test, or the highlighted result.
    fn run_current(&mut self) -> Vec<Command> {
        if self.inspector_focus && self.pane == Pane::Results {
            self.dialog_scroll = 0;
            return vec![Command::ReviewResult {
                index: self.result_cursor,
            }];
        }
        let Some(node) = self.current_node() else {
            return vec![];
        };
        let key = node.key.clone();
        self.dialog_scroll = 0;
        vec![Command::ReviewNode { key }]
    }
    fn tree_key(&mut self, key: KeyEvent) -> Vec<Command> {
        let tree = self.session.tree();
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.move_cursor(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_cursor(-1),
            KeyCode::Home | KeyCode::Char('g') => {
                self.cursor = 0;
                self.inspector_scroll = 0;
            }
            KeyCode::End | KeyCode::Char('G') => {
                self.cursor = tree.visible().len().saturating_sub(1);
                self.inspector_scroll = 0;
            }
            KeyCode::PageDown => self.move_cursor(15),
            KeyCode::PageUp => self.move_cursor(-15),
            KeyCode::Char('h') | KeyCode::Left => {
                if let Some(node) = self.current_node() {
                    if node.kind != NodeKind::Test && tree.expanded().contains(&node.key) {
                        let key = node.key.clone();
                        return vec![Command::SetExpanded {
                            key,
                            expanded: false,
                        }];
                    }
                    if let Some(parent) = tree.parent_row(self.cursor) {
                        self.cursor = parent;
                        self.inspector_scroll = 0;
                    }
                }
            }
            // Expansion always resets the inspector, even when nothing changes.
            KeyCode::Char('l') | KeyCode::Right => {
                if let Some(node) = self.current_node() {
                    let key = node.key.clone();
                    self.inspector_scroll = 0;
                    return vec![Command::SetExpanded {
                        key,
                        expanded: true,
                    }];
                }
            }
            KeyCode::Enter => {
                if self.current_test().is_some() {
                    self.show_pane(Pane::Inspector);
                } else if let Some(node) = self.current_node() {
                    let key = node.key.clone();
                    self.inspector_scroll = 0;
                    return vec![Command::ToggleExpanded { key }];
                }
            }
            KeyCode::Char('-') => {
                // The cursor's outermost ancestor stays visible, so focus moves there.
                if let Some(root) = tree.root_row(self.cursor) {
                    self.cursor = root;
                }
                self.inspector_scroll = 0;
                return vec![Command::CollapseAll];
            }
            KeyCode::Char('+') | KeyCode::Char('=') => {
                self.inspector_scroll = 0;
                return vec![Command::ExpandAll];
            }
            KeyCode::Char(' ') => {
                if let Some(node) = self.current_node() {
                    let key = node.key.clone();
                    return vec![Command::ToggleSelection { key }];
                }
            }
            KeyCode::Char('a') => return vec![Command::SelectAllMatching],
            KeyCode::Char('u') => return vec![Command::ClearSelection],
            KeyCode::Char('s') => return vec![Command::CycleScope { forward: true }],
            _ => {}
        }
        vec![]
    }
    fn pane_key(&mut self, key: KeyEvent) {
        let delta = match key.code {
            KeyCode::Char('j') | KeyCode::Down => 1,
            KeyCode::Char('k') | KeyCode::Up => -1,
            KeyCode::PageDown => 12,
            KeyCode::PageUp => -12,
            _ => 0,
        };
        let run = self.session.run();
        match self.pane {
            Pane::Inspector => match key.code {
                KeyCode::Home | KeyCode::Char('g') => self.inspector_scroll = 0,
                KeyCode::End | KeyCode::Char('G') => {
                    self.inspector_scroll = self
                        .current_test()
                        .map(|t| t.source.lines().count() + 16)
                        .unwrap_or(0)
                }
                _ => self.inspector_scroll = self.inspector_scroll.saturating_add_signed(delta),
            },
            Pane::Execution => match key.code {
                KeyCode::Home | KeyCode::Char('g') => {
                    self.log_scroll = run.logs.len().saturating_sub(1);
                    self.follow_output = false;
                }
                KeyCode::End | KeyCode::Char('G') => {
                    self.log_scroll = 0;
                    self.follow_output = true;
                }
                _ if delta != 0 => {
                    self.log_scroll = self
                        .log_scroll
                        .saturating_add_signed(-delta)
                        .min(run.logs.len().saturating_sub(1));
                    self.follow_output = self.log_scroll == 0;
                }
                _ => {}
            },
            Pane::Results => match key.code {
                KeyCode::PageDown => self.result_scroll = self.result_scroll.saturating_add(12),
                KeyCode::PageUp => self.result_scroll = self.result_scroll.saturating_sub(12),
                KeyCode::Home => {
                    self.result_cursor = 0;
                    self.result_scroll = 0;
                }
                KeyCode::End => {
                    self.result_cursor = run.results.len().saturating_sub(1);
                    self.result_scroll = 0;
                }
                _ if delta != 0 => self.move_cursor(delta),
                _ => {}
            },
        }
    }
    fn filter_key(&mut self, key: KeyEvent) -> Vec<Command> {
        let operator = |operator| vec![Command::AppendOperator(operator)];
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('f') => {
                self.view = View::Explorer;
                self.input = None;
                // `apply` restores the view snapshot once the draft is restored.
                return vec![Command::CancelFilterEdit];
            }
            KeyCode::Enter => return self.apply_filters(),
            KeyCode::Char('j') | KeyCode::Down => self.move_cursor(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_cursor(-1),
            KeyCode::Char(' ') => {
                let tags = &self.session.project().tags;
                if let Some(tag) = tags.keys().nth(self.tag_cursor) {
                    let tag = tag.clone();
                    return vec![Command::AddTag { tag }];
                }
            }
            KeyCode::Char('/') => self.input = Some(FilterField::Search),
            KeyCode::Char('s') => self.input = Some(FilterField::Suite),
            KeyCode::Char('d') => self.input = Some(FilterField::Directory),
            KeyCode::Char('e') => self.input = Some(FilterField::Expression),
            KeyCode::Tab | KeyCode::BackTab => self.next_filter_field(),
            KeyCode::Char('&') => return operator(Operator::And),
            KeyCode::Char('|') => return operator(Operator::Or),
            KeyCode::Char('!') => return operator(Operator::Not),
            KeyCode::Char('(') => return operator(Operator::Open),
            KeyCode::Char(')') => return operator(Operator::Close),
            KeyCode::Backspace => return vec![Command::RemoveLastTerm],
            KeyCode::Char('u') => return vec![Command::ClearFilter],
            _ => {}
        }
        vec![]
    }

    fn open_filters(&mut self) -> Vec<Command> {
        self.filter_view = Some(ViewSnapshot {
            cursor: self.cursor,
            tree_offset: self.tree_offset,
            inspector_scroll: self.inspector_scroll,
        });
        self.view = View::Filters;
        self.input = None;
        vec![Command::BeginFilterEdit]
    }
    /// An invalid draft stays open; the session explains why.
    fn apply_filters(&mut self) -> Vec<Command> {
        if self.session.filter_error().is_none() {
            self.filter_view = None;
            self.view = View::Explorer;
            self.input = None;
        }
        vec![Command::ApplyFilterEdit]
    }
    fn next_filter_field(&mut self) {
        self.input = match self.input {
            None => Some(FilterField::Search),
            Some(FilterField::Search) => Some(FilterField::Suite),
            Some(FilterField::Suite) => Some(FilterField::Directory),
            Some(FilterField::Directory) => Some(FilterField::Expression),
            Some(FilterField::Expression) => None,
        };
    }
    fn cycle_pane(&mut self, forward: bool) {
        let at = Pane::ALL.iter().position(|p| *p == self.pane).unwrap_or(0);
        let next = (at + if forward { 1 } else { Pane::ALL.len() - 1 }) % Pane::ALL.len();
        self.show_pane(Pane::ALL[next]);
    }
    fn move_cursor(&mut self, delta: isize) {
        let (cursor, length) = if self.view == View::Filters {
            (&mut self.tag_cursor, self.session.project().tags.len())
        } else if self.inspector_focus && self.pane == Pane::Results {
            self.result_scroll = 0;
            (&mut self.result_cursor, self.session.run().results.len())
        } else {
            self.inspector_scroll = 0;
            (&mut self.cursor, self.session.tree().visible().len())
        };
        *cursor = cursor
            .saturating_add_signed(delta)
            .min(length.saturating_sub(1));
    }
}

/// The text of one filter field.
pub fn field_value(filter: &Filter, field: FilterField) -> &str {
    match field {
        FilterField::Search => &filter.search,
        FilterField::Suite => &filter.suite,
        FilterField::Directory => &filter.directory,
        FilterField::Expression => &filter.expression,
    }
}

/// How the TUI words a session notice.
pub fn notice_text(notice: &Notice) -> String {
    match notice {
        Notice::SelectionChanged {
            selected,
            selected_matching,
        } => format!("{selected} selected · {selected_matching} selected matching filters"),
        Notice::CollapsedAll => "Collapsed every group · + expands them again".into(),
        Notice::ExpandedAll => "Expanded every group".into(),
        Notice::FiltersApplied {
            matching,
            selected_matching,
        } => {
            format!("Filters applied · {matching} matching · {selected_matching} selected matches")
        }
        Notice::FiltersCancelled => "Filter changes cancelled".into(),
        Notice::FilterInvalidForApply => "Fix the filter expression before applying".into(),
        Notice::Review { tests } => {
            format!("Review {tests} test{} before starting", plural(*tests))
        }
        Notice::FilterInvalidForRun { error } => {
            format!("Fix the filter expression before execution: {error}")
        }
        Notice::PlanFailed { error } => error.clone(),
        Notice::RunAlreadyActive => "An execution is already active".into(),
        Notice::WaitForActiveRun => "Wait for the active execution to finish".into(),
        Notice::NothingToRun { label } => format!("Nothing to run for {label}"),
        Notice::NoResultToRerun => "No result to rerun".into(),
        Notice::ResultNotAssociated { label } => {
            format!("{label} is not uniquely associated with a source test")
        }
        Notice::NoFailuresToRerun => "No uniquely associated failed tests to rerun".into(),
        Notice::NoPreviousRun => "No previous execution to rerun".into(),
        Notice::Launching => "Checking Robot Framework environment…".into(),
        Notice::Cancelling { quit: true } => {
            "Cancelling execution; quit after the process has stopped".into()
        }
        Notice::Cancelling { quit: false } => "Cancellation requested".into(),
        Notice::CancelFailed { error } => format!("Cancellation failed: {error}"),
        Notice::StartFailed { error } => format!("Cannot start execution: {error}"),
        Notice::StartCancelled => "Execution startup cancelled".into(),
        Notice::StartLost => "Execution startup task ended unexpectedly".into(),
        Notice::RunLost => "Execution task ended unexpectedly".into(),
        Notice::RunFinished(RunOutcome::Cancelled) => {
            "Execution cancelled. Partial artifacts may be incomplete.".into()
        }
        Notice::RunFinished(RunOutcome::ReconciliationFailed) => {
            "Execution ended; result reconciliation failed. See execution output.".into()
        }
        // The header already states the verdict and counts; say what's next.
        Notice::RunFinished(RunOutcome::Failures) => {
            "Run finished · 3 shows each failure · F reruns the failed tests".into()
        }
        Notice::RunFinished(RunOutcome::Passed) => {
            "Run finished · 3 lists results and artifacts".into()
        }
        Notice::Refreshing => "Refreshing project…".into(),
        Notice::Refreshed { tests, elapsed } => format!("Refreshed {tests} tests in {elapsed:.0?}"),
        Notice::RefreshFailed { error } => format!("Refresh failed: {error}"),
        Notice::EnvironmentSelected {
            name,
            robot: Some(robot),
        } => format!("Using {name} · Robot Framework {robot}"),
        Notice::EnvironmentSelected { name, robot: None } => format!("Using {name}"),
        Notice::EnvironmentWithoutRobot { name } => {
            format!("{name} has no Robot Framework installed")
        }
        Notice::EnvironmentLocked => {
            "Wait for the active run before changing the environment".into()
        }
        Notice::EnvironmentsRefreshed { found } => {
            format!("Found {found} environment{}", plural(*found))
        }
        Notice::ResultsReset => "Results reset · nothing was deleted".into(),
        Notice::MergeNeedsTwoRuns => "Mark at least two readable runs to merge".into(),
        Notice::RunUnavailable { id, reason } => format!("Run {id} is unavailable: {reason}"),
        Notice::RunsDeleted {
            count,
            errors,
            prune,
        } => {
            let verb = if *prune { "Pruned" } else { "Deleted" };
            let mut text = format!("{verb} {count} run{}", plural(*count));
            if let Some(error) = errors.first() {
                text.push_str(&format!(" · {} failed: {error}", errors.len()));
            }
            text
        }
        Notice::RunPinned { pinned: true } => "Run pinned".into(),
        Notice::RunPinned { pinned: false } => "Run unpinned".into(),
        Notice::HistoryFailed { error } => format!("Cannot read the run history: {error}"),
        Notice::StateUnreadable { error } => {
            format!("Ignoring unreadable project state: {error}")
        }
        Notice::StateSaveFailed { error } => format!("Cannot save project state: {error}"),
        Notice::ProjectConfigIgnored { path } => format!(
            "{} is ignored · use --config or robotrun --init-config",
            path.display()
        ),
    }
}

pub fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// Launch the terminal explorer with no initial browsing filters; `[tui]` comes
/// from `config` without command-line overrides.
pub async fn run(project: Project, config: Config, respect_gitignore: bool) -> anyhow::Result<()> {
    crate::ui::run(project, config, respect_gitignore).await
}

/// Launch with filters supplied on the command line and the effective `[tui]`.
pub async fn run_with_filter(
    project: Project,
    config: Config,
    tui: TuiConfig,
    respect_gitignore: bool,
    filter: Filter,
) -> anyhow::Result<()> {
    crate::ui::run_with_filter(project, config, tui, respect_gitignore, filter).await
}

#[cfg(test)]
mod tests;
