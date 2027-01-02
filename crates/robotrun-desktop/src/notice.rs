//! How the web front-end words session notices (each front-end words its own;
//! the text follows the TUI's, minus its key hints).
use robotrun_core::{
    overrides::OverrideScope,
    protocol::{Notice, RunOutcome},
};

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// Notices the browser shows as errors (they stay until dismissed).
pub fn is_error(notice: &Notice) -> bool {
    match notice {
        Notice::FilterInvalidForApply
        | Notice::FilterInvalidForRun { .. }
        | Notice::PlanFailed { .. }
        | Notice::CancelFailed { .. }
        | Notice::StartFailed { .. }
        | Notice::StartLost
        | Notice::RunLost
        | Notice::RunFinished(RunOutcome::ReconciliationFailed)
        | Notice::RefreshFailed { .. }
        | Notice::EnvironmentWithoutRobot { .. }
        | Notice::EnvironmentDefaultNotFound { .. }
        | Notice::RunUnavailable { .. }
        | Notice::HistoryFailed { .. }
        | Notice::StateUnreadable { .. }
        | Notice::StateSaveFailed { .. }
        | Notice::OverridesInvalid { .. }
        | Notice::ResultsDirInvalid { .. }
        | Notice::AdoptFailed { .. }
        | Notice::LiveRunUnreadable { .. } => true,
        Notice::RunsDeleted { errors, .. } => !errors.is_empty(),
        _ => false,
    }
}

/// Notices the browser does not toast: the screen already shows them
/// (selection counts, the launching header, the review dialog).
pub fn is_quiet(notice: &Notice) -> bool {
    matches!(
        notice,
        Notice::SelectionChanged { .. } | Notice::Launching | Notice::Review { .. }
    )
}

pub fn text(notice: &Notice) -> String {
    match notice {
        Notice::SelectionChanged {
            selected,
            selected_matching,
        } => format!("{selected} selected · {selected_matching} selected matching filters"),
        Notice::CollapsedAll => "Collapsed every group".into(),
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
        Notice::OverridesSet { scope } => match scope {
            OverrideScope::Persistent => "Saved overrides updated: every run uses them".into(),
            OverrideScope::Run => "Next-run overrides updated".into(),
        },
        Notice::OverridesReset { scope } => match scope {
            Some(OverrideScope::Persistent) => "Saved overrides cleared".into(),
            Some(OverrideScope::Run) => "Next-run overrides cleared".into(),
            None => "Overrides cleared: runs use the configuration as it is".into(),
        },
        Notice::OverridesInvalid { error } => format!("Overrides not applied: {error}"),
        Notice::ResultsDirSet { dir } => format!("Runs are kept in {}", dir.display()),
        Notice::ResultsDirInvalid { error } => format!("Results folder not used: {error}"),
        Notice::ResultsDirLocked => {
            "Wait for the active run before changing the results folder".into()
        }
        Notice::RunAdopted {
            label,
            running,
            owner,
        } => {
            let label = if label.is_empty() {
                "a run"
            } else {
                label.as_str()
            };
            match (running, owner) {
                (true, true) => format!("Reconnected to {label}, still running"),
                (true, false) => {
                    format!("Watching {label}, still running; another RobotRun records it")
                }
                (false, _) => format!("{label} finished while RobotRun was closed"),
            }
        }
        Notice::AdoptFailed { error } => format!("Cannot reconnect to the run: {error}"),
        Notice::LeavingRun => "The run goes on: the next RobotRun reconnects to it".into(),
        Notice::RunsRecovered { count } => format!(
            "{count} run{} that ended while RobotRun was closed {} in History",
            plural(*count),
            if *count == 1 { "is" } else { "are" }
        ),
        Notice::LiveRunUnreadable { id, reason } => {
            format!("Run {id} cannot be recovered: {reason}")
        }
        Notice::OtherRunsInProgress { count } => format!(
            "{count} other run{} of this project {} in progress · History lists them: Attach watches one here",
            plural(*count),
            if *count == 1 { "is" } else { "are" }
        ),
        Notice::RunOverridesApplied { count } => format!(
            "This run uses {count} next-run override{}; the next run has none",
            plural(*count)
        ),
        Notice::RerunFailedSet { attempts: 0 } => {
            "Failed tests are no longer rerun automatically".into()
        }
        Notice::RerunFailedSet { attempts: 1 } => {
            "Failed tests are rerun once automatically when a run ends".into()
        }
        Notice::RerunFailedSet { attempts } => {
            format!("Failed tests are rerun automatically, up to {attempts} times")
        }
        Notice::MergingReruns { runs } => {
            format!("Merging the run and its reruns ({runs} runs) into one report…")
        }
        Notice::AutoRerun {
            failed,
            attempt,
            attempts,
        } => format!("{failed} failed · rerunning them ({attempt} of {attempts})"),
        Notice::Launching => "Checking Robot Framework environment…".into(),
        Notice::Cancelling { quit: true } => "Cancelling execution".into(),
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
            "Execution ended; result reconciliation failed. See the console.".into()
        }
        Notice::RunFinished(RunOutcome::Failures) => "Run failed".into(),
        Notice::RunFinished(RunOutcome::Passed) => "Run passed".into(),
        Notice::Refreshing => "Refreshing project…".into(),
        Notice::Refreshed { tests, elapsed } => format!("Refreshed {tests} tests in {elapsed:.0?}"),
        Notice::RefreshFailed { error } => format!("Refresh failed: {error}"),
        Notice::EnvironmentSelected {
            name,
            robot: Some(robot),
        } => format!("Using {name} · Robot {robot}"),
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
        Notice::EnvironmentDefaultNotFound { default } => {
            format!("environments.default \"{default}\" matches no environment; it is ignored")
        }
        Notice::ResultsReset => "Results cleared · nothing was deleted".into(),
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
        Notice::StateUnreadable { error } => format!("Ignoring unreadable project state: {error}"),
        Notice::StateSaveFailed { error } => format!("Cannot save project state: {error}"),
        Notice::ProjectConfigIgnored { path } => format!(
            "{} is ignored · use --config or robotrun --init-config",
            path.display()
        ),
    }
}
