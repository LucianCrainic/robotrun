//! Execution overrides in the session (ADR 0003 D2): the persistent layer
//! lives in the project state, the run layer here until a run starts, which
//! takes it for itself and its automatic reruns.
use super::{Review, Session};
use crate::{
    overrides::{self, EnvEntry, OverrideScope, Overrides, SettingRow},
    protocol::{Effect, Notice},
    robot_options::OUTPUT_DIR,
};

impl Session {
    /// `SetOverrides`: replace one layer. Invalid overrides change nothing.
    pub(super) fn set_overrides(&mut self, scope: OverrideScope, next: Overrides) -> Vec<Effect> {
        if let Err(error) = next.validate() {
            return vec![Effect::Notify(Notice::OverridesInvalid {
                error: error.to_string(),
            })];
        }
        if self.overrides(scope) == &next {
            return vec![];
        }
        let mut effects = vec![];
        match scope {
            OverrideScope::Persistent => {
                self.state.overrides = next;
                effects.extend(self.save_state());
            }
            OverrideScope::Run => self.run_overrides = next,
        }
        effects.push(Effect::Notify(Notice::OverridesSet { scope }));
        effects.extend(self.replan_review());
        effects
    }

    /// `ResetOverrides`: clear one layer, or both (`None`).
    pub(super) fn reset_overrides(&mut self, scope: Option<OverrideScope>) -> Vec<Effect> {
        let persistent = scope != Some(OverrideScope::Run) && !self.state.overrides.is_empty();
        let run = scope != Some(OverrideScope::Persistent) && !self.run_overrides.is_empty();
        if !persistent && !run {
            return vec![];
        }
        let mut effects = vec![];
        if persistent {
            self.state.overrides = Overrides::default();
            effects.extend(self.save_state());
        }
        if run {
            self.run_overrides = Overrides::default();
        }
        effects.push(Effect::Notify(Notice::OverridesReset { scope }));
        effects.extend(self.replan_review());
        effects
    }

    /// An open review shows the plan with the overrides it would run with.
    pub(super) fn replan_review(&mut self) -> Vec<Effect> {
        match self.review.take() {
            Some(Review { target, plan }) if !self.is_merge_review(&plan) => {
                // The review's notice is dropped: the overrides' notice says why.
                self.update_preview(target);
                vec![]
            }
            review => {
                self.review = review;
                vec![]
            }
        }
    }

    pub(super) fn is_merge_review(
        &self,
        plan: &Result<crate::execution::ExecutionPlan, super::ReviewBlocked>,
    ) -> bool {
        matches!(plan, Ok(plan) if !matches!(plan.kind, crate::execution::planner::PlanKind::Run))
    }

    /// A layer as it stands. The run layer is what the next run takes.
    pub fn overrides(&self, scope: OverrideScope) -> &Overrides {
        match scope {
            OverrideScope::Persistent => &self.state.overrides,
            OverrideScope::Run => &self.run_overrides,
        }
    }

    /// The run layer the active run (and its reruns) took; empty when none.
    pub fn active_run_overrides(&self) -> &Overrides {
        &self.chain_overrides
    }

    /// Every Robot option with its value per layer. The results folder is the
    /// project's own setting (`SetResultsDir`): it is for every run.
    pub fn override_settings(&self) -> Vec<SettingRow> {
        let mut rows =
            overrides::settings(&self.config, &self.state.overrides, &self.run_overrides);
        if let Some(row) = rows.iter_mut().find(|row| row.key == OUTPUT_DIR) {
            row.base = vec![self.configured_output_dir.display().to_string()];
            row.persistent = self.state.results_dir.iter().cloned().collect();
        }
        rows
    }

    /// The environment the next run's process gets, by name. Reads RobotRun's
    /// own environment: call it when it is shown, not on every frame.
    pub fn run_environment_view(&self) -> Vec<EnvEntry> {
        let (_, _, venv) = self.run_program();
        overrides::environment(
            crate::child_env::vars(),
            &self.state.overrides,
            &self.run_overrides,
            venv.as_deref(),
        )
    }

    /// `config` with the persistent layer and `run` merged in, when either
    /// overrides anything.
    pub(super) fn with_overrides<'a>(
        &self,
        config: std::borrow::Cow<'a, crate::config::Config>,
        run: &Overrides,
    ) -> std::borrow::Cow<'a, crate::config::Config> {
        if self.state.overrides.is_empty() && run.is_empty() {
            return config;
        }
        std::borrow::Cow::Owned(overrides::apply(
            &config,
            &[&self.state.overrides, run],
            &self.project_dir(),
        ))
    }

    /// A run the user started takes the run layer: the layer is empty again
    /// for the run after it.
    pub(super) fn take_run_overrides(&mut self) -> Vec<Effect> {
        self.chain_overrides = std::mem::take(&mut self.run_overrides);
        match self.chain_overrides.count() {
            0 => vec![],
            count => vec![Effect::Notify(Notice::RunOverridesApplied { count })],
        }
    }
}
