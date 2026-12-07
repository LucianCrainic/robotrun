//! Per-project state: what is remembered and when it is saved (ADR 0002 D3).
//! `SaveState` is emitted only when a state path is known (never without `restore`).
use super::{Session, notify};
use crate::{
    protocol::{Command, CoreEvent, Effect, Notice},
    state::ProjectState,
    tree::NodeKind,
};
use std::{path::PathBuf, time::Instant};

impl Session {
    /// The project state as it would be saved now.
    pub fn state(&self) -> &ProjectState {
        &self.state
    }

    /// `SetFrontendState`: one `SaveState` when the front-end's table changed.
    pub(super) fn apply_state(&mut self, command: Command, _now: Instant) -> Vec<Effect> {
        let Command::SetFrontendState { frontend, state } = command else {
            return vec![];
        };
        if self.state.frontends.get(&frontend) == Some(&state.0) {
            return vec![];
        }
        self.state.frontends.insert(frontend, state.0);
        self.save_state()
    }

    /// `StateSaved`: a failed save is reported; the next save tries again.
    pub(super) fn handle_state(&mut self, event: CoreEvent, _now: Instant) -> Vec<Effect> {
        match event {
            CoreEvent::StateSaved { result: Err(error) } => {
                notify(Notice::StateSaveFailed { error })
            }
            _ => vec![],
        }
    }

    /// Part of `restore` (runs first): adopt the loaded state and its path,
    /// report the state warning and the startup notices, and collapse the
    /// remembered groups that still exist.
    pub(super) fn restore_state(
        &mut self,
        path: Option<PathBuf>,
        state: ProjectState,
        warning: Option<String>,
        notices: Vec<Notice>,
        _now: Instant,
    ) -> Vec<Effect> {
        self.state_path = path;
        self.state = state;
        for key in &self.state.collapsed {
            if self
                .tree
                .find(key)
                .is_some_and(|node| node.kind != NodeKind::Test)
            {
                self.tree.set_expanded(key, false);
            }
        }
        let warning = warning.map(|error| Notice::StateUnreadable { error });
        warning
            .into_iter()
            .chain(notices)
            .map(Effect::Notify)
            .collect()
    }

    /// A tree expansion command ran (the expanded set may be unchanged): record
    /// the collapsed groups and save when they changed.
    pub(super) fn expansion_changed(&mut self) -> Vec<Effect> {
        let expanded = self.tree.expanded();
        let collapsed: Vec<String> = (self.tree.nodes().iter())
            .filter(|node| node.kind != NodeKind::Test && !expanded.contains(&node.key))
            .map(|node| node.key.clone())
            .collect();
        if collapsed == self.state.collapsed {
            return vec![];
        }
        self.state.collapsed = collapsed;
        self.save_state()
    }

    /// One `SaveState` of the current state, when a state path is known; used
    /// before `Exit` and after every remembered change.
    pub(super) fn save_state(&mut self) -> Vec<Effect> {
        match &self.state_path {
            Some(path) => vec![Effect::SaveState {
                path: path.clone(),
                state: Box::new(self.state.clone()),
            }],
            None => vec![],
        }
    }
}
