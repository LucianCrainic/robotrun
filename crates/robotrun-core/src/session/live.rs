//! Runs that outlive their front-end (ADR 0003 D5, D6): finding them when a
//! project opens, adopting one, finalizing the others, attaching to another,
//! and quitting while a run goes on.
use super::{Session, notify};
use crate::{
    execution::{
        live::{LiveRun, LiveState},
        runner::Adopted,
    },
    history::EnvRecord,
    protocol::{CoreEvent, Effect, Notice},
};
use std::time::Instant;

/// A run this session watches but did not start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adoption {
    /// This RobotRun holds the run's lease: it records the run. A watcher
    /// that is not the owner shows the run and can stop it, nothing more.
    pub owner: bool,
    /// The run had ended before it was adopted: it never starts reruns.
    pub ended: bool,
    pub started_unix_ms: u64,
    pub environment: Option<EnvRecord>,
}

impl Session {
    /// Part of `restore`: look for runs a previous RobotRun left.
    pub(super) fn discover_live_runs(&self) -> Effect {
        Effect::DiscoverLiveRuns {
            dir: self.history_dir(),
            project: self.project.root.clone(),
        }
    }

    pub(super) fn handle_live(&mut self, event: CoreEvent, now: Instant) -> Vec<Effect> {
        match event {
            CoreEvent::LiveRuns(Ok(runs)) => self.live_runs_found(runs),
            CoreEvent::LiveRuns(Err(error)) => notify(Notice::HistoryFailed { error }),
            CoreEvent::RunAdopted(adopted) => self.run_adopted(*adopted, now),
            CoreEvent::AdoptFailed { error } => {
                self.adopting = None;
                notify(Notice::AdoptFailed { error })
            }
            CoreEvent::RunOwnership { owner } => {
                if let Some(adoption) = &mut self.run.adoption {
                    adoption.owner = owner;
                }
                vec![]
            }
            CoreEvent::RunFinalized { id, result } => {
                self.finalizing = self.finalizing.saturating_sub(1);
                let mut effects = match result {
                    Ok(()) => {
                        self.recovered += 1;
                        vec![]
                    }
                    Err(error) => notify(Notice::HistoryFailed {
                        error: format!("{id}: {error}"),
                    }),
                };
                if self.finalizing == 0 && self.recovered > 0 {
                    effects.push(Effect::Notify(Notice::RunsRecovered {
                        count: std::mem::take(&mut self.recovered),
                    }));
                    effects.push(Effect::ScanHistory {
                        dir: self.history_dir(),
                    });
                }
                effects
            }
            _ => vec![],
        }
    }

    /// Adopt the newest running run, else the newest that ended unwatched;
    /// finalize the others that ended; list the other running ones.
    fn live_runs_found(&mut self, runs: Vec<LiveRun>) -> Vec<Effect> {
        if std::mem::replace(&mut self.recovered_live_runs, true) {
            self.list_live_runs(runs);
            return vec![];
        }
        let mut effects = vec![];
        let idle = !self.run.active() && self.adopting.is_none();
        let adopt = idle
            .then(|| {
                (runs.iter().find(|run| run.state == LiveState::Running)).or_else(|| {
                    (runs.iter()).find(|run| {
                        matches!(run.state, LiveState::Finished | LiveState::Interrupted)
                    })
                })
            })
            .flatten()
            .map(|run| run.dir.clone());
        self.live_runs.clear();
        for run in runs {
            if Some(&run.dir) == adopt.as_ref() {
                continue;
            }
            match &run.state {
                LiveState::Running => self.live_runs.push(run),
                LiveState::Finished | LiveState::Interrupted => {
                    self.finalizing += 1;
                    effects.push(Effect::FinalizeRun { dir: run.dir });
                }
                LiveState::Unreadable(reason) => {
                    effects.push(Effect::Notify(Notice::LiveRunUnreadable {
                        id: run.id.clone(),
                        reason: reason.clone(),
                    }));
                }
            }
        }
        if !self.live_runs.is_empty() {
            effects.push(Effect::Notify(Notice::OtherRunsInProgress {
                count: self.live_runs.len(),
            }));
        }
        if let Some(dir) = adopt {
            self.adopting = Some(dir.clone());
            effects.insert(0, Effect::AdoptRun { dir });
        }
        effects
    }

    /// The running ones, but not the run shown here.
    fn list_live_runs(&mut self, runs: Vec<LiveRun>) {
        let own = (self.run.active())
            .then_some(self.run.last_plan.as_ref())
            .flatten()
            .map(|plan| plan.output_dir.clone());
        let adopting = self.adopting.clone();
        self.live_runs = (runs.into_iter())
            .filter(|run| run.state == LiveState::Running)
            .filter(|run| Some(&run.dir) != own.as_ref() && Some(&run.dir) != adopting.as_ref())
            .collect();
    }

    fn run_adopted(&mut self, adopted: Adopted, now: Instant) -> Vec<Effect> {
        let dir = adopted.plan.output_dir.clone();
        self.adopting = None;
        self.live_runs.retain(|run| run.dir != dir);
        self.run_label = adopted.plan.info.label.clone();
        self.rerun_attempt = 0;
        self.rerun_chain.clear();
        self.chain_overrides = Default::default();
        let adoption = Adoption {
            owner: adopted.owner,
            ended: adopted.ended,
            started_unix_ms: adopted.started_unix_ms,
            environment: adopted.plan.info.environment.clone(),
        };
        let label = self.run_label.clone();
        self.start_state(adopted.plan, now);
        self.run.started = Some(now.checked_sub(adopted.elapsed).unwrap_or(now));
        self.run.adoption = Some(adoption);
        vec![
            Effect::RunStarted,
            Effect::Notify(Notice::RunAdopted {
                label,
                running: !adopted.ended,
                owner: adopted.owner,
            }),
        ]
    }

    /// `QuitLeavingRun`: quit, and the run goes on.
    pub(super) fn quit_leaving_run(&mut self) -> Vec<Effect> {
        self.cancel_prompt = None;
        let mut effects = self.save_state();
        if self.run.active() {
            effects.push(Effect::Notify(Notice::LeavingRun));
            effects.push(Effect::Detach);
        }
        effects.push(Effect::Exit);
        effects
    }

    /// `AttachRun`: watch another running run of the project.
    pub(super) fn attach_run(&mut self, id: &str) -> Vec<Effect> {
        if self.run.active() || self.adopting.is_some() {
            return notify(Notice::RunAlreadyActive);
        }
        let Some(run) = self.live_runs.iter().find(|run| run.id == id) else {
            return notify(Notice::AdoptFailed {
                error: format!("No run {id} is in progress"),
            });
        };
        self.adopting = Some(run.dir.clone());
        vec![Effect::AdoptRun {
            dir: run.dir.clone(),
        }]
    }

    /// Other runs of the project in progress, newest first.
    pub fn live_runs(&self) -> &[LiveRun] {
        &self.live_runs
    }

    /// A run found at startup is being adopted.
    pub fn adopting(&self) -> bool {
        self.adopting.is_some()
    }
}
