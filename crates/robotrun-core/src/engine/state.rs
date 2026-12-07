//! `SaveState`: atomic writes of the project state (ADR 0002 D3). Saves of one
//! path land in the order they were requested: each save takes a sequence
//! number, writes under the path's lock, and is skipped when a later save of
//! the same path has already been written (the later one supersedes it).
use super::Job;
use crate::{
    protocol::{CoreEvent, Effect},
    state::StateStore,
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// Engine-side state-file bookkeeping.
#[derive(Debug, Default)]
pub(super) struct State {
    /// Per path: the sequence number of the last save written.
    paths: HashMap<PathBuf, Arc<Mutex<u64>>>,
    next: u64,
}

impl State {
    /// The job that carries out one `SaveState`; it always answers `StateSaved`.
    pub(super) fn start(&mut self, effect: Effect) -> Vec<Job> {
        let Effect::SaveState { path, state } = effect else {
            return vec![];
        };
        self.next += 1;
        let sequence = self.next;
        let written = self.paths.entry(path.clone()).or_default().clone();
        vec![Box::pin(async move {
            let save = tokio::task::spawn_blocking(move || {
                let mut written = written.lock().unwrap_or_else(|poison| poison.into_inner());
                if *written > sequence {
                    return Ok(());
                }
                StateStore::save(&path, &state).map_err(|error| format!("{error:#}"))?;
                *written = sequence;
                Ok(())
            });
            let result = save
                .await
                .unwrap_or_else(|error| Err(format!("state save task failed: {error}")));
            vec![CoreEvent::StateSaved { result }]
        })]
    }
}
