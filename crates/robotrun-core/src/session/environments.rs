//! Environment selection: discovery results, probes, the active environment
//! and how plans use it (ADR 0002 D4).
//!
//! Skeleton: Phase 1b fills in the bodies marked "Stub".
use super::Session;
use crate::{
    config::Config,
    environments::{ActiveEnvironment, DiscoveryInput, EnvReason, Environment},
    execution::{ExecutionPlan, Scope, plan},
    protocol::{Command, CoreEvent, Effect},
};
use std::{collections::HashSet, time::Instant};

/// The environment before `restore`: the CLI's executable, else `robot.command` on `PATH`.
pub(super) fn initial_environment(config: &Config) -> ActiveEnvironment {
    let reason = if config.executable_override {
        EnvReason::Cli
    } else {
        EnvReason::Path
    };
    match &config.python {
        Some(python) => ActiveEnvironment::Command {
            program: python.clone(),
            python: true,
            reason,
        },
        None => ActiveEnvironment::Command {
            program: config.robot.clone(),
            python: false,
            reason,
        },
    }
}

impl Session {
    /// Every discovered environment, in display order.
    pub fn environments(&self) -> &[Environment] {
        &self.environments
    }
    /// What a run uses now.
    pub fn environment(&self) -> &ActiveEnvironment {
        &self.environment
    }
    /// The active environment's entry, when it is a discovered environment.
    pub fn active_environment(&self) -> Option<&Environment> {
        match &self.environment {
            ActiveEnvironment::Environment { interpreter, .. } => self
                .environments
                .iter()
                .find(|environment| &environment.interpreter == interpreter),
            _ => None,
        }
    }
    /// Why the active environment may not run (from `CheckEnvironment`).
    pub fn environment_warning(&self) -> Option<&str> {
        self.environment_warning.as_deref()
    }

    /// `RefreshEnvironments`, `SelectEnvironment`, `SelectRobotCommand`.
    ///
    /// Stub: ignored.
    pub(super) fn apply_environments(&mut self, command: Command, now: Instant) -> Vec<Effect> {
        let _ = (command, now);
        vec![]
    }

    /// `EnvironmentsDiscovered`, `EnvironmentProbed`, `EnvironmentChecked`.
    ///
    /// Stub: ignored.
    pub(super) fn handle_environments(&mut self, event: CoreEvent, now: Instant) -> Vec<Effect> {
        let _ = (event, now);
        vec![]
    }

    /// Part of `restore`: start discovery and resolve the startup environment
    /// (reads `self.state` for the remembered one).
    ///
    /// Stub: nothing.
    pub(super) fn restore_environments(
        &mut self,
        discovery: Option<DiscoveryInput>,
        now: Instant,
    ) -> Vec<Effect> {
        let _ = (discovery, now);
        vec![]
    }

    /// Plan a test run of `selected` in `scope` with the active environment.
    ///
    /// Stub: plans with the configured executable, as in ADR 0001.
    pub(super) fn plan_for(
        &self,
        selected: &HashSet<String>,
        scope: Scope,
    ) -> anyhow::Result<ExecutionPlan> {
        plan(&self.project, &self.config, selected, &self.compiled, scope)
    }
}
