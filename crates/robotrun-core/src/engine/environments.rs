//! Environment effects: `DiscoverEnvironments`, `ProbeEnvironments` (at most
//! `PROBE_PARALLELISM` at once, `PROBE_TIMEOUT` each, cached by interpreter
//! path and mtime) and `CheckEnvironment` (ADR 0002 D4).
//!
//! Skeleton: Phase 1b fills in `Environments::start`.
use super::Job;
use crate::protocol::Effect;

/// Engine-side environment state (the probe cache).
#[derive(Debug, Default)]
pub(super) struct Environments;

impl Environments {
    /// The jobs that carry out one environment effect.
    ///
    /// Stub: none, so nothing is answered.
    pub(super) fn start(&mut self, effect: Effect) -> Vec<Job> {
        let _ = effect;
        vec![]
    }
}
