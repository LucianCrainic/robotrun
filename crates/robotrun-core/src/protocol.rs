//! Messages between front-ends, the `Session` and the `Engine` (ADR 0001 §3).
//! Front-ends send `Command`s; the session answers with `Effect`s; the engine
//! carries out engine effects and reports `CoreEvent`s back to the session.
//! ADR 0002 §3 adds environments, history and per-project state.
use crate::{
    environments::{DiscoveryInput, Environment, Probe},
    execution::{
        ExecutionPlan,
        results::{RunResults, Status},
    },
    history::{HistoryEntry, RunMeta},
    model::Project,
    state::{FrontendState, ProjectState},
};
use std::{path::PathBuf, time::Duration};

/// One of the four browsing filter fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterField {
    Search,
    Suite,
    Directory,
    Expression,
}

/// A token appended to the tag expression by the filter builder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operator {
    And,
    Or,
    Not,
    Open,
    Close,
}
impl Operator {
    /// The text appended to the expression.
    pub fn token(self) -> &'static str {
        match self {
            Self::And => "AND",
            Self::Or => "OR",
            Self::Not => "NOT",
            Self::Open => "(",
            Self::Close => ")",
        }
    }
}

/// A user intent. Front-ends map their input to these and nothing else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    // Tree
    ToggleExpanded {
        key: String,
    },
    SetExpanded {
        key: String,
        expanded: bool,
    },
    ExpandAll,
    CollapseAll,
    /// Reorder the explorer (ADR 0003 D1); expansion and selection are kept.
    /// Front-ends remember the choice; the session only applies it.
    SetTreeSort(crate::tree::TreeSort),
    // Selection and scope
    ToggleSelection {
        key: String,
    },
    SelectAllMatching,
    ClearSelection,
    CycleScope {
        forward: bool,
    },
    // Filters: edits are a live preview; Begin snapshots, Cancel restores, Apply commits.
    BeginFilterEdit,
    SetFilterField {
        field: FilterField,
        value: String,
    },
    AddTag {
        tag: String,
    },
    AppendOperator(Operator),
    RemoveLastTerm,
    ClearFilter,
    ApplyFilterEdit,
    CancelFilterEdit,
    // Review and run
    ReviewSelection,
    ReviewNode {
        key: String,
    },
    ReviewResult {
        index: usize,
    },
    ReviewFailed,
    /// Review a run of the whole project (`Scope::Project`), whatever the
    /// selection, scope and filters; the session's scope is unchanged.
    ReviewProject,
    ReviewLastRun,
    CloseReview,
    ConfirmRun,
    /// Rerun a run's failures automatically, up to `attempts` times
    /// (0: never; capped at `Session::MAX_RERUN_FAILED`). Remembered per project.
    SetRerunFailed {
        attempts: u32,
    },
    /// Keep this project's runs in another folder (`None`: `history.dir`
    /// again); refused during a run. Runs stay where they are, and History
    /// lists the ones in the new folder.
    SetResultsDir {
        dir: Option<String>,
    },
    /// Replace a layer of execution overrides (ADR 0003 D2); refused with
    /// `OverridesInvalid` when it does not validate.
    SetOverrides {
        scope: crate::overrides::OverrideScope,
        overrides: Box<crate::overrides::Overrides>,
    },
    /// Clear a layer, or both (`None`): the configuration as it is again.
    ResetOverrides {
        scope: Option<crate::overrides::OverrideScope>,
    },
    RequestCancel,
    ConfirmCancel,
    /// Quit and leave the active run running; a later RobotRun adopts it.
    QuitLeavingRun,
    /// Watch the live run `id` (a run directory) instead; refused during a run.
    AttachRun {
        id: String,
    },
    DismissCancel,
    Quit,
    Refresh,
    // Environments
    /// Discover and probe again.
    RefreshEnvironments,
    SelectEnvironment {
        interpreter: PathBuf,
    },
    /// Use `robot.command` on `PATH` instead of an environment.
    SelectRobotCommand,
    // History
    /// Scan the history directory again.
    RefreshHistory,
    /// Show this run's statuses in the tree.
    ViewRun {
        id: String,
    },
    /// The run is focused in a list: load its results.
    FocusRun {
        id: String,
    },
    /// Show no run's statuses; deletes nothing.
    ResetResults,
    /// Review a `rebot --merge` of these runs.
    MergeRuns {
        ids: Vec<String>,
    },
    TogglePin {
        id: String,
    },
    /// Ask to delete these runs (`Session::pending_delete`).
    DeleteRuns {
        ids: Vec<String>,
    },
    ConfirmDelete,
    DismissDelete,
    // State
    /// Replace a front-end's state table.
    SetFrontendState {
        frontend: String,
        state: FrontendState,
    },
}

/// What the engine observed. Error details are `{:#}`-formatted.
#[derive(Debug)]
pub enum CoreEvent {
    /// The launch produced a running process.
    Launched,
    StartFailed {
        error: String,
    },
    /// Cancelled before a process started.
    StartCancelled,
    /// The launch task ended without a result.
    StartLost,
    Output {
        stderr: bool,
        line: String,
    },
    /// The stream's unfinished last line so far; the next `Output` of the
    /// same stream replaces it.
    OutputPartial {
        stderr: bool,
        line: String,
    },
    Finished {
        code: Option<i32>,
        cancelled: bool,
        elapsed: Duration,
        results: Result<RunResults, String>,
    },
    /// The run's event stream closed without `Finished`.
    RunLost,
    // Live runs (ADR 0003 D5)
    /// The project's live runs, newest first.
    LiveRuns(Result<Vec<crate::execution::live::LiveRun>, String>),
    /// `AdoptRun` is watching the run; `Launched` follows, then its console
    /// from the start, then `Finished`.
    RunAdopted(Box<crate::execution::runner::Adopted>),
    AdoptFailed {
        error: String,
    },
    /// The watched run's owner went away: this RobotRun records it now.
    RunOwnership {
        owner: bool,
    },
    /// A run that ended while nobody watched was recorded (`FinalizeRun`).
    RunFinalized {
        id: String,
        result: Result<(), String>,
    },
    CancelFailed {
        error: String,
    },
    Refreshed(Project),
    RefreshFailed {
        error: String,
    },
    // History
    HistoryScanned(Result<Vec<HistoryEntry>, String>),
    /// Where the results folder `dir` is, or why it cannot be used.
    ResultsDirResolved {
        dir: String,
        result: Result<PathBuf, String>,
    },
    RunLoaded {
        id: String,
        results: Result<RunResults, String>,
    },
    /// The sidecar of a finished run was written; the entry is final.
    RunRecorded {
        id: String,
        result: Result<HistoryEntry, String>,
    },
    RunsDeleted {
        ids: Vec<String>,
        errors: Vec<String>,
        prune: bool,
    },
    RunMetaUpdated {
        id: String,
        result: Result<RunMeta, String>,
    },
    // State
    StateSaved {
        result: Result<(), String>,
    },
    // Environments
    EnvironmentsDiscovered(Vec<Environment>),
    EnvironmentProbed {
        interpreter: PathBuf,
        probe: Probe,
    },
    /// The selected environment or command was checked; `None` = usable.
    EnvironmentChecked {
        warning: Option<String>,
    },
}

/// Work requested by the session: engine effects and front-end directives,
/// in the order they must happen (ADR 0001 D4).
#[derive(Debug)]
pub enum Effect {
    // Engine
    Start(Box<ExecutionPlan>),
    Cancel,
    /// Stop watching the run and leave it running (ADR 0003 D6).
    Detach,
    /// Answered by `LiveRuns`.
    DiscoverLiveRuns {
        dir: PathBuf,
        project: PathBuf,
    },
    /// Watch the live run in `dir`; answered by `RunAdopted` or `AdoptFailed`.
    AdoptRun {
        dir: PathBuf,
    },
    /// Record a run that ended unwatched; answered by `RunFinalized`.
    FinalizeRun {
        dir: PathBuf,
    },
    Refresh {
        root: PathBuf,
        respect_gitignore: bool,
    },
    /// Answered by `HistoryScanned`.
    ScanHistory {
        dir: PathBuf,
    },
    /// Check a results folder; answered by `ResultsDirResolved`.
    ResolveResultsDir {
        dir: String,
        project_dir: PathBuf,
        working_dir: PathBuf,
    },
    /// Parse a run's `output.xml`; answered by `RunLoaded`.
    LoadRun {
        id: String,
        output: PathBuf,
    },
    /// Stamp the wall-clock start and write the sidecar, keeping a pin already
    /// on disk; answered by `RunRecorded`.
    RecordRun {
        dir: PathBuf,
        meta: Box<RunMeta>,
    },
    /// Answered by `RunMetaUpdated`.
    UpdateRunMeta {
        dir: PathBuf,
        meta: Box<RunMeta>,
    },
    /// `(id, dir)` pairs; answered by `RunsDeleted`.
    DeleteRuns {
        runs: Vec<(String, PathBuf)>,
        prune: bool,
    },
    /// Write the project state atomically; answered by `StateSaved`.
    SaveState {
        path: PathBuf,
        state: Box<ProjectState>,
    },
    /// Answered by `EnvironmentsDiscovered`.
    DiscoverEnvironments(Box<DiscoveryInput>),
    /// Answered by one `EnvironmentProbed` per interpreter.
    ProbeEnvironments(Vec<PathBuf>),
    /// Answered by `EnvironmentChecked`.
    CheckEnvironment {
        program: String,
        python: bool,
    },
    // Front-end
    Notify(Notice),
    /// A test's provisional or final status changed (front-ends may highlight it).
    StatusChanged {
        id: String,
        status: Status,
    },
    /// A run began: reset per-run view state and show its output.
    RunStarted,
    /// The run's process finished (`CoreEvent::Finished` only): reset result
    /// navigation and mark the verdict as fresh. Start failures, startup
    /// cancellation and lost runs end with a `Notify` instead.
    RunEnded,
    /// Show the output of the active run.
    ShowOutput,
    /// The front-end may close now.
    Exit,
    /// Ask the user to pick an environment (first run with several candidates).
    PromptEnvironment,
}
impl Effect {
    /// Whether the engine carries this effect out.
    pub fn is_engine(&self) -> bool {
        matches!(
            self,
            Self::Start(_)
                | Self::Cancel
                | Self::Detach
                | Self::DiscoverLiveRuns { .. }
                | Self::AdoptRun { .. }
                | Self::FinalizeRun { .. }
                | Self::Refresh { .. }
                | Self::ScanHistory { .. }
                | Self::ResolveResultsDir { .. }
                | Self::LoadRun { .. }
                | Self::RecordRun { .. }
                | Self::UpdateRunMeta { .. }
                | Self::DeleteRuns { .. }
                | Self::SaveState { .. }
                | Self::DiscoverEnvironments(_)
                | Self::ProbeEnvironments(_)
                | Self::CheckEnvironment { .. }
        )
    }
}

/// How a finished run ended, most important first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunOutcome {
    Cancelled,
    ReconciliationFailed,
    Failures,
    Passed,
}

/// A typed status message; each front-end words it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    SelectionChanged {
        selected: usize,
        selected_matching: usize,
    },
    CollapsedAll,
    ExpandedAll,
    FiltersApplied {
        matching: usize,
        selected_matching: usize,
    },
    FiltersCancelled,
    FilterInvalidForApply,
    Review {
        tests: usize,
    },
    FilterInvalidForRun {
        error: String,
    },
    PlanFailed {
        error: String,
    },
    RunAlreadyActive,
    WaitForActiveRun,
    NothingToRun {
        label: String,
    },
    NoResultToRerun,
    ResultNotAssociated {
        label: String,
    },
    NoFailuresToRerun,
    NoPreviousRun,
    /// `SetRerunFailed` took effect.
    RerunFailedSet {
        attempts: u32,
    },
    /// A run found at startup is watched again: `running` when it still
    /// runs; `owner` when this RobotRun records it.
    RunAdopted {
        label: String,
        running: bool,
        owner: bool,
    },
    AdoptFailed {
        error: String,
    },
    /// The front-end quits and the run goes on.
    LeavingRun,
    /// Runs that ended while RobotRun was closed are in History now.
    RunsRecovered {
        count: usize,
    },
    /// A run directory's manifest cannot be read; it is left as it is.
    LiveRunUnreadable {
        id: String,
        reason: String,
    },
    /// Other runs of the project are in progress and not watched here:
    /// `AttachRun` watches one (`Session::live_runs`).
    OtherRunsInProgress {
        count: usize,
    },
    /// `SetResultsDir` took effect: runs are kept in `dir` from now on.
    ResultsDirSet {
        dir: PathBuf,
    },
    /// The results folder cannot be used; runs go where they went before.
    ResultsDirInvalid {
        error: String,
    },
    /// The results folder cannot change during a run.
    ResultsDirLocked,
    /// `SetOverrides` took effect.
    OverridesSet {
        scope: crate::overrides::OverrideScope,
    },
    /// `ResetOverrides` cleared a layer (`None`: both).
    OverridesReset {
        scope: Option<crate::overrides::OverrideScope>,
    },
    /// `SetOverrides` was refused; nothing changed.
    OverridesInvalid {
        error: String,
    },
    /// The run started takes the `count` run overrides; the next run has none.
    RunOverridesApplied {
        count: usize,
    },
    /// The last automatic rerun finished; its run and the runs before it are
    /// merged now (`rebot --merge`), whose `RunFinished` gives the verdict.
    /// It replaces the last rerun's `RunFinished`.
    MergingReruns {
        runs: usize,
    },
    /// A run finished with `failed` failures and they are rerun now:
    /// rerun `attempt` of `attempts`. It replaces `RunFinished(Failures)`.
    AutoRerun {
        failed: usize,
        attempt: u32,
        attempts: u32,
    },
    Launching,
    Cancelling {
        quit: bool,
    },
    CancelFailed {
        error: String,
    },
    StartFailed {
        error: String,
    },
    StartCancelled,
    StartLost,
    RunLost,
    RunFinished(RunOutcome),
    Refreshing,
    Refreshed {
        tests: usize,
        elapsed: Duration,
    },
    RefreshFailed {
        error: String,
    },
    // Environments
    EnvironmentSelected {
        name: String,
        robot: Option<String>,
    },
    EnvironmentWithoutRobot {
        name: String,
    },
    /// Selecting is refused while a run or merge is active.
    EnvironmentLocked,
    EnvironmentsRefreshed {
        found: usize,
    },
    /// `environments.default` names no discovered environment; it is ignored.
    EnvironmentDefaultNotFound {
        default: String,
    },
    // History
    ResultsReset,
    MergeNeedsTwoRuns,
    RunUnavailable {
        id: String,
        reason: String,
    },
    RunsDeleted {
        count: usize,
        errors: Vec<String>,
        prune: bool,
    },
    RunPinned {
        pinned: bool,
    },
    HistoryFailed {
        error: String,
    },
    // State and configuration
    StateUnreadable {
        error: String,
    },
    StateSaveFailed {
        error: String,
    },
    /// A `<project>/robotrun.toml` exists and is ignored.
    ProjectConfigIgnored {
        path: PathBuf,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_start_cancel_and_refresh_are_engine_effects() {
        assert!(Effect::Cancel.is_engine());
        assert!(
            Effect::Refresh {
                root: PathBuf::new(),
                respect_gitignore: true
            }
            .is_engine()
        );
        for effect in [
            Effect::Notify(Notice::Refreshing),
            Effect::RunStarted,
            Effect::RunEnded,
            Effect::ShowOutput,
            Effect::Exit,
        ] {
            assert!(!effect.is_engine(), "{effect:?}");
        }
    }
    #[test]
    fn history_state_and_environment_work_is_engine_work_and_the_prompt_is_not() {
        let meta = || Box::new(RunMeta::default());
        for effect in [
            Effect::ScanHistory {
                dir: PathBuf::new(),
            },
            Effect::LoadRun {
                id: "run".into(),
                output: PathBuf::new(),
            },
            Effect::RecordRun {
                dir: PathBuf::new(),
                meta: meta(),
            },
            Effect::UpdateRunMeta {
                dir: PathBuf::new(),
                meta: meta(),
            },
            Effect::DeleteRuns {
                runs: vec![],
                prune: true,
            },
            Effect::SaveState {
                path: PathBuf::new(),
                state: Box::default(),
            },
            Effect::DiscoverEnvironments(Box::new(DiscoveryInput {
                project: PathBuf::new(),
                home: PathBuf::new(),
                vars: Default::default(),
                search_paths: vec![],
                include: vec![],
            })),
            Effect::ProbeEnvironments(vec![]),
            Effect::CheckEnvironment {
                program: "robot".into(),
                python: false,
            },
            Effect::Detach,
            Effect::DiscoverLiveRuns {
                dir: PathBuf::new(),
                project: PathBuf::new(),
            },
            Effect::AdoptRun {
                dir: PathBuf::new(),
            },
            Effect::FinalizeRun {
                dir: PathBuf::new(),
            },
        ] {
            assert!(effect.is_engine(), "{effect:?}");
        }
        assert!(!Effect::PromptEnvironment.is_engine());
        assert!(!Effect::Notify(Notice::ResultsReset).is_engine());
    }
    #[test]
    fn operators_append_their_tokens() {
        let tokens: Vec<_> = [
            Operator::And,
            Operator::Or,
            Operator::Not,
            Operator::Open,
            Operator::Close,
        ]
        .map(Operator::token)
        .into();
        assert_eq!(tokens, ["AND", "OR", "NOT", "(", ")"]);
    }
}
