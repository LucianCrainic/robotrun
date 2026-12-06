//! Per-project state: what is remembered and when it is saved (ADR 0002 D3).
//! `SaveState` is emitted only when a state path is known (never without `restore`).
//!
//! Skeleton: Phase 1a fills in the bodies marked "Stub".
use super::Session;
use crate::{
    protocol::{Command, CoreEvent, Effect, Notice},
    state::ProjectState,
};
use std::{path::PathBuf, time::Instant};

impl Session {
    /// The project state as it would be saved now.
    pub fn state(&self) -> &ProjectState {
        &self.state
    }

    /// `SetFrontendState`.
    ///
    /// Stub: ignored.
    pub(super) fn apply_state(&mut self, command: Command, now: Instant) -> Vec<Effect> {
        let _ = (command, now);
        vec![]
    }

    /// `StateSaved`.
    ///
    /// Stub: ignored.
    pub(super) fn handle_state(&mut self, event: CoreEvent, now: Instant) -> Vec<Effect> {
        let _ = (event, now);
        vec![]
    }

    /// Part of `restore` (runs first): adopt the loaded state and its path, and
    /// report the state warning and startup notices.
    ///
    /// Stub: stores the state and path; reports nothing.
    pub(super) fn restore_state(
        &mut self,
        path: Option<PathBuf>,
        state: ProjectState,
        warning: Option<String>,
        notices: Vec<Notice>,
        now: Instant,
    ) -> Vec<Effect> {
        let _ = (warning, notices, now);
        self.state_path = path;
        self.state = state;
        vec![]
    }

    /// A tree expansion command ran (the expanded set may be unchanged).
    ///
    /// Stub: nothing.
    pub(super) fn expansion_changed(&mut self) -> Vec<Effect> {
        vec![]
    }

    /// One `SaveState` of the current state, when a state path is known; used
    /// before `Exit` and after every remembered change.
    ///
    /// Stub: nothing.
    pub(super) fn save_state(&mut self) -> Vec<Effect> {
        let _ = &self.state_path;
        vec![]
    }
}
