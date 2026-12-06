//! Messages between front-ends, the `Session` and the `Engine` (ADR 0001 §3).
//! Front-ends send `Command`s; the session answers with `Effect`s; the engine
//! carries out engine effects and reports `CoreEvent`s back to the session.
use crate::{
    execution::{
        ExecutionPlan,
        results::{RunResults, Status},
    },
    model::Project,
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
    ToggleExpanded { key: String },
    SetExpanded { key: String, expanded: bool },
    ExpandAll,
    CollapseAll,
    // Selection and scope
    ToggleSelection { key: String },
    SelectAllMatching,
    ClearSelection,
    CycleScope { forward: bool },
    // Filters: edits are a live preview; Begin snapshots, Cancel restores, Apply commits.
    BeginFilterEdit,
    SetFilterField { field: FilterField, value: String },
    AddTag { tag: String },
    AppendOperator(Operator),
    RemoveLastTerm,
    ClearFilter,
    ApplyFilterEdit,
    CancelFilterEdit,
    // Review and run
    ReviewSelection,
    ReviewNode { key: String },
    ReviewResult { index: usize },
    ReviewFailed,
    ReviewLastRun,
    CloseReview,
    ConfirmRun,
    RequestCancel,
    ConfirmCancel,
    DismissCancel,
    Quit,
    Refresh,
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
    Finished {
        code: Option<i32>,
        cancelled: bool,
        elapsed: Duration,
        results: Result<RunResults, String>,
    },
    /// The run's event stream closed without `Finished`.
    RunLost,
    CancelFailed {
        error: String,
    },
    Refreshed(Project),
    RefreshFailed {
        error: String,
    },
}

/// Work requested by the session: engine effects and front-end directives,
/// in the order they must happen (ADR 0001 D4).
#[derive(Debug)]
pub enum Effect {
    // Engine
    Start(Box<ExecutionPlan>),
    Cancel,
    Refresh {
        root: PathBuf,
        respect_gitignore: bool,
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
}
impl Effect {
    /// Whether the engine carries this effect out.
    pub fn is_engine(&self) -> bool {
        matches!(self, Self::Start(_) | Self::Cancel | Self::Refresh { .. })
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
