//! Run history: the entry list, the viewed run, reset, pin, delete, merge and
//! retention (ADR 0002 D5, D6).
//!
//! Skeleton: Phase 1c fills in the bodies marked "Stub". Reads of the viewed
//! run that predate ADR 0002 (`status_of`, `progress`, `ReviewFailed`,
//! `ReviewResult`, `result_test_id`) still live in `mod.rs` and read `RunState`.
use super::{Session, Verdict};
use crate::{
    execution::{ExecutionPlan, results::TestResult},
    history::HistoryEntry,
    protocol::{Command, CoreEvent, Effect},
};
use std::{collections::HashMap, time::Instant};

/// The history entry whose statuses the tree shows, with its results
/// associated to the project's tests.
#[derive(Debug)]
#[expect(
    dead_code,
    reason = "skeleton: Phase 1c builds and reads the viewed run"
)]
pub(super) struct ViewedRun {
    pub(super) id: String,
    pub(super) results: Vec<TestResult>,
    /// Test id to the index of its uniquely associated result.
    pub(super) result_by_id: HashMap<String, usize>,
    /// Per result: the project test it is associated with.
    pub(super) result_tests: Vec<Option<usize>>,
}

impl Session {
    /// Every run, newest first.
    pub fn history(&self) -> &[HistoryEntry] {
        &self.history
    }
    pub fn history_entry(&self, id: &str) -> Option<&HistoryEntry> {
        self.history.iter().find(|entry| entry.id == id)
    }
    /// The run whose statuses the tree shows; `None` while reset or before any run.
    pub fn viewed(&self) -> Option<&HistoryEntry> {
        self.history_entry(&self.viewed.as_ref()?.id)
    }
    /// Whether the active run is the viewed one.
    ///
    /// Stub: always false.
    pub fn viewing_active(&self) -> bool {
        false
    }
    pub fn results_reset(&self) -> bool {
        self.state.results_reset
    }
    /// The result of project test `test` in the viewed run.
    pub fn test_result(&self, test: usize) -> Option<&TestResult> {
        let viewed = self.viewed.as_ref()?;
        let index = *viewed.result_by_id.get(&self.project.tests[test].id)?;
        viewed.results.get(index)
    }
    /// The viewed run's verdict.
    ///
    /// Stub: the session's own run (`RunState::verdict`).
    pub fn viewed_verdict(&self) -> Verdict {
        self.run.verdict()
    }
    /// Run ids awaiting `ConfirmDelete`.
    pub fn pending_delete(&self) -> Option<&[String]> {
        self.pending_delete.as_deref()
    }

    /// `RefreshHistory`, `ViewRun`, `FocusRun`, `ResetResults`, `MergeRuns`,
    /// `TogglePin`, `DeleteRuns`, `ConfirmDelete`, `DismissDelete`.
    ///
    /// Stub: ignored.
    pub(super) fn apply_history(&mut self, command: Command, now: Instant) -> Vec<Effect> {
        let _ = (command, now);
        vec![]
    }

    /// `HistoryScanned`, `RunLoaded`, `RunRecorded`, `RunsDeleted`, `RunMetaUpdated`.
    ///
    /// Stub: ignored.
    pub(super) fn handle_history(&mut self, event: CoreEvent, now: Instant) -> Vec<Effect> {
        let _ = (event, now);
        vec![]
    }

    /// Part of `restore`: scan the history directory.
    ///
    /// Stub: nothing.
    pub(super) fn restore_history(&mut self, now: Instant) -> Vec<Effect> {
        let _ = now;
        vec![]
    }

    /// `ConfirmRun` started `plan`: effects between `Notify(Launching)` and
    /// `Start` (retention: `DeleteRuns { prune: true }`, only when something is pruned).
    ///
    /// Stub: nothing.
    pub(super) fn history_run_started(&mut self, plan: &ExecutionPlan) -> Vec<Effect> {
        let _ = plan;
        vec![]
    }

    /// `Finished` was handled (`self.run` holds the outcome): effects after
    /// `Notify(RunFinished)` and before a quit's `Exit` (`RecordRun`).
    ///
    /// Stub: nothing.
    pub(super) fn history_run_finished(&mut self) -> Vec<Effect> {
        vec![]
    }
}
