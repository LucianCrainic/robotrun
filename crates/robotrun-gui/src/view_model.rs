//! GUI view state and presentation helpers. No gpui here: everything is
//! derived from `&Session` plus the small `GuiState` the front-end owns.
use robotrun_core::{
    execution::results::Status,
    protocol::{Command, Effect, FilterField, Notice, RunOutcome},
    session::{Review, ReviewBlocked, RunPhase, Session, Verdict},
    tree::{Node, NodeKind},
};
use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant},
};

/// The right-hand pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Source,
    Output,
    Results,
}

/// Front-end view state (ADR 0001 §4: cursor, pane, input fields).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuiState {
    pub tab: Tab,
    /// Key of the focused tree node.
    pub focused: Option<String>,
    /// Text of the search box.
    pub search: String,
    /// Text of the tag-expression box.
    pub tags: String,
    /// The session asked to exit; the window closes after the engine is reaped.
    pub close_requested: bool,
}

impl GuiState {
    pub fn new(session: &Session) -> Self {
        let mut state = Self::default();
        state.sync_filter(session);
        state
    }
    /// Mirror the session's draft filter into the input texts (after Cancel restores it).
    pub fn sync_filter(&mut self, session: &Session) {
        self.search.clone_from(&session.filter().search);
        self.tags.clone_from(&session.filter().expression);
    }
    /// The run confirmation sheet is shown iff core holds a pending review.
    pub fn confirm_visible(session: &Session) -> bool {
        session.review().is_some()
    }
    /// The in-window "stop the run?" sheet; a quit prompt uses a native dialog instead.
    pub fn cancel_visible(session: &Session) -> bool {
        session.cancel_prompt().is_some_and(|prompt| !prompt.quit)
    }
}

/// Everything the user can do in the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiAction {
    ClickNode { key: String },
    ToggleCheckbox { key: String },
    ToggleExpand { key: String },
    ExpandAll,
    CollapseAll,
    SelectAllMatching,
    ClearSelection,
    CycleScope,
    EditSearch(String),
    FocusTags,
    EditTags(String),
    ApplyTags,
    CancelTags,
    RunSelected,
    RunThis,
    RerunFailed,
    ConfirmRun,
    CloseReview,
    Cancel,
    ConfirmCancel,
    DismissCancel,
    Refresh,
    SelectTab(Tab),
    CloseWindow,
}

/// Map a UI action to core commands, updating view-only state on the way.
pub fn map_action(state: &mut GuiState, action: UiAction, session: &Session) -> Vec<Command> {
    match action {
        UiAction::ClickNode { key } => {
            state.focused = Some(key);
            vec![]
        }
        UiAction::ToggleCheckbox { key } => vec![Command::ToggleSelection { key }],
        UiAction::ToggleExpand { key } => vec![Command::ToggleExpanded { key }],
        UiAction::ExpandAll => vec![Command::ExpandAll],
        UiAction::CollapseAll => vec![Command::CollapseAll],
        UiAction::SelectAllMatching => vec![Command::SelectAllMatching],
        UiAction::ClearSelection => vec![Command::ClearSelection],
        UiAction::CycleScope => vec![Command::CycleScope { forward: true }],
        UiAction::EditSearch(value) => {
            state.search.clone_from(&value);
            vec![Command::SetFilterField {
                field: FilterField::Search,
                value,
            }]
        }
        // Begin snapshots once; refocusing during an edit must not move the snapshot.
        UiAction::FocusTags if session.editing_filter() => vec![],
        UiAction::FocusTags => vec![Command::BeginFilterEdit],
        UiAction::EditTags(value) => {
            state.tags.clone_from(&value);
            vec![Command::SetFilterField {
                field: FilterField::Expression,
                value,
            }]
        }
        UiAction::ApplyTags => vec![Command::ApplyFilterEdit],
        UiAction::CancelTags => vec![Command::CancelFilterEdit],
        UiAction::RunSelected => vec![Command::ReviewSelection],
        UiAction::RunThis => state
            .focused
            .clone()
            .map(|key| vec![Command::ReviewNode { key }])
            .unwrap_or_default(),
        UiAction::RerunFailed => vec![Command::ReviewFailed],
        UiAction::ConfirmRun => vec![Command::ConfirmRun],
        UiAction::CloseReview => vec![Command::CloseReview],
        UiAction::Cancel => vec![Command::RequestCancel],
        UiAction::ConfirmCancel => vec![Command::ConfirmCancel],
        UiAction::DismissCancel => vec![Command::DismissCancel],
        UiAction::Refresh => vec![Command::Refresh],
        UiAction::SelectTab(tab) => {
            state.tab = tab;
            vec![]
        }
        UiAction::CloseWindow => vec![Command::Quit],
    }
}

/// Apply a front-end effect to view state; returns the notice text for `Notify`.
/// Engine effects are not view state and are ignored here.
pub fn route_view(state: &mut GuiState, effect: &Effect) -> Option<String> {
    match effect {
        Effect::Notify(notice) => return Some(notice_text(notice)),
        Effect::RunStarted | Effect::ShowOutput => state.tab = Tab::Output,
        Effect::RunEnded => state.tab = Tab::Results,
        Effect::Exit => state.close_requested = true,
        // No environment picker in the GUI yet (ADR 0002 D10).
        Effect::PromptEnvironment => {}
        Effect::StatusChanged { .. }
        | Effect::Start(_)
        | Effect::Cancel
        | Effect::Refresh { .. }
        | Effect::ScanHistory { .. }
        | Effect::LoadRun { .. }
        | Effect::RecordRun { .. }
        | Effect::UpdateRunMeta { .. }
        | Effect::DeleteRuns { .. }
        | Effect::SaveState { .. }
        | Effect::DiscoverEnvironments(_)
        | Effect::ProbeEnvironments(_)
        | Effect::CheckEnvironment { .. } => {}
    }
    None
}

/// Whether Apply is enabled: the draft filter compiles.
pub fn apply_enabled(session: &Session) -> bool {
    session.filter_error().is_none()
}

/// "✓ p  ✗ f  ↷ s / total · 12.3s"
pub fn progress_text(session: &Session, now: Instant) -> String {
    let (passed, failed, skipped, total) = session.progress();
    let elapsed = session.elapsed(now).as_secs_f64();
    format!("✓ {passed}  ✗ {failed}  ↷ {skipped} / {total} · {elapsed:.1}s")
}

/// The run phase, or once idle the last run's verdict, as a word for the status bar.
pub fn phase_text(session: &Session) -> &'static str {
    match session.run().phase {
        RunPhase::Idle if session.refreshing() => "Refreshing",
        RunPhase::Launching => "Starting",
        RunPhase::Running => "Running",
        RunPhase::Idle => match session.run().verdict() {
            Verdict::Cancelled => "Cancelled",
            Verdict::ExecutionError => "Execution error",
            Verdict::Failed => "Failed",
            Verdict::Passed => "Passed",
            Verdict::Idle | Verdict::Running => "Idle",
        },
    }
}

/// A status colour role; the renderer picks the colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Pass,
    Fail,
    Skip,
    Running,
    Idle,
}

/// A running test shows as running; otherwise its status, else idle.
pub fn status_role(status: Option<Status>, running: bool) -> Role {
    match (running, status) {
        (true, _) => Role::Running,
        (false, Some(Status::Pass)) => Role::Pass,
        (false, Some(Status::Fail)) => Role::Fail,
        (false, Some(Status::Skip)) => Role::Skip,
        (false, None) => Role::Idle,
    }
}

/// A node's role: its test's, or for a group the most important of its tests'
/// (running, then fail, then pass/skip once every test has a status).
pub fn node_role(session: &Session, node: &Node) -> Role {
    let running = session.running_test();
    let roles: Vec<Role> = node
        .tests
        .iter()
        .map(|&test| status_role(session.status_of(test), running == Some(test)))
        .collect();
    if roles.contains(&Role::Running) {
        Role::Running
    } else if roles.contains(&Role::Fail) {
        Role::Fail
    } else if roles.is_empty() || roles.contains(&Role::Idle) {
        Role::Idle
    } else if roles.contains(&Role::Pass) {
        Role::Pass
    } else {
        Role::Skip
    }
}

/// Selection state of a node's checkbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// Every test below is selected.
    All,
    /// Some are.
    Partial,
    /// None is.
    Empty,
}

pub fn check_of(session: &Session, node: &Node) -> Check {
    match session.selected_in(node) {
        0 => Check::Empty,
        n if n == node.tests.len() => Check::All,
        _ => Check::Partial,
    }
}

/// One visible tree row, ready to render.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRow {
    pub key: String,
    pub depth: usize,
    pub kind: NodeKind,
    pub expandable: bool,
    pub expanded: bool,
    /// Leading test-case code, e.g. `T01-TC02`; empty when none.
    pub code: String,
    /// The readable rest of the label.
    pub title: String,
    pub check: Check,
    pub role: Role,
    pub focused: bool,
}

/// The view model of visible row `row`.
pub fn tree_row(session: &Session, state: &GuiState, row: usize) -> Option<TreeRow> {
    let tree = session.tree();
    let node = tree.row(row)?;
    let (code, title) = split_label(node);
    Some(TreeRow {
        key: node.key.clone(),
        depth: node.depth,
        kind: node.kind,
        expandable: node.kind != NodeKind::Test,
        expanded: tree.expanded().contains(&node.key),
        code: code.into(),
        title: title.into(),
        check: check_of(session, node),
        role: node_role(session, node),
        focused: state.focused.as_deref() == Some(node.key.as_str()),
    })
}

/// Every visible row.
pub fn tree_rows(session: &Session, state: &GuiState) -> Vec<TreeRow> {
    (0..session.tree().visible().len())
        .filter_map(|row| tree_row(session, state, row))
        .collect()
}

/// `(code, title)` as core annotated the label.
pub fn split_label(node: &Node) -> (&str, &str) {
    let label = node.label.as_str();
    let code = label.get(..node.code_end).unwrap_or("");
    let title = label.get(node.title_start..).unwrap_or(label);
    (code, title)
}

/// The focused node, wherever it is in the tree.
pub fn focused_node<'a>(session: &'a Session, state: &GuiState) -> Option<&'a Node> {
    let key = state.focused.as_deref()?;
    session.tree().nodes().iter().find(|node| node.key == key)
}

/// The focused test's project index, when a test node is focused.
pub fn focused_test(session: &Session, state: &GuiState) -> Option<usize> {
    focused_node(session, state)
        .filter(|node| node.kind == NodeKind::Test)
        .and_then(|node| node.tests.first().copied())
}

/// Header line: root, counts, scope, warnings.
pub fn header_text(session: &Session) -> String {
    let project = session.project();
    let tests = project.tests.len();
    let suites = project.suites.len();
    let warnings = project.warnings.len();
    format!(
        "{} · {tests} test{} in {suites} suite{} · scope: {} · {warnings} warning{}",
        project.root.display(),
        plural(tests),
        plural(suites),
        session.scope(),
        plural(warnings),
    )
}

/// The confirmation sheet's content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewView {
    pub title: String,
    pub lines: Vec<String>,
    /// `plan.command_display()`, when there is a plan.
    pub command: Option<String>,
    /// Why the run cannot start.
    pub blocked: Option<String>,
}

pub fn review_view(review: &Review) -> ReviewView {
    let title = match &review.target {
        Some(target) => format!("Run {}", target.label),
        None => "Run selection".into(),
    };
    match &review.plan {
        Ok(plan) => {
            let tests = plan.test_ids.len();
            let scope = match &review.target {
                Some(_) => "exactly these tests".to_string(),
                None => plan.scope.to_string(),
            };
            ReviewView {
                title,
                lines: vec![
                    format!("{tests} test{}", plural(tests)),
                    format!("Scope: {scope}"),
                ],
                command: Some(plan.command_display()),
                blocked: None,
            }
        }
        Err(ReviewBlocked::InvalidFilter(error)) => ReviewView {
            title,
            lines: vec![],
            command: None,
            blocked: Some(format!("Fix the tag expression first: {error}")),
        },
        Err(ReviewBlocked::Plan(error)) => ReviewView {
            title,
            lines: vec![],
            command: None,
            blocked: Some(error.clone()),
        },
    }
}

/// One results row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultRow {
    pub name: String,
    pub role: Role,
    pub message: String,
}

pub fn result_rows(session: &Session) -> Vec<ResultRow> {
    session
        .run()
        .results
        .iter()
        .map(|result| ResultRow {
            name: result.long_name.clone(),
            role: status_role(Some(result.status), false),
            message: result.message.clone(),
        })
        .collect()
}

/// GUI wording for every core notice.
pub fn notice_text(notice: &Notice) -> String {
    match notice {
        Notice::SelectionChanged {
            selected,
            selected_matching,
        } => format!("{selected} selected · {selected_matching} matching"),
        Notice::CollapsedAll => "Collapsed every group".into(),
        Notice::ExpandedAll => "Expanded every group".into(),
        Notice::FiltersApplied {
            matching,
            selected_matching,
        } => format!("Filters applied · {matching} matching · {selected_matching} selected"),
        Notice::FiltersCancelled => "Filter changes cancelled".into(),
        Notice::FilterInvalidForApply => "Fix the tag expression before applying".into(),
        Notice::Review { tests } => {
            format!("Review {tests} test{} before starting", plural(*tests))
        }
        Notice::FilterInvalidForRun { error } => format!("Fix the tag expression first: {error}"),
        Notice::PlanFailed { error } => format!("Cannot plan the run: {error}"),
        Notice::RunAlreadyActive => "A run is already active".into(),
        Notice::WaitForActiveRun => "Wait for the active run to finish".into(),
        Notice::NothingToRun { label } => format!("Nothing to run for {label}"),
        Notice::NoResultToRerun => "No result to rerun".into(),
        Notice::ResultNotAssociated { label } => {
            format!("{label} is not uniquely associated with a source test")
        }
        Notice::NoFailuresToRerun => "No associated failed tests to rerun".into(),
        Notice::NoPreviousRun => "No previous run".into(),
        Notice::Launching => "Starting Robot Framework…".into(),
        Notice::Cancelling { quit: false } => "Stopping the run…".into(),
        Notice::Cancelling { quit: true } => "Stopping the run, then closing…".into(),
        Notice::CancelFailed { error } => format!("Could not stop the run: {error}"),
        Notice::StartFailed { error } => format!("Cannot start the run: {error}"),
        Notice::StartCancelled => "Start cancelled".into(),
        Notice::StartLost => "The start task ended unexpectedly".into(),
        Notice::RunLost => "The run ended unexpectedly".into(),
        Notice::RunFinished(RunOutcome::Cancelled) => "Run cancelled".into(),
        Notice::RunFinished(RunOutcome::ReconciliationFailed) => {
            "Run finished; results could not be read".into()
        }
        Notice::RunFinished(RunOutcome::Failures) => "Run finished with failures".into(),
        Notice::RunFinished(RunOutcome::Passed) => "Run passed".into(),
        Notice::Refreshing => "Refreshing project…".into(),
        Notice::Refreshed { tests, elapsed } => format!(
            "Refreshed · {tests} test{} in {:.0} ms",
            plural(*tests),
            elapsed.as_secs_f64() * 1000.0
        ),
        Notice::RefreshFailed { error } => format!("Refresh failed: {error}"),
        // Environments, history and project state are not in the GUI yet (ADR 0002 D10);
        // without `Session::restore` the GUI never receives these.
        Notice::EnvironmentSelected { name, .. } => format!("Using {name}"),
        Notice::EnvironmentWithoutRobot { name } => format!("{name} has no Robot Framework"),
        Notice::EnvironmentLocked => "Wait for the active run to finish".into(),
        Notice::EnvironmentsRefreshed { found } => {
            format!("Found {found} environment{}", plural(*found))
        }
        Notice::EnvironmentDefaultNotFound { default } => {
            format!("environments.default \"{default}\" matches no environment; it is ignored")
        }
        Notice::ResultsReset => "Results reset".into(),
        Notice::MergeNeedsTwoRuns => "Choose at least two runs to merge".into(),
        Notice::RunUnavailable { id, reason } => format!("Run {id} is unavailable: {reason}"),
        Notice::RunsDeleted { count, .. } => format!("Deleted {count} run{}", plural(*count)),
        Notice::RunPinned { pinned } => if *pinned {
            "Run pinned"
        } else {
            "Run unpinned"
        }
        .into(),
        Notice::HistoryFailed { error } => format!("Cannot read the run history: {error}"),
        Notice::StateUnreadable { error } => format!("Project state ignored: {error}"),
        Notice::StateSaveFailed { error } => format!("Cannot save project state: {error}"),
        Notice::ProjectConfigIgnored { path } => format!("{} is ignored", path.display()),
    }
}

pub fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// The status pill: the phase word with its colour role.
pub fn phase_role(session: &Session) -> Role {
    match session.run().phase {
        RunPhase::Launching | RunPhase::Running => Role::Running,
        RunPhase::Idle if session.refreshing() => Role::Running,
        RunPhase::Idle => match session.run().verdict() {
            Verdict::Passed => Role::Pass,
            Verdict::Failed | Verdict::ExecutionError => Role::Fail,
            Verdict::Cancelled => Role::Skip,
            Verdict::Idle | Verdict::Running => Role::Idle,
        },
    }
}

/// The run dashboard's numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunStats {
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    /// Planned tests (or, once finished, reported results).
    pub total: usize,
    pub done: usize,
    pub remaining: usize,
    pub elapsed: Duration,
    /// Linear estimate of the time left, while running and once a test finished.
    pub eta: Option<Duration>,
    /// Passed share of the finished tests, 0–1.
    pub pass_rate: Option<f32>,
}

impl RunStats {
    /// Finished share of the plan, 0–1.
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.
        } else {
            (self.done as f32 / self.total as f32).min(1.)
        }
    }
}

pub fn run_stats(session: &Session, now: Instant) -> RunStats {
    let (passed, failed, skipped, planned) = session.progress();
    let done = passed + failed + skipped;
    let total = planned.max(done);
    let remaining = total - done;
    let elapsed = session.elapsed(now);
    let eta = (session.run().active() && done > 0 && remaining > 0)
        .then(|| elapsed.mul_f64(remaining as f64 / done as f64));
    let pass_rate = (done > 0).then(|| passed as f32 / done as f32);
    RunStats {
        passed,
        failed,
        skipped,
        total,
        done,
        remaining,
        elapsed,
        eta,
        pass_rate,
    }
}

/// "850 ms", "4.2 s", "1 m 05 s", "1 h 02 m".
pub fn duration_text(duration: Duration) -> String {
    let secs = duration.as_secs_f64();
    if secs < 1. {
        format!("{:.0} ms", secs * 1000.)
    } else if secs < 60. {
        format!("{secs:.1} s")
    } else if secs < 3600. {
        let secs = secs as u64;
        format!("{} m {:02} s", secs / 60, secs % 60)
    } else {
        let mins = secs as u64 / 60;
        format!("{} h {:02} m", mins / 60, mins % 60)
    }
}

/// Test project index to its tree key, for tests the tree shows.
pub fn test_keys(session: &Session) -> HashMap<usize, String> {
    session
        .tree()
        .nodes()
        .iter()
        .filter(|node| node.kind == NodeKind::Test)
        .filter_map(|node| Some((*node.tests.first()?, node.key.clone())))
        .collect()
}

/// One planned test on the dashboard grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    pub test: usize,
    /// Tree key, when the tree shows the test (clicking focuses it).
    pub key: Option<String>,
    pub name: String,
    pub role: Role,
}

/// The active or last plan's tests in source (execution) order.
pub fn test_tiles(session: &Session, keys: &HashMap<usize, String>) -> Vec<Tile> {
    let planned = &session.run().planned;
    if planned.is_empty() {
        return vec![];
    }
    let running = session.running_test();
    session
        .project()
        .tests
        .iter()
        .enumerate()
        .filter(|(_, test)| planned.contains(&test.id))
        .map(|(index, test)| Tile {
            test: index,
            key: keys.get(&index).cloned(),
            name: format!("{} · {}", test.suite_name, test.name),
            role: status_role(session.status_of(index), running == Some(index)),
        })
        .collect()
}

/// The test Robot is executing now, as `(name, suite)`.
pub fn now_running(session: &Session) -> Option<(String, String)> {
    let test = &session.project().tests[session.running_test()?];
    Some((test.name.clone(), test.suite_name.clone()))
}

/// One failed test in the live failures feed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub key: Option<String>,
    pub name: String,
    pub suite: String,
    /// Robot's failure message once output.xml is read.
    pub message: String,
}

/// Failed tests of the active or last run: provisional while running, final
/// after; failed results core could not associate with a source test last.
pub fn failures(session: &Session, keys: &HashMap<usize, String>) -> Vec<Failure> {
    let run = session.run();
    let mut list: Vec<Failure> = session
        .project()
        .tests
        .iter()
        .enumerate()
        .filter(|(index, _)| session.status_of(*index) == Some(Status::Fail))
        .map(|(index, test)| Failure {
            key: keys.get(&index).cloned(),
            name: test.name.clone(),
            suite: test.suite_name.clone(),
            message: run
                .result_by_id
                .get(&test.id)
                .map(|&i| run.results[i].message.clone())
                .unwrap_or_default(),
        })
        .collect();
    list.extend(
        run.results
            .iter()
            .enumerate()
            .filter(|(i, result)| {
                result.status == Status::Fail && session.result_test_id(*i).is_none()
            })
            .map(|(_, result)| Failure {
                key: None,
                name: result.name.clone(),
                suite: result
                    .long_name
                    .strip_suffix(&result.name)
                    .unwrap_or_default()
                    .trim_end_matches('.')
                    .to_string(),
                message: result.message.clone(),
            }),
    );
    list
}

/// Robot's artifacts of the last finished run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artifacts {
    pub dir: PathBuf,
    pub log: PathBuf,
    pub report: PathBuf,
    pub output: PathBuf,
}

pub fn artifacts(session: &Session) -> Option<Artifacts> {
    let run = session.run();
    if run.active() {
        return None;
    }
    let dir = run.last_plan.as_ref()?.output_dir.clone();
    Some(Artifacts {
        log: dir.join("log.html"),
        report: dir.join("report.html"),
        output: dir.join("output.xml"),
        dir,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use robotrun_core::{
        config::Config,
        discovery,
        execution::results::{RunResults, TestResult},
        protocol::{CoreEvent, Operator},
    };
    use std::{
        path::{Path, PathBuf},
        time::Duration,
    };

    fn demo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo")
    }
    fn session() -> Session {
        Session::new(
            discovery::discover(&demo(), true).unwrap(),
            Config::default(),
            true,
        )
    }
    fn node(session: &Session, kind: NodeKind) -> Node {
        session
            .tree()
            .nodes()
            .iter()
            .find(|node| node.kind == kind)
            .unwrap()
            .clone()
    }

    #[test]
    fn every_ui_action_maps_to_its_commands() {
        let session = session();
        let key = || "k".to_string();
        let mut state = GuiState::new(&session);
        let cases = [
            (
                UiAction::ToggleCheckbox { key: key() },
                vec![Command::ToggleSelection { key: key() }],
            ),
            (
                UiAction::ToggleExpand { key: key() },
                vec![Command::ToggleExpanded { key: key() }],
            ),
            (UiAction::ExpandAll, vec![Command::ExpandAll]),
            (UiAction::CollapseAll, vec![Command::CollapseAll]),
            (
                UiAction::SelectAllMatching,
                vec![Command::SelectAllMatching],
            ),
            (UiAction::ClearSelection, vec![Command::ClearSelection]),
            (
                UiAction::CycleScope,
                vec![Command::CycleScope { forward: true }],
            ),
            (
                UiAction::EditSearch("login".into()),
                vec![Command::SetFilterField {
                    field: FilterField::Search,
                    value: "login".into(),
                }],
            ),
            (UiAction::FocusTags, vec![Command::BeginFilterEdit]),
            (
                UiAction::EditTags("smoke AND".into()),
                vec![Command::SetFilterField {
                    field: FilterField::Expression,
                    value: "smoke AND".into(),
                }],
            ),
            (UiAction::ApplyTags, vec![Command::ApplyFilterEdit]),
            (UiAction::CancelTags, vec![Command::CancelFilterEdit]),
            (UiAction::RunSelected, vec![Command::ReviewSelection]),
            (UiAction::RunThis, vec![]),
            (UiAction::RerunFailed, vec![Command::ReviewFailed]),
            (UiAction::ConfirmRun, vec![Command::ConfirmRun]),
            (UiAction::CloseReview, vec![Command::CloseReview]),
            (UiAction::Cancel, vec![Command::RequestCancel]),
            (UiAction::ConfirmCancel, vec![Command::ConfirmCancel]),
            (UiAction::DismissCancel, vec![Command::DismissCancel]),
            (UiAction::Refresh, vec![Command::Refresh]),
            (UiAction::SelectTab(Tab::Results), vec![]),
            (UiAction::CloseWindow, vec![Command::Quit]),
            (UiAction::ClickNode { key: key() }, vec![]),
            (UiAction::RunThis, vec![Command::ReviewNode { key: key() }]),
        ];
        for (action, expected) in cases {
            let label = format!("{action:?}");
            assert_eq!(
                map_action(&mut state, action, &session),
                expected,
                "{label}"
            );
        }
        assert_eq!(state.tab, Tab::Results);
        assert_eq!(state.focused.as_deref(), Some("k"));
        assert_eq!(state.search, "login");
        assert_eq!(state.tags, "smoke AND");
    }

    #[test]
    fn focusing_the_tags_box_during_an_edit_sends_nothing() {
        let mut session = session();
        let mut state = GuiState::new(&session);
        session.apply(Command::BeginFilterEdit, Instant::now());
        assert!(map_action(&mut state, UiAction::FocusTags, &session).is_empty());
    }

    #[test]
    fn apply_is_enabled_only_for_a_valid_expression() {
        let mut session = session();
        assert!(apply_enabled(&session));
        for (expression, valid) in [("smoke", true), ("smoke AND", false), ("(a OR b", false)] {
            session.apply(
                Command::SetFilterField {
                    field: FilterField::Expression,
                    value: expression.into(),
                },
                Instant::now(),
            );
            assert_eq!(apply_enabled(&session), valid, "{expression}");
        }
        session.apply(Command::AppendOperator(Operator::Close), Instant::now());
        assert!(apply_enabled(&session));
    }

    #[test]
    fn cancel_tags_resyncs_the_inputs_from_the_restored_filter() {
        let mut session = session();
        let mut state = GuiState::new(&session);
        for action in [
            UiAction::FocusTags,
            UiAction::EditTags("smoke".into()),
            UiAction::CancelTags,
        ] {
            for command in map_action(&mut state, action, &session) {
                session.apply(command, Instant::now());
            }
        }
        assert_eq!(state.tags, "smoke");
        state.sync_filter(&session);
        assert_eq!(state.tags, "");
    }

    #[test]
    fn progress_text_counts_and_times_the_run() {
        let mut session = session();
        assert_eq!(
            progress_text(&session, Instant::now()),
            "✓ 0  ✗ 0  ↷ 0 / 0 · 0.0s"
        );
        let suite = node(&session, NodeKind::Suite);
        session.apply(
            Command::ToggleSelection {
                key: suite.key.clone(),
            },
            Instant::now(),
        );
        session.apply(Command::ReviewSelection, Instant::now());
        let start = Instant::now();
        session.apply(Command::ConfirmRun, start);
        let ids: Vec<_> = suite
            .tests
            .iter()
            .map(|&i| session.project().tests[i].clone())
            .collect();
        let status = [Status::Pass, Status::Fail, Status::Skip];
        let results = ids
            .iter()
            .enumerate()
            .map(|(i, test)| TestResult {
                name: test.name.clone(),
                long_name: format!("{}.{}", test.suite_name, test.name),
                source: Some(test.path.clone()),
                line: Some(test.start_line),
                status: status[i % 3],
                message: String::new(),
                start: None,
                elapsed: None,
            })
            .collect::<Vec<_>>();
        let passed = results.iter().filter(|r| r.status == Status::Pass).count();
        let failed = results.iter().filter(|r| r.status == Status::Fail).count();
        let skipped = results.iter().filter(|r| r.status == Status::Skip).count();
        assert_eq!(
            progress_text(&session, start + Duration::from_millis(1250)),
            format!("✓ 0  ✗ 0  ↷ 0 / {} · 1.2s", ids.len())
        );
        session.handle(CoreEvent::Launched, start);
        session.handle(
            CoreEvent::Finished {
                code: Some(1),
                cancelled: false,
                elapsed: Duration::from_millis(12_345),
                results: Ok(RunResults {
                    tests: results,
                    ..Default::default()
                }),
            },
            start,
        );
        assert_eq!(
            progress_text(&session, Instant::now()),
            format!(
                "✓ {passed}  ✗ {failed}  ↷ {skipped} / {} · 12.3s",
                ids.len()
            )
        );
        // Once idle, the status bar shows the run's verdict (one result failed).
        assert_eq!(phase_text(&session), "Failed");
    }

    #[test]
    fn status_roles_map_statuses_and_running() {
        assert_eq!(status_role(Some(Status::Pass), false), Role::Pass);
        assert_eq!(status_role(Some(Status::Fail), false), Role::Fail);
        assert_eq!(status_role(Some(Status::Skip), false), Role::Skip);
        assert_eq!(status_role(None, false), Role::Idle);
        assert_eq!(status_role(None, true), Role::Running);
        assert_eq!(status_role(Some(Status::Fail), true), Role::Running);
    }

    #[test]
    fn tree_row_checkbox_is_all_some_or_none() {
        let mut session = session();
        let suite = node(&session, NodeKind::Suite);
        let test_key = session
            .tree()
            .nodes()
            .iter()
            .find(|n| n.kind == NodeKind::Test && n.tests == suite.tests[..1])
            .unwrap()
            .key
            .clone();
        let state = GuiState::default();
        let row = |session: &Session| {
            let row = session.tree().row_of(&suite.key).unwrap();
            tree_row(session, &state, row).unwrap()
        };
        assert_eq!(row(&session).check, Check::Empty);
        session.apply(Command::ToggleSelection { key: test_key }, Instant::now());
        assert_eq!(row(&session).check, Check::Partial);
        session.apply(
            Command::ToggleSelection {
                key: suite.key.clone(),
            },
            Instant::now(),
        );
        assert_eq!(row(&session).check, Check::All);
        assert!(row(&session).expandable && row(&session).expanded);
        assert_eq!(row(&session).role, Role::Idle);
    }

    #[test]
    fn tree_rows_follow_core_visible_nodes_and_split_codes() {
        let session = session();
        let state = GuiState {
            focused: Some(session.tree().row(0).unwrap().key.clone()),
            ..GuiState::default()
        };
        let rows = tree_rows(&session, &state);
        let keys: Vec<_> = session
            .tree()
            .visible()
            .iter()
            .map(|&i| session.tree().nodes()[i].key.clone())
            .collect();
        assert_eq!(rows.iter().map(|r| r.key.clone()).collect::<Vec<_>>(), keys);
        assert!(rows[0].focused && !rows[1].focused);
        let coded = session
            .tree()
            .nodes()
            .iter()
            .find(|n| n.code_end > 0)
            .expect("the demo has coded tests");
        let (code, title) = split_label(coded);
        assert!(!code.is_empty() && !title.is_empty());
        assert!(coded.label.starts_with(code) && coded.label.ends_with(title));
    }

    #[test]
    fn route_view_switches_tabs_and_closes_on_exit() {
        let mut state = GuiState::default();
        assert_eq!(route_view(&mut state, &Effect::RunStarted), None);
        assert_eq!(state.tab, Tab::Output);
        route_view(&mut state, &Effect::RunEnded);
        assert_eq!(state.tab, Tab::Results);
        route_view(&mut state, &Effect::ShowOutput);
        assert_eq!(state.tab, Tab::Output);
        assert!(!state.close_requested);
        route_view(&mut state, &Effect::Exit);
        assert!(state.close_requested);
        assert_eq!(
            route_view(&mut state, &Effect::Notify(Notice::Refreshing)).as_deref(),
            Some("Refreshing project…")
        );
    }

    #[test]
    fn every_notice_has_gui_text() {
        let error = || "boom".to_string();
        let label = || "T01".to_string();
        let notices = [
            Notice::SelectionChanged {
                selected: 2,
                selected_matching: 1,
            },
            Notice::CollapsedAll,
            Notice::ExpandedAll,
            Notice::FiltersApplied {
                matching: 3,
                selected_matching: 1,
            },
            Notice::FiltersCancelled,
            Notice::FilterInvalidForApply,
            Notice::Review { tests: 1 },
            Notice::FilterInvalidForRun { error: error() },
            Notice::PlanFailed { error: error() },
            Notice::RunAlreadyActive,
            Notice::WaitForActiveRun,
            Notice::NothingToRun { label: label() },
            Notice::NoResultToRerun,
            Notice::ResultNotAssociated { label: label() },
            Notice::NoFailuresToRerun,
            Notice::NoPreviousRun,
            Notice::Launching,
            Notice::Cancelling { quit: false },
            Notice::Cancelling { quit: true },
            Notice::CancelFailed { error: error() },
            Notice::StartFailed { error: error() },
            Notice::StartCancelled,
            Notice::StartLost,
            Notice::RunLost,
            Notice::RunFinished(RunOutcome::Cancelled),
            Notice::RunFinished(RunOutcome::ReconciliationFailed),
            Notice::RunFinished(RunOutcome::Failures),
            Notice::RunFinished(RunOutcome::Passed),
            Notice::Refreshing,
            Notice::Refreshed {
                tests: 2,
                elapsed: Duration::from_millis(5),
            },
            Notice::RefreshFailed { error: error() },
        ];
        let texts: Vec<_> = notices.iter().map(notice_text).collect();
        for (notice, text) in notices.iter().zip(&texts) {
            assert!(!text.is_empty(), "{notice:?}");
        }
        let unique: std::collections::HashSet<_> = texts.iter().collect();
        assert_eq!(unique.len(), texts.len(), "each notice reads differently");
        for (notice, text) in notices.iter().zip(&texts) {
            let carries = |part: &str| text.contains(part);
            match notice {
                Notice::FilterInvalidForRun { .. }
                | Notice::PlanFailed { .. }
                | Notice::CancelFailed { .. }
                | Notice::StartFailed { .. }
                | Notice::RefreshFailed { .. } => assert!(carries("boom"), "{text}"),
                Notice::NothingToRun { .. } | Notice::ResultNotAssociated { .. } => {
                    assert!(carries("T01"), "{text}")
                }
                _ => {}
            }
        }
        assert_eq!(texts[6], "Review 1 test before starting");
        assert_eq!(texts[29], "Refreshed · 2 tests in 5 ms");
    }

    #[test]
    fn review_view_shows_the_plan_or_why_it_is_blocked() {
        let mut session = session();
        let suite = node(&session, NodeKind::Suite);
        session.apply(
            Command::ToggleSelection {
                key: suite.key.clone(),
            },
            Instant::now(),
        );
        session.apply(Command::ReviewSelection, Instant::now());
        let review = session.review().unwrap();
        let view = review_view(review);
        let plan = review.plan.as_ref().unwrap();
        assert_eq!(view.command, Some(plan.command_display()));
        assert_eq!(view.lines[0], format!("{} tests", suite.tests.len()));
        assert!(view.blocked.is_none());
        session.apply(Command::CloseReview, Instant::now());
        session.apply(
            Command::SetFilterField {
                field: FilterField::Expression,
                value: "NOT".into(),
            },
            Instant::now(),
        );
        session.apply(Command::ReviewSelection, Instant::now());
        let view = review_view(session.review().unwrap());
        assert!(view.command.is_none());
        assert!(view.blocked.unwrap().starts_with("Fix the tag expression"));
    }

    /// Run suite T01's tests to the end with statuses pass, fail, skip, pass…
    fn finished_run() -> (Session, Node, Instant) {
        let mut session = session();
        let suite = node(&session, NodeKind::Suite);
        session.apply(
            Command::ToggleSelection {
                key: suite.key.clone(),
            },
            Instant::now(),
        );
        session.apply(Command::ReviewSelection, Instant::now());
        let start = Instant::now();
        session.apply(Command::ConfirmRun, start);
        session.handle(CoreEvent::Launched, start);
        let status = [Status::Pass, Status::Fail, Status::Skip];
        let results = suite
            .tests
            .iter()
            .enumerate()
            .map(|(i, &t)| {
                let test = &session.project().tests[t];
                TestResult {
                    name: test.name.clone(),
                    long_name: format!("{}.{}", test.suite_name, test.name),
                    source: Some(test.path.clone()),
                    line: Some(test.start_line),
                    status: status[i % 3],
                    message: if i % 3 == 1 {
                        "boom".into()
                    } else {
                        String::new()
                    },
                }
            })
            .collect();
        session.handle(
            CoreEvent::Finished {
                code: Some(1),
                cancelled: false,
                elapsed: Duration::from_secs(8),
                results: Ok(RunResults { tests: results }),
            },
            start,
        );
        (session, suite, start)
    }

    #[test]
    fn run_stats_count_and_estimate() {
        let session = session();
        let idle = run_stats(&session, Instant::now());
        assert_eq!(
            (idle.total, idle.done, idle.eta, idle.pass_rate),
            (0, 0, None, None)
        );
        assert_eq!(idle.fraction(), 0.);
        assert_eq!(phase_role(&session), Role::Idle);

        let (session, suite, _) = finished_run();
        let stats = run_stats(&session, Instant::now());
        let n = suite.tests.len();
        assert_eq!(stats.total, n);
        assert_eq!(stats.done, n);
        assert_eq!(stats.remaining, 0);
        assert_eq!(stats.passed + stats.failed + stats.skipped, n);
        assert_eq!(stats.elapsed, Duration::from_secs(8));
        assert_eq!(stats.eta, None, "no estimate once finished");
        assert_eq!(stats.fraction(), 1.);
        let rate = stats.pass_rate.unwrap();
        assert!((rate - stats.passed as f32 / n as f32).abs() < 1e-6);
        assert_eq!(phase_role(&session), Role::Fail);
    }

    #[test]
    fn the_eta_scales_elapsed_time_by_the_remaining_share() {
        let mut session = session();
        let suite = node(&session, NodeKind::Suite);
        session.apply(
            Command::ToggleSelection {
                key: suite.key.clone(),
            },
            Instant::now(),
        );
        session.apply(Command::ReviewSelection, Instant::now());
        let start = Instant::now();
        session.apply(Command::ConfirmRun, start);
        session.handle(CoreEvent::Launched, start);
        let first = &session.project().tests[suite.tests[0]];
        let (suite_name, test_name) = (first.suite_name.clone(), first.name.clone());
        for line in ["=".repeat(78), suite_name, "=".repeat(78)] {
            session.handle(
                CoreEvent::Output {
                    stderr: false,
                    line,
                },
                start,
            );
        }
        session.handle(
            CoreEvent::Output {
                stderr: false,
                line: format!("{test_name:<46}| PASS |"),
            },
            start,
        );
        let stats = run_stats(&session, start + Duration::from_secs(2));
        assert_eq!(stats.done, 1);
        assert_eq!(phase_role(&session), Role::Running);
        let remaining = suite.tests.len() - 1;
        assert_eq!(stats.eta, Some(Duration::from_secs(2 * remaining as u64)));
        let keys = test_keys(&session);
        let tiles = test_tiles(&session, &keys);
        assert_eq!(tiles.len(), suite.tests.len());
        assert_eq!(tiles[0].role, Role::Pass);
        assert_eq!(tiles[1].role, Role::Running, "the next test is running");
        assert!(now_running(&session).is_some());
    }

    #[test]
    fn tiles_and_failures_follow_the_plan_in_source_order() {
        let (session, suite, _) = finished_run();
        let keys = test_keys(&session);
        assert_eq!(keys.len(), session.project().tests.len());
        let tiles = test_tiles(&session, &keys);
        assert_eq!(
            tiles.iter().map(|t| t.test).collect::<Vec<_>>(),
            suite.tests,
            "planned tests in source order"
        );
        assert_eq!(
            tiles.iter().map(|t| t.role).take(3).collect::<Vec<_>>(),
            [Role::Pass, Role::Fail, Role::Skip]
        );
        assert!(tiles.iter().all(|t| t.key.is_some()));
        let failures = failures(&session, &keys);
        let failed = tiles.iter().filter(|t| t.role == Role::Fail).count();
        assert_eq!(failures.len(), failed);
        assert!(
            failures
                .iter()
                .all(|f| f.message == "boom" && f.key.is_some())
        );
        assert!(now_running(&session).is_none());
        let artifacts = artifacts(&session).expect("a finished run has artifacts");
        assert_eq!(artifacts.log, artifacts.dir.join("log.html"));
        assert_eq!(artifacts.report, artifacts.dir.join("report.html"));
        assert_eq!(artifacts.output, artifacts.dir.join("output.xml"));
        assert!(super::artifacts(&self::session()).is_none());
    }

    #[test]
    fn durations_read_at_a_glance() {
        for (duration, text) in [
            (Duration::from_millis(850), "850 ms"),
            (Duration::from_millis(4_250), "4.2 s"),
            (Duration::from_secs(65), "1 m 05 s"),
            (Duration::from_secs(3_720), "1 h 02 m"),
        ] {
            assert_eq!(duration_text(duration), text);
        }
    }
}
