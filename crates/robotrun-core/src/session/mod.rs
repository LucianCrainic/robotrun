//! The synchronous, deterministic product state machine (no I/O, no clock reads).
//!
//! Each ADR 0002 feature keeps its commands, events and reads in its own
//! submodule (`environments`, `history`, `state`); this file dispatches to them.
pub use crate::protocol::{Command, CoreEvent, Effect, FilterField, Notice, Operator, RunOutcome};
use crate::{
    config::Config,
    environments::{ActiveEnvironment, DiscoveryInput, Environment},
    execution::{
        ExecutionPlan, PlanKind, Scope,
        progress::{ConsoleTest, ProgressTracker},
        results::{RunResults, Status, TestResult},
    },
    filter::{CompiledFilter, Filter},
    history::HistoryEntry,
    model::{Project, resolved_by_robot},
    state::ProjectState,
    tree::{Node, TestTree},
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

mod environments;
mod history;
mod live;
mod overrides;
mod state;

/// A run of something other than the selection: one test, one node, or the
/// failures of the last run. The selection is untouched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunTarget {
    pub label: String,
    pub ids: HashSet<String>,
    /// The run's scope in History when it says more than `label`: the
    /// review reads "Run 2 failed tests", the recorded run "rerun of 2
    /// failed tests" (a History row has no "Run" before it).
    record: Option<String>,
}
impl RunTarget {
    /// What History records as the run's scope (`RunMeta::scope`).
    pub fn recorded_label(&self) -> &str {
        self.record.as_deref().unwrap_or(&self.label)
    }
}

/// Why an open review has no plan to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewBlocked {
    InvalidFilter(String),
    Plan(String),
}

/// A run awaiting confirmation. A target fixes the scope to exactly its tests.
#[derive(Clone, Debug)]
pub struct Review {
    pub target: Option<RunTarget>,
    pub plan: Result<ExecutionPlan, ReviewBlocked>,
}

/// A pending "stop the run?" question; `quit` exits once the run has stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CancelPrompt {
    pub quit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunPhase {
    Idle,
    /// Confirmed; the engine is starting the process.
    Launching,
    Running,
}

/// The headline state of the active or most recent run, as every front-end shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Running,
    Cancelled,
    /// Reconciliation failed, or Robot ended without an exit code or with one
    /// above 250 (Robot's own error and interruption codes).
    ExecutionError,
    /// No run yet.
    Idle,
    Failed,
    Passed,
}

/// The active or most recent run.
#[derive(Debug)]
pub struct RunState {
    pub phase: RunPhase,
    pub started: Option<Instant>,
    /// Final duration; while active use `Session::elapsed`.
    pub elapsed: Duration,
    pub exit_code: Option<i32>,
    pub cancelled: bool,
    pub quit_after_cancel: bool,
    /// `(stderr, line)`, newest last.
    pub logs: VecDeque<(bool, String)>,
    /// A stream's unfinished last line `(stderr, text)`, shown after `logs`
    /// until the line completes: during a run, the running test's name.
    pub pending: Option<(bool, String)>,
    pub results: Vec<TestResult>,
    /// Test id to the index of its uniquely associated result.
    pub result_by_id: HashMap<String, usize>,
    pub result_error: Option<String>,
    pub last_plan: Option<ExecutionPlan>,
    /// Provisional statuses read from the console during the active run.
    pub live: HashMap<String, Status>,
    /// The statuses in `live`, in the order the tests finished.
    finished: Vec<Status>,
    /// Test ids of the active or most recent plan.
    pub planned: HashSet<String>,
    /// Results shown before this run for tests it does not run, by test id:
    /// rerunning a few tests keeps the rest of the explorer as it was, until
    /// `ResetResults` clears the results. When the run ends without readable
    /// results, also what the console reported of the tests it did run.
    pub carried: HashMap<String, TestResult>,
    /// The run merges a chain of automatic reruns, whose results are the
    /// carried ones: they stay when the merge fails.
    merges_reruns: bool,
    tracker: ProgressTracker,
    /// Per result: the project test `result_by_id` maps to it.
    result_tests: Vec<Option<usize>>,
    /// Set for a run this session adopted rather than started (ADR 0003 D5).
    pub adoption: Option<live::Adoption>,
}
impl RunState {
    /// The run's verdict, most important first.
    pub fn verdict(&self) -> Verdict {
        if self.active() {
            Verdict::Running
        } else if self.cancelled {
            Verdict::Cancelled
        } else if self.result_error.is_some() {
            Verdict::ExecutionError
        } else if self.last_plan.is_none() && self.results.is_empty() {
            Verdict::Idle
        } else if self.last_plan.is_some() && self.exit_code.is_none_or(|code| code > 250) {
            Verdict::ExecutionError
        } else if self.results.iter().any(|r| r.status == Status::Fail) {
            Verdict::Failed
        } else {
            Verdict::Passed
        }
    }
    fn idle() -> Self {
        Self {
            phase: RunPhase::Idle,
            started: None,
            elapsed: Duration::ZERO,
            exit_code: None,
            cancelled: false,
            quit_after_cancel: false,
            logs: VecDeque::new(),
            pending: None,
            results: vec![],
            result_by_id: HashMap::new(),
            result_error: None,
            last_plan: None,
            live: HashMap::new(),
            finished: vec![],
            planned: HashSet::new(),
            carried: HashMap::new(),
            merges_reruns: false,
            tracker: ProgressTracker::default(),
            result_tests: vec![],
            adoption: None,
        }
    }
    pub fn active(&self) -> bool {
        self.phase != RunPhase::Idle
    }
}

/// What a front-end loaded before the session starts (ADR 0002 §3), passed
/// once to `Session::restore`.
#[derive(Clone, Debug, Default)]
pub struct Restore {
    /// Where `SaveState` writes; `None` never saves.
    pub state_path: Option<PathBuf>,
    pub state: ProjectState,
    /// Why the state file could not be read.
    pub state_warning: Option<String>,
    /// Environment discovery to start; `None` discovers nothing.
    pub discovery: Option<DiscoveryInput>,
    /// The project's own results folder (`ProjectState::results_dir`),
    /// resolved; `None`: the configuration's.
    pub results_dir: Option<PathBuf>,
    /// Startup notices to show (e.g. `ProjectConfigIgnored`).
    pub notices: Vec<Notice>,
    /// Why the configured `robot.command` may not run, when discovery picks
    /// the environment (`startup::discovery_picks_environment`): the front end
    /// checks the command at startup but does not put the outcome in
    /// `Project::warnings`, since a discovered environment usually runs
    /// instead. It becomes `environment_warning` only while runs use
    /// `robot.command` (resolution fell back to `PATH`).
    pub command_warning: Option<String>,
    /// Look for runs a previous RobotRun left running or unrecorded, and
    /// adopt one (ADR 0003 D5). The front-ends set it; embedders opt in.
    pub live_runs: bool,
}

/// The applied filter state restored when a filter edit is cancelled.
#[derive(Debug)]
struct FilterSnapshot {
    filter: Filter,
    compiled: CompiledFilter,
    matching: Vec<usize>,
    filter_error: Option<String>,
}

/// Everything a front-end shows besides its own view state (ADR 0001 D3).
#[derive(Debug)]
pub struct Session {
    project: Project,
    config: Config,
    respect_gitignore: bool,
    filter: Filter,
    compiled: CompiledFilter,
    filter_error: Option<String>,
    matching: Vec<usize>,
    snapshot: Option<FilterSnapshot>,
    selected: HashSet<String>,
    scope: Scope,
    tree: TestTree,
    review: Option<Review>,
    cancel_prompt: Option<CancelPrompt>,
    run: RunState,
    refreshing: bool,
    // History (`history.rs`)
    /// Newest first.
    history: Vec<HistoryEntry>,
    /// The viewed history entry; ignored while `view_live`.
    viewed: Option<history::ViewedRun>,
    /// The tree shows `run` (the session's own run, live while active) rather
    /// than a history entry: from `ConfirmRun` until `Finished` or another view.
    view_live: bool,
    /// `restore` was called: runs are recorded and retention applies.
    history_enabled: bool,
    /// The scope or target label of the run started last (its sidecar `scope`).
    run_label: String,
    /// Which automatic rerun of failures the run started last is: 0 for a
    /// run the user started, 1 for its first rerun, and so on.
    rerun_attempt: u32,
    /// Run ids of the current chain: the user's run, then each automatic
    /// rerun; merged into one run when the chain ends.
    rerun_chain: Vec<String>,
    /// Run overrides for the next run the user starts (`overrides.rs`).
    run_overrides: crate::overrides::Overrides,
    /// The run overrides the current chain took, for its automatic reruns.
    chain_overrides: crate::overrides::Overrides,
    // Live runs (`live.rs`)
    /// Running runs of the project this session does not watch.
    live_runs: Vec<crate::execution::live::LiveRun>,
    /// `Restore::live_runs`: this front-end can attach to runs.
    finds_live_runs: bool,
    /// The runs found when the project opened were adopted or finalized. A
    /// later refresh only lists what is in progress.
    recovered_live_runs: bool,
    /// The run `AdoptRun` was sent for, until `RunAdopted` or `AdoptFailed`.
    adopting: Option<PathBuf>,
    /// `FinalizeRun`s not answered yet, and how many recorded a run.
    finalizing: usize,
    recovered: usize,
    /// Entries inserted at `Finished` whose `RunRecorded` has not arrived, and
    /// the pin each was sent with.
    unrecorded: HashMap<String, bool>,
    /// Run ids awaiting `ConfirmDelete`.
    pending_delete: Option<Vec<String>>,
    /// Per run id: `UpdateRunMeta` effects not answered yet, and the pin the
    /// last one wrote (read-backs older than it are ignored).
    meta_updates: HashMap<String, (usize, bool)>,
    // Environments (`environments.rs`)
    environments: Vec<Environment>,
    environment: ActiveEnvironment,
    environment_warning: Option<String>,
    environment_selection: environments::Selection,
    /// Where the configuration keeps runs, for when the project's own results
    /// folder is taken back.
    configured_output_dir: PathBuf,
    // State (`state.rs`)
    state: ProjectState,
    state_path: Option<PathBuf>,
}

impl Session {
    pub const MAX_LOG_LINES: usize = 5_000;
    /// The most automatic reruns of failures a run gets.
    pub const MAX_RERUN_FAILED: u32 = 5;
    pub const MAX_LINE_CHARS: usize = 4_096;

    pub fn new(project: Project, config: Config, respect_gitignore: bool) -> Self {
        Self::with_filter(project, config, respect_gitignore, Filter::default())
    }
    /// An invalid `filter` is kept as the draft with its error; nothing is hidden.
    pub fn with_filter(
        project: Project,
        config: Config,
        respect_gitignore: bool,
        filter: Filter,
    ) -> Self {
        let (compiled, filter_error) = match filter.compile() {
            Ok(compiled) => (compiled, None),
            Err(err) => (CompiledFilter::default(), Some(err.to_string())),
        };
        let matching = compiled.matching(&project);
        let tree = TestTree::new(&project, &matching);
        let environment = environments::initial_environment(&config);
        let configured_output_dir = config.output_dir.clone();
        Self {
            project,
            config,
            respect_gitignore,
            filter,
            compiled,
            filter_error,
            matching,
            snapshot: None,
            selected: HashSet::new(),
            scope: Scope::SelectedMatching,
            tree,
            review: None,
            cancel_prompt: None,
            run: RunState::idle(),
            refreshing: false,
            history: vec![],
            viewed: None,
            view_live: true,
            history_enabled: false,
            run_label: String::new(),
            rerun_attempt: 0,
            rerun_chain: vec![],
            run_overrides: Default::default(),
            chain_overrides: Default::default(),
            live_runs: vec![],
            finds_live_runs: false,
            recovered_live_runs: false,
            adopting: None,
            finalizing: 0,
            recovered: 0,
            unrecorded: HashMap::new(),
            pending_delete: None,
            meta_updates: HashMap::new(),
            environments: vec![],
            environment,
            environment_warning: None,
            environment_selection: Default::default(),
            configured_output_dir,
            state: ProjectState::default(),
            state_path: None,
        }
    }

    /// Adopt what the front-end loaded; call once, right after `new`. Without
    /// it the session behaves as in ADR 0001 (no history, no environments).
    pub fn restore(&mut self, restore: Restore, now: Instant) -> Vec<Effect> {
        let Restore {
            state_path,
            state,
            state_warning,
            discovery,
            results_dir,
            notices,
            command_warning,
            live_runs,
        } = restore;
        if let Some(dir) = results_dir {
            self.config.output_dir = dir;
        }
        let mut effects = self.restore_state(state_path, state, state_warning, notices, now);
        effects.extend(self.restore_environments(discovery, command_warning, now));
        effects.extend(self.restore_history(now));
        self.finds_live_runs = live_runs;
        if live_runs {
            effects.push(self.discover_live_runs());
        }
        effects
    }

    pub fn apply(&mut self, command: Command, now: Instant) -> Vec<Effect> {
        match command {
            Command::ToggleExpanded { key } => {
                self.tree.toggle_expanded(&key);
                return self.expansion_changed();
            }
            Command::SetExpanded { key, expanded } => {
                self.tree.set_expanded(&key, expanded);
                return self.expansion_changed();
            }
            Command::ExpandAll => {
                self.tree.expand_all();
                let mut effects = notify(Notice::ExpandedAll);
                effects.extend(self.expansion_changed());
                return effects;
            }
            Command::CollapseAll => {
                self.tree.collapse_all();
                let mut effects = notify(Notice::CollapsedAll);
                effects.extend(self.expansion_changed());
                return effects;
            }
            Command::SetTreeSort(sort) => {
                self.tree.set_sort(&self.project, sort);
            }
            Command::ToggleSelection { key } => return self.toggle_selection(&key),
            Command::SelectAllMatching => {
                for &i in &self.matching {
                    self.selected.insert(self.project.tests[i].id.clone());
                }
            }
            Command::ClearSelection => self.selected.clear(),
            Command::CycleScope { forward } => match &self.review {
                // A target has a fixed scope: exactly its tests.
                Some(review) if review.target.is_some() => {}
                Some(_) => {
                    self.change_scope(forward);
                    return self.update_preview(None);
                }
                None => self.change_scope(forward),
            },
            Command::BeginFilterEdit => {
                if self.snapshot.is_none() {
                    self.snapshot = Some(FilterSnapshot {
                        filter: self.filter.clone(),
                        compiled: self.compiled.clone(),
                        matching: self.matching.clone(),
                        filter_error: self.filter_error.clone(),
                    });
                }
            }
            Command::SetFilterField { field, value } => {
                *self.field_mut(field) = value;
                self.refresh_filter();
            }
            Command::AddTag { tag } => self.add_tag(&tag),
            Command::AppendOperator(operator) => self.append_operator(operator.token()),
            Command::RemoveLastTerm => {
                // The last space-separated word, even inside a quoted tag.
                self.filter.expression = self
                    .filter
                    .expression
                    .trim_end()
                    .rsplit_once(' ')
                    .map(|(left, _)| left.to_string())
                    .unwrap_or_default();
                self.refresh_filter();
            }
            Command::ClearFilter => {
                self.filter = Filter::default();
                self.refresh_filter();
            }
            Command::ApplyFilterEdit => {
                if self.filter_error.is_some() {
                    return notify(Notice::FilterInvalidForApply);
                }
                self.snapshot = None;
                return notify(Notice::FiltersApplied {
                    matching: self.matching.len(),
                    selected_matching: self.selected_matching(),
                });
            }
            Command::CancelFilterEdit => {
                if let Some(snapshot) = self.snapshot.take() {
                    self.filter = snapshot.filter;
                    self.compiled = snapshot.compiled;
                    self.matching = snapshot.matching;
                    self.filter_error = snapshot.filter_error;
                    self.tree.rebuild(self.project.tests.len(), &self.matching);
                }
                return notify(Notice::FiltersCancelled);
            }
            Command::ReviewSelection => return self.open_confirmation(None),
            Command::ReviewNode { key } => return self.review_node(&key),
            Command::ReviewResult { index } => return self.review_result(index),
            Command::ReviewFailed => return self.review_failed(),
            Command::ReviewProject => return self.review_project(),
            Command::ReviewLastRun => return self.review_last_run(),
            Command::CloseReview => self.review = None,
            Command::ConfirmRun => return self.confirm_run(now),
            Command::SetRerunFailed { attempts } => {
                let attempts = attempts.min(Self::MAX_RERUN_FAILED);
                if self.state.rerun_failed == attempts {
                    return vec![];
                }
                self.state.rerun_failed = attempts;
                let mut effects = notify(Notice::RerunFailedSet { attempts });
                effects.extend(self.save_state());
                return effects;
            }
            Command::SetResultsDir { dir } => return self.set_results_dir(dir),
            Command::SetOverrides { scope, overrides } => {
                return self.set_overrides(scope, *overrides);
            }
            Command::ResetOverrides { scope } => return self.reset_overrides(scope),
            Command::RequestCancel => {
                if self.run.active() {
                    self.cancel_prompt = Some(CancelPrompt { quit: false });
                }
            }
            Command::ConfirmCancel => {
                if let Some(CancelPrompt { quit }) = self.cancel_prompt.take() {
                    self.run.quit_after_cancel = quit;
                    return vec![Effect::Notify(Notice::Cancelling { quit }), Effect::Cancel];
                }
            }
            Command::DismissCancel => self.cancel_prompt = None,
            Command::QuitLeavingRun => return self.quit_leaving_run(),
            Command::AttachRun { id } => return self.attach_run(&id),
            Command::Quit => {
                if !self.run.active() {
                    let mut effects = self.save_state();
                    effects.push(Effect::Exit);
                    return effects;
                }
                self.cancel_prompt = Some(CancelPrompt { quit: true });
            }
            Command::Refresh => {
                if !self.refreshing && !self.run.active() {
                    self.refreshing = true;
                    return vec![
                        Effect::Notify(Notice::Refreshing),
                        Effect::Refresh {
                            root: self.project.root.clone(),
                            respect_gitignore: self.respect_gitignore,
                        },
                    ];
                }
            }
            command @ (Command::RefreshEnvironments
            | Command::SelectEnvironment { .. }
            | Command::SelectRobotCommand) => return self.apply_environments(command, now),
            command @ (Command::RefreshHistory
            | Command::ViewRun { .. }
            | Command::FocusRun { .. }
            | Command::ResetResults
            | Command::MergeRuns { .. }
            | Command::TogglePin { .. }
            | Command::DeleteRuns { .. }
            | Command::ConfirmDelete
            | Command::DismissDelete) => return self.apply_history(command, now),
            command @ Command::SetFrontendState { .. } => return self.apply_state(command, now),
        }
        vec![]
    }

    pub fn handle(&mut self, event: CoreEvent, now: Instant) -> Vec<Effect> {
        match event {
            CoreEvent::Launched => {
                if self.run.phase == RunPhase::Launching {
                    self.run.phase = RunPhase::Running;
                }
                vec![]
            }
            CoreEvent::StartFailed { error } => {
                self.run.phase = RunPhase::Idle;
                self.cancel_prompt = None;
                self.run.result_error = Some(error.clone());
                self.exit_after_cancel(vec![Effect::Notify(Notice::StartFailed { error })])
            }
            CoreEvent::StartCancelled => {
                self.run.phase = RunPhase::Idle;
                // Nothing is left to cancel: a prompt reopened during the launch goes too.
                self.cancel_prompt = None;
                self.run.cancelled = true;
                self.run.elapsed = self
                    .run
                    .started
                    .map(|started| now.saturating_duration_since(started))
                    .unwrap_or_default();
                self.exit_after_cancel(notify(Notice::StartCancelled))
            }
            CoreEvent::StartLost => {
                self.run.phase = RunPhase::Idle;
                self.cancel_prompt = None;
                notify(Notice::StartLost)
            }
            CoreEvent::Output { stderr, line } => self.append_output(stderr, line),
            CoreEvent::OutputPartial { stderr, line } => {
                self.run.pending = Some((stderr, clean_line(&line)));
                vec![]
            }
            CoreEvent::Finished {
                code,
                cancelled,
                elapsed,
                results,
            } => self.finish(code, cancelled, elapsed, results, now),
            CoreEvent::RunLost => {
                self.run.phase = RunPhase::Idle;
                self.cancel_prompt = None;
                notify(Notice::RunLost)
            }
            CoreEvent::CancelFailed { error } => {
                self.run.quit_after_cancel = false;
                notify(Notice::CancelFailed { error })
            }
            CoreEvent::Refreshed(project) => {
                self.replace_project(project);
                notify(Notice::Refreshed {
                    tests: self.project.tests.len(),
                    elapsed: self.project.discovery_elapsed,
                })
            }
            CoreEvent::RefreshFailed { error } => {
                self.refreshing = false;
                notify(Notice::RefreshFailed { error })
            }
            event @ (CoreEvent::HistoryScanned(_)
            | CoreEvent::ResultsDirResolved { .. }
            | CoreEvent::RunLoaded { .. }
            | CoreEvent::RunRecorded { .. }
            | CoreEvent::RunsDeleted { .. }
            | CoreEvent::RunMetaUpdated { .. }) => self.handle_history(event, now),
            event @ (CoreEvent::EnvironmentsDiscovered(_)
            | CoreEvent::EnvironmentProbed { .. }
            | CoreEvent::EnvironmentChecked { .. }) => self.handle_environments(event, now),
            event @ CoreEvent::StateSaved { .. } => self.handle_state(event, now),
            event @ (CoreEvent::LiveRuns(_)
            | CoreEvent::RunAdopted(_)
            | CoreEvent::AdoptFailed { .. }
            | CoreEvent::RunOwnership { .. }
            | CoreEvent::RunFinalized { .. }) => self.handle_live(event, now),
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }
    pub fn config(&self) -> &Config {
        &self.config
    }
    pub fn respect_gitignore(&self) -> bool {
        self.respect_gitignore
    }
    /// The draft filter; it is also the applied one outside a filter edit.
    pub fn filter(&self) -> &Filter {
        &self.filter
    }
    pub fn filter_error(&self) -> Option<&str> {
        self.filter_error.as_deref()
    }
    /// The last valid compiled filter.
    pub fn compiled(&self) -> &CompiledFilter {
        &self.compiled
    }
    pub fn matching(&self) -> &[usize] {
        &self.matching
    }
    pub fn editing_filter(&self) -> bool {
        self.snapshot.is_some()
    }
    pub fn selected(&self) -> &HashSet<String> {
        &self.selected
    }
    pub fn scope(&self) -> Scope {
        self.scope
    }
    pub fn tree(&self) -> &TestTree {
        &self.tree
    }
    pub fn review(&self) -> Option<&Review> {
        self.review.as_ref()
    }
    pub fn cancel_prompt(&self) -> Option<CancelPrompt> {
        self.cancel_prompt
    }
    pub fn run(&self) -> &RunState {
        &self.run
    }
    /// How many times a run's failures are rerun automatically (0: never).
    pub fn rerun_failed(&self) -> u32 {
        self.state.rerun_failed.min(Self::MAX_RERUN_FAILED)
    }
    /// Which automatic rerun the active or last run is (0: the user's own run).
    pub fn rerun_attempt(&self) -> u32 {
        self.rerun_attempt
    }
    /// The scope or target label of the active or last run, as History records it.
    pub fn run_label(&self) -> &str {
        &self.run_label
    }
    pub fn refreshing(&self) -> bool {
        self.refreshing
    }
    pub fn selected_matching(&self) -> usize {
        self.matching
            .iter()
            .filter(|&&i| self.selected.contains(&self.project.tests[i].id))
            .count()
    }
    pub fn selected_in(&self, node: &Node) -> usize {
        node.tests
            .iter()
            .filter(|&&i| self.selected.contains(&self.project.tests[i].id))
            .count()
    }
    /// Whether a selection review runs only the selection, so tests outside it stay idle.
    pub fn selection_scoped(&self) -> bool {
        matches!(self.scope, Scope::Selected | Scope::SelectedMatching) && !self.selected.is_empty()
    }
    /// The viewed run's status of `test`: while the session's own run is
    /// viewed, the final status from output.xml, else the provisional console
    /// status; otherwise the viewed history entry's (ADR 0002 D5).
    pub fn status_of(&self, test: usize) -> Option<Status> {
        let id = &self.project.tests[test].id;
        let shown = self.shown()?;
        let status = shown.result_by_id.get(id).map(|&i| shown.results[i].status);
        let status = if self.view_live {
            status.or_else(|| self.run.live.get(id).copied())
        } else {
            status
        };
        status.or_else(|| {
            (self.shows_own_run())
                .then(|| self.run.carried.get(id).map(|result| result.status))
                .flatten()
        })
    }
    /// The viewed results with their association: the session's run, the
    /// viewed history entry, or nothing (reset, or an entry not chosen yet).
    fn shown(&self) -> Option<Shown<'_>> {
        if self.view_live {
            let run = &self.run;
            return Some(Shown {
                results: &run.results,
                result_by_id: &run.result_by_id,
                result_tests: &run.result_tests,
            });
        }
        let viewed = self.viewed.as_ref()?;
        Some(Shown {
            results: &viewed.results.tests,
            result_by_id: &viewed.association.result_by_id,
            result_tests: &viewed.association.result_tests,
        })
    }
    /// The test Robot is executing now: the first planned test without a
    /// status in the innermost open suite (Robot runs suites in source order).
    pub fn running_test(&self) -> Option<usize> {
        if !self.run.active() {
            return None;
        }
        let suite = self.run.tracker.current_suite()?;
        self.project.tests.iter().position(|test| {
            suite.matches(&test.suite_name)
                && self.run.planned.contains(&test.id)
                && !self.run.live.contains_key(&test.id)
        })
    }
    /// The viewed run's finished tests, in the order they ran.
    fn outcomes(&self) -> Vec<Status> {
        let statuses = |results: &[TestResult]| results.iter().map(|r| r.status).collect();
        // Without readable results, the session's run still has what the
        // console reported of it.
        if self.unread() {
            return (self.project.tests.iter())
                .filter(|test| self.run.planned.contains(&test.id))
                .filter_map(|test| Some(self.run.carried.get(&test.id)?.status))
                .collect();
        }
        if !self.view_live {
            return (self.viewed.as_ref())
                .map_or_else(Vec::new, |viewed| statuses(&viewed.results.tests));
        }
        if self.run.active() {
            return self.run.finished.clone();
        }
        statuses(&self.run.results)
    }
    /// The viewed run is the session's own, which left no readable results.
    fn unread(&self) -> bool {
        self.run.result_error.is_some() && self.shows_own_run()
    }
    /// Progress of the viewed run: (passed, failed, skipped, planned).
    pub fn progress(&self) -> (usize, usize, usize, usize) {
        let outcomes = self.outcomes();
        let count = |status| outcomes.iter().filter(|&&of| of == status).count();
        let planned = if !self.view_live && !self.unread() {
            match &self.viewed {
                Some(viewed) if outcomes.is_empty() => (self.history_entry(&viewed.id))
                    .and_then(|entry| entry.meta.as_ref())
                    .map_or(0, |meta| meta.planned.len()),
                _ => outcomes.len(),
            }
        } else if self.run.active() || self.run.results.is_empty() {
            self.run.planned.len()
        } else {
            self.run.results.len()
        };
        (
            count(Status::Pass),
            count(Status::Fail),
            count(Status::Skip),
            planned,
        )
    }
    /// The viewed run as a progress bar of `width` cells: the filled ones, each
    /// with the status of the tests at that point of the run. A failure shows
    /// even where a cell stands for many tests, and the bar is full only once
    /// every test is done.
    pub fn progress_cells(&self, width: usize) -> Vec<Status> {
        let outcomes = self.outcomes();
        let done = outcomes.len();
        let total = self.progress().3.max(done).max(1);
        let most = if done < total {
            width.saturating_sub(1)
        } else {
            width
        };
        (0..(done * width).div_ceil(total).min(most))
            .map(|cell| {
                let from = cell * total / width;
                let to = ((cell + 1) * total / width).clamp(from + 1, done.max(from + 1));
                let tests = &outcomes[from..to];
                let count = |status| tests.iter().filter(|&&of| of == status).count();
                if count(Status::Fail) > 0 {
                    Status::Fail
                } else if count(Status::Skip) > count(Status::Pass) {
                    Status::Skip
                } else {
                    Status::Pass
                }
            })
            .collect()
    }
    /// Time spent by the active run up to `now`, else the last run's duration.
    pub fn elapsed(&self, now: Instant) -> Duration {
        if self.run.active() {
            self.run
                .started
                .map(|started| now.saturating_duration_since(started))
                .unwrap_or_default()
        } else {
            self.run.elapsed
        }
    }
    /// The test id associated with result `index` of the viewed run (the
    /// reverse of `result_by_id`).
    pub fn result_test_id(&self, index: usize) -> Option<&str> {
        let test = (*self.shown()?.result_tests.get(index)?)?;
        Some(&self.project.tests[test].id)
    }

    fn field_mut(&mut self, field: FilterField) -> &mut String {
        match field {
            FilterField::Search => &mut self.filter.search,
            FilterField::Suite => &mut self.filter.suite,
            FilterField::Directory => &mut self.filter.directory,
            FilterField::Expression => &mut self.filter.expression,
        }
    }
    /// A valid draft replaces the matches; an invalid one keeps the last valid ones.
    fn refresh_filter(&mut self) {
        match self.filter.compile() {
            Ok(compiled) => {
                self.compiled = compiled;
                self.matching = self.compiled.matching(&self.project);
                self.filter_error = None;
                self.tree.rebuild(self.project.tests.len(), &self.matching);
            }
            Err(err) => self.filter_error = Some(err.to_string()),
        }
    }
    fn add_tag(&mut self, tag: &str) {
        let quoted = format!("\"{}\"", tag.replace('\\', "\\\\").replace('"', "\\\""));
        let expression = self.filter.expression.trim_end();
        // A raw, case-sensitive suffix check (`BRAND` counts as ending in `AND`).
        let separator = if expression.is_empty()
            || expression.ends_with('(')
            || expression.ends_with("AND")
            || expression.ends_with("OR")
            || expression.ends_with("NOT")
        {
            " "
        } else {
            " AND "
        };
        self.filter.expression = format!("{expression}{separator}{quoted}")
            .trim_start()
            .to_string();
        self.refresh_filter();
    }
    fn append_operator(&mut self, operator: &str) {
        if !self.filter.expression.is_empty() {
            self.filter.expression.push(' ');
        }
        self.filter.expression.push_str(operator);
        self.refresh_filter();
    }
    fn change_scope(&mut self, forward: bool) {
        let scopes = [
            Scope::SelectedMatching,
            Scope::Selected,
            Scope::Matching,
            Scope::Project,
        ];
        let at = scopes
            .iter()
            .position(|s| *s == self.scope)
            .unwrap_or_default();
        self.scope = scopes[(at + if forward { 1 } else { 3 }) % scopes.len()];
    }
    /// Selects every test of the node, hidden ones included, unless all of
    /// them are selected already; then deselects them.
    fn toggle_selection(&mut self, key: &str) -> Vec<Effect> {
        let Some(node) = self.tree.find(key) else {
            return vec![];
        };
        let ids: Vec<_> = node
            .tests
            .iter()
            .map(|&i| self.project.tests[i].id.clone())
            .collect();
        let all_selected = ids.iter().all(|id| self.selected.contains(id));
        for id in ids {
            if all_selected {
                self.selected.remove(&id);
            } else {
                self.selected.insert(id);
            }
        }
        notify(Notice::SelectionChanged {
            selected: self.selected.len(),
            selected_matching: self.selected_matching(),
        })
    }
    /// Plan the review for `target` (or the selection and scope); the review
    /// opens even when it cannot run.
    fn update_preview(&mut self, target: Option<RunTarget>) -> Vec<Effect> {
        let (plan, notice) = if let Some(error) = &self.filter_error {
            (
                Err(ReviewBlocked::InvalidFilter(error.clone())),
                Notice::FilterInvalidForRun {
                    error: error.clone(),
                },
            )
        } else {
            let (selected, scope) = match &target {
                Some(target) => (&target.ids, Scope::Selected),
                None => (&self.selected, self.scope),
            };
            match self.plan_for(selected, scope) {
                Ok(plan) => {
                    let tests = plan.test_ids.len();
                    (Ok(plan), Notice::Review { tests })
                }
                Err(err) => {
                    let error = err.to_string();
                    (
                        Err(ReviewBlocked::Plan(error.clone())),
                        Notice::PlanFailed { error },
                    )
                }
            }
        };
        self.review = Some(Review { target, plan });
        notify(notice)
    }
    fn open_confirmation(&mut self, target: Option<RunTarget>) -> Vec<Effect> {
        if self.busy() {
            return vec![Effect::Notify(Notice::RunAlreadyActive), Effect::ShowOutput];
        }
        self.update_preview(target)
    }
    /// Review a run of exactly these tests without changing the selection.
    fn run_target(&mut self, label: String, ids: HashSet<String>) -> Vec<Effect> {
        if self.run.active() {
            return notify(Notice::WaitForActiveRun);
        }
        if ids.is_empty() {
            return notify(Notice::NothingToRun { label });
        }
        self.open_confirmation(Some(RunTarget {
            label,
            ids,
            record: None,
        }))
    }
    fn review_node(&mut self, key: &str) -> Vec<Effect> {
        let Some(node) = self.tree.find(key) else {
            return vec![];
        };
        let label = node.label.trim_end_matches('/').to_owned();
        let ids = node
            .tests
            .iter()
            .map(|&i| self.project.tests[i].id.clone())
            .collect();
        self.run_target(label, ids)
    }
    fn review_result(&mut self, index: usize) -> Vec<Effect> {
        let Some(result) = self.shown().and_then(|shown| shown.results.get(index)) else {
            return notify(Notice::NoResultToRerun);
        };
        let label = result.name.clone();
        match self.result_test_id(index) {
            Some(id) => {
                let ids = HashSet::from([id.to_owned()]);
                self.run_target(label, ids)
            }
            None => notify(Notice::ResultNotAssociated { label }),
        }
    }
    fn review_failed(&mut self) -> Vec<Effect> {
        if self.run.active() {
            return notify(Notice::WaitForActiveRun);
        }
        // The viewed run's failures: a merged run reruns what is still failing.
        let Some(Shown {
            results,
            result_by_id,
            ..
        }) = self.shown()
        else {
            return notify(Notice::NoFailuresToRerun);
        };
        let mut failed_ids: HashSet<_> = result_by_id
            .iter()
            .filter(|(_, index)| results[**index].status == Status::Fail)
            .map(|(id, _)| id.clone())
            .collect();
        if failed_ids.len() != results.iter().filter(|r| r.status == Status::Fail).count() {
            return notify(Notice::NoFailuresToRerun);
        }
        // Failures kept from earlier runs are failing in the explorer too.
        if self.shows_own_run() {
            failed_ids.extend(
                (self.run.carried.iter())
                    .filter(|(_, result)| result.status == Status::Fail)
                    .map(|(id, _)| id.clone()),
            );
        }
        let failed_count = failed_ids.len();
        if failed_count == 0 {
            return notify(Notice::NoFailuresToRerun);
        }
        let s = if failed_count == 1 { "" } else { "s" };
        let label = format!("{failed_count} failed test{s}");
        let record = format!("rerun of {label}");
        let effects = self.run_target(label, failed_ids);
        if let Some(Review {
            target: Some(target),
            ..
        }) = &mut self.review
        {
            target.record = Some(record);
        }
        effects
    }
    /// Review a run of every test with the project scope (no selectors), as a
    /// target: the review's scope is fixed and the session's scope stays.
    fn review_project(&mut self) -> Vec<Effect> {
        if self.busy() {
            return vec![Effect::Notify(Notice::RunAlreadyActive), Effect::ShowOutput];
        }
        let ids: HashSet<String> = (self.project.tests.iter()).map(|t| t.id.clone()).collect();
        if ids.is_empty() {
            return notify(Notice::NothingToRun {
                label: "the project".into(),
            });
        }
        let (plan, notice) = match self.plan_for(&HashSet::new(), Scope::Project) {
            Ok(plan) => {
                let tests = plan.test_ids.len();
                (Ok(plan), Notice::Review { tests })
            }
            Err(error) => {
                let error = error.to_string();
                (
                    Err(ReviewBlocked::Plan(error.clone())),
                    Notice::PlanFailed { error },
                )
            }
        };
        self.review = Some(Review {
            target: Some(RunTarget {
                label: "the whole project".into(),
                ids,
                record: Some(Scope::Project.to_string()),
            }),
            plan,
        });
        notify(notice)
    }
    /// Review a fresh copy of the last plan; it keeps the current notice.
    fn review_last_run(&mut self) -> Vec<Effect> {
        if self.busy() {
            return notify(Notice::RunAlreadyActive);
        }
        let Some(previous) = &self.run.last_plan else {
            return notify(Notice::NoPreviousRun);
        };
        // An adopted run's plan has its secrets masked: plan its tests anew.
        let next = if previous.info.restored {
            match previous.kind {
                PlanKind::Run => {
                    let ids: HashSet<String> = previous.test_ids.iter().cloned().collect();
                    self.plan_for(&ids, Scope::Selected)
                }
                PlanKind::Merge { .. } => return notify(Notice::NoPreviousRun),
            }
        } else {
            previous.fresh_run_in(&self.history_dir())
        };
        match next {
            Ok(next) => {
                self.scope = next.scope;
                self.review = Some(Review {
                    target: None,
                    plan: Ok(next),
                });
                vec![]
            }
            Err(err) => notify(Notice::PlanFailed {
                error: err.to_string(),
            }),
        }
    }
    /// A run is active, or one found at startup is being adopted.
    pub(super) fn busy(&self) -> bool {
        self.run.active() || self.adopting.is_some()
    }
    fn confirm_run(&mut self, now: Instant) -> Vec<Effect> {
        if self.adopting.is_some() {
            return notify(Notice::RunAlreadyActive);
        }
        match self.review.take() {
            Some(Review {
                plan: Ok(plan),
                target,
            }) => {
                self.run_label = match (target, &plan.kind) {
                    (Some(target), _) => target.recorded_label().to_owned(),
                    (None, PlanKind::Merge { sources }) => {
                        format!("merge of {} runs", sources.len())
                    }
                    (None, PlanKind::Run) => plan.scope.to_string(),
                };
                self.rerun_attempt = 0;
                self.rerun_chain.clear();
                let taken = match plan.kind {
                    PlanKind::Run => self.take_run_overrides(),
                    PlanKind::Merge { .. } => vec![],
                };
                let plan = self.stamped(plan);
                self.start_state(plan.clone(), now);
                let mut effects = vec![Effect::RunStarted, Effect::Notify(Notice::Launching)];
                effects.extend(taken);
                effects.extend(self.history_run_started(&plan));
                effects.push(Effect::Start(Box::new(plan)));
                effects
            }
            review => {
                self.review = review;
                vec![]
            }
        }
    }
    /// `plan` with what its run directory's manifest records: the label the
    /// run is started under and the environment it runs in.
    fn stamped(&self, mut plan: ExecutionPlan) -> ExecutionPlan {
        plan.info.label = self.run_label.clone();
        plan.info.environment = self.run_env_record();
        plan
    }
    fn start_state(&mut self, plan: ExecutionPlan, now: Instant) {
        let planned: HashSet<String> = plan.test_ids.iter().cloned().collect();
        // What the explorer shows now stays for the tests this run leaves out.
        let carried = if self.state.results_reset {
            HashMap::new()
        } else {
            (self.project.tests.iter().enumerate())
                .filter(|(_, test)| !planned.contains(&test.id))
                .filter_map(|(index, test)| {
                    Some((test.id.clone(), self.test_result(index)?.clone()))
                })
                .collect()
        };
        let run = &mut self.run;
        run.planned = planned;
        run.carried = carried;
        run.merges_reruns = false;
        run.live.clear();
        run.finished.clear();
        run.tracker = ProgressTracker::default();
        run.phase = RunPhase::Launching;
        run.started = Some(now);
        run.elapsed = Duration::ZERO;
        run.quit_after_cancel = false;
        run.cancelled = false;
        run.exit_code = None;
        run.result_error = None;
        run.results.clear();
        run.result_by_id.clear();
        run.result_tests.clear();
        run.logs.clear();
        run.pending = None;
        run.adoption = None;
        run.last_plan = Some(plan);
        self.review = None;
        self.cancel_prompt = None;
        // The active run is the viewed one (ADR 0002 D5).
        self.viewed = None;
        self.view_live = true;
    }
    fn append_output(&mut self, stderr: bool, line: String) -> Vec<Effect> {
        if self.run.logs.len() == Self::MAX_LOG_LINES {
            self.run.logs.pop_front();
        }
        let line = clean_line(&line);
        if self
            .run
            .pending
            .as_ref()
            .is_some_and(|(pending, _)| *pending == stderr)
        {
            self.run.pending = None;
        }
        let mut effects = vec![];
        if !stderr
            && self.run.active()
            && let Some(event) = self.run.tracker.feed(&line)
            && let Some((id, status)) = self.record_console(event)
        {
            effects.push(Effect::StatusChanged { id, status });
        }
        self.run.logs.push_back((stderr, line));
        effects
    }
    /// Mark a planned test from the console. Robot runs a suite's tests in
    /// source order, so of the tests a cut name could be, the one that just
    /// ended is the first without a status yet (output.xml settles any slip).
    fn record_console(&mut self, event: ConsoleTest) -> Option<(String, Status)> {
        let mut waiting = self.project.tests.iter().filter(|test| {
            event.suite.matches(&test.suite_name)
                && self.run.planned.contains(&test.id)
                && !self.run.live.contains_key(&test.id)
        });
        // A name Robot resolves is printed as something else than discovered.
        let id = (waiting.clone().find(|test| event.test.matches(&test.name)))
            .or_else(|| waiting.find(|test| resolved_by_robot(&test.name)))?
            .id
            .clone();
        self.run.live.insert(id.clone(), event.status);
        self.run.finished.push(event.status);
        Some((id, event.status))
    }
    fn finish(
        &mut self,
        code: Option<i32>,
        cancelled: bool,
        elapsed: Duration,
        results: Result<RunResults, String>,
        now: Instant,
    ) -> Vec<Effect> {
        // A pending "stop the run?" or quit question rules out a rerun.
        let prompted = self.cancel_prompt.is_some() || self.run.quit_after_cancel;
        // A line the run never finished (a cancelled test) is still its output.
        if let Some(pending) = self.run.pending.take() {
            self.run.logs.push_back(pending);
        }
        // Only the cancel prompt closes; an open review stays.
        self.run.phase = RunPhase::Idle;
        self.cancel_prompt = None;
        self.run.elapsed = elapsed;
        self.run.exit_code = code;
        self.run.cancelled = cancelled;
        let results = match results {
            Ok(results) => {
                self.run.results = results.tests.clone();
                self.run.result_error = None;
                Some(Arc::new(results))
            }
            Err(error) => {
                self.run.results.clear();
                self.run.result_error = Some(error);
                self.keep_console_results();
                None
            }
        };
        self.associate_results();
        // Final statuses the console could not report or reported differently.
        let mut effects: Vec<_> = (self.run.result_tests.iter().enumerate())
            .filter_map(|(index, test)| {
                let id = &self.project.tests[(*test)?].id;
                let status = self.run.results[index].status;
                (self.run.live.get(id) != Some(&status)).then(|| Effect::StatusChanged {
                    id: id.clone(),
                    status,
                })
            })
            .collect();
        self.run.live.clear();
        let outcome = if cancelled {
            RunOutcome::Cancelled
        } else if self.run.result_error.is_some() {
            RunOutcome::ReconciliationFailed
        } else if self.run.results.iter().any(|r| r.status == Status::Fail) {
            RunOutcome::Failures
        } else {
            RunOutcome::Passed
        };
        effects.push(Effect::RunEnded);
        let plan = self.run.last_plan.as_ref();
        let is_run = plan.is_some_and(|plan| matches!(plan.kind, PlanKind::Run));
        let id = (plan.and_then(|plan| plan.output_dir.file_name()))
            .map(|name| name.to_string_lossy().into_owned());
        // An adopted run never starts reruns: nobody asked this RobotRun to.
        let adopted = self.run.adoption.is_some();
        let rerun = (outcome == RunOutcome::Failures && !prompted && !adopted)
            .then(|| self.failures_to_rerun())
            .flatten();
        let failed = self.run.results.iter().filter(|r| r.status == Status::Fail);
        let failed = failed.count();
        // The run's history entry, which a merge of the chain reads.
        let recorded = self.history_run_finished(results);
        if is_run && let Some(id) = id {
            self.rerun_chain.push(id);
        }
        // The last rerun of a chain: merge the chain into one run.
        let merge = (rerun.is_none() && is_run && self.rerun_attempt > 0)
            .then_some(())
            .filter(|()| !cancelled && !prompted)
            .and_then(|()| self.plan_merge(&self.rerun_chain))
            .and_then(|(runs, plan)| Some((runs, plan.ok()?)));
        effects.push(Effect::Notify(match (&rerun, &merge) {
            (Some(_), _) => Notice::AutoRerun {
                failed,
                attempt: self.rerun_attempt + 1,
                attempts: self.rerun_failed(),
            },
            (None, Some((runs, _))) => Notice::MergingReruns { runs: *runs },
            (None, None) => Notice::RunFinished(outcome),
        }));
        effects.extend(recorded);
        if let Some(ids) = rerun {
            effects.extend(self.start_rerun(ids, now));
        } else if let Some((runs, plan)) = merge {
            effects.extend(self.start_merge_of_reruns(runs, plan, now));
        }
        self.exit_after_cancel(effects)
    }
    /// The run left no readable results (Robot crashed or was killed): keep
    /// what the console reported, so a failure already seen does not vanish.
    fn keep_console_results(&mut self) {
        // A failed merge has nothing to show, least of all another run's results.
        let merge = (self.run.last_plan.as_ref())
            .is_some_and(|plan| matches!(plan.kind, PlanKind::Merge { .. }));
        if merge && !self.run.merges_reruns {
            self.run.carried.clear();
        }
        let live = std::mem::take(&mut self.run.live);
        for test in &self.project.tests {
            let Some(&status) = live.get(&test.id) else {
                continue;
            };
            self.run.carried.insert(
                test.id.clone(),
                TestResult {
                    name: test.name.clone(),
                    long_name: format!("{}.{}", test.suite_name, test.name),
                    source: Some(test.path.clone()),
                    line: Some(test.start_line),
                    status,
                    // The console's messages are not read: they are in its lines.
                    message: String::new(),
                    start: None,
                    elapsed: None,
                },
            );
        }
    }
    /// Merge the chain's runs (`rebot --merge`: later results replace
    /// earlier ones) into one run with every test's final result, log and
    /// report. Its `Finished` gives the chain's verdict.
    fn start_merge_of_reruns(
        &mut self,
        runs: usize,
        plan: ExecutionPlan,
        now: Instant,
    ) -> Vec<Effect> {
        self.rerun_attempt = 0;
        self.rerun_chain.clear();
        self.run_label = format!("run with its reruns merged · {runs} runs");
        let plan = self.stamped(plan);
        self.start_state(plan.clone(), now);
        self.run.merges_reruns = true;
        let mut effects = vec![Effect::RunStarted];
        effects.extend(self.history_run_started(&plan));
        effects.push(Effect::Start(Box::new(plan)));
        effects
    }
    /// The finished run's failures to rerun automatically, when reruns are
    /// on and this run has attempts left; `None` otherwise. Only the run's
    /// own failures count, not those it carried from earlier runs.
    fn failures_to_rerun(&self) -> Option<HashSet<String>> {
        let plan = self.run.last_plan.as_ref()?;
        if !matches!(plan.kind, PlanKind::Run) || self.rerun_attempt >= self.rerun_failed() {
            return None;
        }
        let ids: HashSet<String> = (self.run.result_by_id.iter())
            .filter(|(_, index)| self.run.results[**index].status == Status::Fail)
            .map(|(id, _)| id.clone())
            .collect();
        (!ids.is_empty()).then_some(ids)
    }
    /// Start the next automatic rerun of `ids` without a review: the user
    /// asked for it when turning reruns on. A plan that cannot be made ends
    /// the chain with its error.
    fn start_rerun(&mut self, ids: HashSet<String>, now: Instant) -> Vec<Effect> {
        let plan = match self.plan_with(&ids, Scope::Selected, &self.chain_overrides) {
            Ok(plan) => plan,
            Err(error) => {
                return notify(Notice::PlanFailed {
                    error: error.to_string(),
                });
            }
        };
        self.rerun_attempt += 1;
        let tests = ids.len();
        let s = if tests == 1 { "" } else { "s" };
        self.run_label = format!(
            "rerun {} of {} · {tests} failed test{s}",
            self.rerun_attempt,
            self.rerun_failed()
        );
        let plan = self.stamped(plan);
        self.start_state(plan.clone(), now);
        let mut effects = vec![Effect::RunStarted];
        effects.extend(self.history_run_started(&plan));
        effects.push(Effect::Start(Box::new(plan)));
        effects
    }
    fn exit_after_cancel(&mut self, mut effects: Vec<Effect>) -> Vec<Effect> {
        if self.run.quit_after_cancel {
            effects.extend(self.save_state());
            effects.push(Effect::Exit);
        }
        effects
    }
    /// Associate the session run's results with the project's tests.
    fn associate_results(&mut self) {
        let Association {
            result_by_id,
            result_tests,
        } = associate(&self.project, &self.run.results);
        self.run.result_by_id = result_by_id;
        self.run.result_tests = result_tests;
    }
    fn replace_project(&mut self, project: Project) {
        self.project = project;
        let ids: HashSet<_> = self.project.tests.iter().map(|t| t.id.as_str()).collect();
        self.selected.retain(|id| ids.contains(id.as_str()));
        // An invalid draft keeps the last valid compiled filter (ADR 0001 D10).
        match self.filter.compile() {
            Ok(compiled) => {
                self.compiled = compiled;
                self.filter_error = None;
            }
            Err(err) => self.filter_error = Some(err.to_string()),
        }
        self.matching = self.compiled.matching(&self.project);
        // Snapshot matches index the old project's tests.
        if let Some(snapshot) = &mut self.snapshot {
            snapshot.matching = snapshot.compiled.matching(&self.project);
        }
        self.tree.replace_project(&self.project, &self.matching);
        self.associate_results();
        self.reassociate_viewed();
        self.refreshing = false;
    }
}

/// The viewed run's results and their association (`Session::shown`).
struct Shown<'a> {
    results: &'a [TestResult],
    result_by_id: &'a HashMap<String, usize>,
    result_tests: &'a [Option<usize>],
}

/// Results associated with a project's tests.
#[derive(Debug, Default)]
pub(super) struct Association {
    /// Test id to the index of its uniquely associated result.
    pub(super) result_by_id: HashMap<String, usize>,
    /// Per result: the project test it is associated with.
    pub(super) result_tests: Vec<Option<usize>>,
}

/// Associate results with tests only on a unique `(long_name, source?, line?)`
/// identity; a later result for the same test wins. A test whose name Robot
/// resolves has another name in its result, so its source and line decide.
/// Used for the session's run and for viewed history entries alike.
pub(super) fn associate(project: &Project, results: &[TestResult]) -> Association {
    let mut identities: HashMap<String, Vec<usize>> = HashMap::with_capacity(project.tests.len());
    let mut resolved: HashMap<(&Path, usize), usize> = HashMap::new();
    for (index, test) in project.tests.iter().enumerate() {
        if resolved_by_robot(&test.name) {
            resolved.insert((&test.path, test.start_line), index);
        }
        identities
            .entry(format!("{}.{}", test.suite_name, test.name))
            .or_default()
            .push(index);
    }
    // Test index to result index; a later result for the same test wins.
    let mut by_test: HashMap<usize, usize> = HashMap::new();
    for (result_index, result) in results.iter().enumerate() {
        let indices = identities.get(&result.long_name);
        let mut candidates = indices.into_iter().flatten().copied().filter(|&index| {
            let test = &project.tests[index];
            result.source.as_ref().is_none_or(|path| path == &test.path)
                && result.line.is_none_or(|line| line == test.start_line)
        });
        let test = match (candidates.next(), candidates.next()) {
            (Some(test), None) => Some(test),
            (Some(_), Some(_)) => None,
            (None, _) => (result.source.as_deref().zip(result.line))
                .and_then(|place| resolved.get(&place).copied()),
        };
        if let Some(test) = test {
            by_test.insert(test, result_index);
        }
    }
    let mut association = Association {
        result_by_id: HashMap::with_capacity(by_test.len()),
        result_tests: vec![None; results.len()],
    };
    for (test, result_index) in by_test {
        association
            .result_by_id
            .insert(project.tests[test].id.clone(), result_index);
        association.result_tests[result_index] = Some(test);
    }
    association
}

fn notify(notice: Notice) -> Vec<Effect> {
    vec![Effect::Notify(notice)]
}

/// A console line as the session keeps it: no control characters but tabs,
/// at most `Session::MAX_LINE_CHARS` characters.
fn clean_line(line: &str) -> String {
    line.chars()
        .filter(|c| !c.is_control() || *c == '\t')
        .take(Session::MAX_LINE_CHARS)
        .collect()
}
