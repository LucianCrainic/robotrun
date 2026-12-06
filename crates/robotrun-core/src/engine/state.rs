//! `SaveState`: atomic writes of the project state (ADR 0002 D3). Saves of one
//! path must land in the order they were requested.
//!
//! Skeleton: Phase 1a fills in `State::start`.
use super::Job;
use crate::protocol::Effect;

/// Engine-side state-file bookkeeping.
#[derive(Debug, Default)]
pub(super) struct State;

impl State {
    /// The jobs that carry out one `SaveState`.
    ///
    /// Stub: none, so nothing is written or answered.
    pub(super) fn start(&mut self, effect: Effect) -> Vec<Job> {
        let _ = effect;
        vec![]
    }
}
