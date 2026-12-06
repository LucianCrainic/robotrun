//! History effects: `ScanHistory`, `LoadRun`, `RecordRun`, `UpdateRunMeta`,
//! `DeleteRuns` (ADR 0002 D5). The engine stamps the wall-clock start of
//! `RecordRun`; `Session` never reads the clock.
//!
//! Skeleton: Phase 1c fills in `History::start`.
use super::Job;
use crate::protocol::Effect;

/// Engine-side history state.
#[derive(Debug, Default)]
pub(super) struct History;

impl History {
    /// The jobs that carry out one history effect.
    ///
    /// Stub: none, so nothing is answered.
    pub(super) fn start(&mut self, effect: Effect) -> Vec<Job> {
        let _ = effect;
        vec![]
    }
}
