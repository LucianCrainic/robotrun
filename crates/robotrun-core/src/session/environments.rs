//! Environment selection: discovery results, probes, the active environment
//! and how plans use it (ADR 0002 D4).
//!
//! Resolution, highest precedence first: the CLI's executable (`Cli`) > the
//! remembered interpreter when discovery lists it (`Remembered`) >
//! `environments.default` by name or path (`Default`) > the first project
//! environment whose probe found Robot, waiting while an earlier one is
//! pending (`Project`) > the `$VIRTUAL_ENV` entry (`Active`) > `robot.command`
//! on `PATH` (`Path`). A pick in the picker (`Picked`) wins for the rest of the
//! session. While resolution waits (`Resolving`), runs use the chain without
//! the waiting step.
use super::{Session, notify};
use crate::{
    config::Config,
    dirs::expand_tilde,
    environments::{ActiveEnvironment, DiscoveryInput, EnvReason, EnvSource, Environment, Probe},
    execution::{ExecutionPlan, Scope, plan},
    history::{EnvRecord, env_record},
    protocol::{Command, CoreEvent, Effect, Notice},
    state::ROBOT_COMMAND,
};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Instant,
};

/// Session-side environment bookkeeping besides the list and the active one.
#[derive(Debug, Default)]
pub(super) struct Selection {
    /// What `restore` asked to discover; `None` discovers nothing.
    discovery: Option<DiscoveryInput>,
    /// `EnvironmentsDiscovered` arrived at least once.
    discovered: bool,
    /// A `RefreshEnvironments` awaits its list.
    refreshing: bool,
    /// Whether to prompt was decided (probes settled once after discovery).
    prompt_decided: bool,
    /// `Restore::command_warning`: why `robot.command` may not run.
    command_warning: Option<String>,
}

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

/// An interpreter path as a program argument.
fn program(interpreter: &Path) -> String {
    interpreter.to_string_lossy().into_owned()
}

/// Whether `default` (`environments.default`) names `environment` or its root
/// or interpreter path (`~` expanded).
fn matches_default(environment: &Environment, default: &str, home: &Path) -> bool {
    if environment.name == default {
        return true;
    }
    let path = expand_tilde(Path::new(default), home);
    path == environment.root || path == environment.interpreter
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
            ActiveEnvironment::Environment { interpreter, .. } => {
                self.find_environment(interpreter)
            }
            _ => None,
        }
    }
    /// Why the active environment may not run (from `CheckEnvironment`).
    pub fn environment_warning(&self) -> Option<&str> {
        self.environment_warning.as_deref()
    }
    /// Whether an environment discovery is under way.
    ///
    /// Context: until the first `EnvironmentsDiscovered` arrives the list is
    /// empty, and a front end cannot tell "nothing found" from "not looked
    /// yet"; after `RefreshEnvironments` the old list stays shown while the
    /// new one is gathered.
    ///
    /// Decision: true from the `DiscoverEnvironments` effect (`restore` with
    /// a discovery, or `RefreshEnvironments`) until the next
    /// `EnvironmentsDiscovered`. Discovery has no failure event: the engine
    /// answers a failed or panicking discovery with an empty list, which
    /// ends the scan like any other. Without a discovery (`restore` with
    /// `discovery: None`) nothing is ever scanning. Pure state: the session
    /// does no I/O to answer it.
    ///
    /// Consequence: an empty list with `environments_scanning() == false` is
    /// a finished scan that found nothing (the picker's empty state).
    pub fn environments_scanning(&self) -> bool {
        let selection = &self.environment_selection;
        selection.refreshing || (selection.discovery.is_some() && !selection.discovered)
    }

    /// `RefreshEnvironments`, `SelectEnvironment`, `SelectRobotCommand`.
    pub(super) fn apply_environments(&mut self, command: Command, now: Instant) -> Vec<Effect> {
        let _ = now;
        match command {
            Command::RefreshEnvironments => match &self.environment_selection.discovery {
                Some(input) => {
                    self.environment_selection.refreshing = true;
                    vec![Effect::DiscoverEnvironments(Box::new(input.clone()))]
                }
                None => vec![],
            },
            Command::SelectEnvironment { interpreter } => {
                if self.run.active() {
                    return notify(Notice::EnvironmentLocked);
                }
                let Some(environment) = self.find_environment(&interpreter) else {
                    return vec![];
                };
                let notice = match &environment.probe {
                    Probe::Ready { robot: None, .. } => Notice::EnvironmentWithoutRobot {
                        name: environment.name.clone(),
                    },
                    Probe::Ready { robot, .. } => Notice::EnvironmentSelected {
                        name: environment.name.clone(),
                        robot: robot.clone(),
                    },
                    Probe::Pending | Probe::Failed(_) => Notice::EnvironmentSelected {
                        name: environment.name.clone(),
                        robot: None,
                    },
                };
                self.environment = ActiveEnvironment::Environment {
                    interpreter: interpreter.clone(),
                    reason: EnvReason::Picked,
                };
                self.environment_warning = None;
                self.state.environment = Some(interpreter.clone());
                let mut effects = self.save_state();
                effects.push(Effect::Notify(notice));
                effects.push(Effect::CheckEnvironment {
                    program: program(&interpreter),
                    python: true,
                });
                effects
            }
            Command::SelectRobotCommand => {
                if self.run.active() {
                    return notify(Notice::EnvironmentLocked);
                }
                let robot = self.config.robot.clone();
                self.environment = ActiveEnvironment::Command {
                    program: robot.clone(),
                    python: false,
                    reason: EnvReason::Picked,
                };
                self.environment_warning = None;
                self.state.environment = Some(PathBuf::from(ROBOT_COMMAND));
                let mut effects = self.save_state();
                effects.push(Effect::Notify(Notice::EnvironmentSelected {
                    name: robot.clone(),
                    robot: None,
                }));
                effects.push(Effect::CheckEnvironment {
                    program: robot,
                    python: false,
                });
                effects
            }
            _ => vec![],
        }
    }

    /// `EnvironmentsDiscovered`, `EnvironmentProbed`, `EnvironmentChecked`.
    pub(super) fn handle_environments(&mut self, event: CoreEvent, now: Instant) -> Vec<Effect> {
        let _ = now;
        match event {
            CoreEvent::EnvironmentsDiscovered(found) => self.discovered(found),
            CoreEvent::EnvironmentProbed { interpreter, probe } => {
                let mut known = false;
                for environment in &mut self.environments {
                    if environment.interpreter == interpreter {
                        environment.probe = probe.clone();
                        known = true;
                    }
                }
                if !known {
                    return vec![];
                }
                let mut effects = self.resolve_environment();
                effects.extend(self.prompt_environment());
                effects
            }
            CoreEvent::EnvironmentChecked { warning } => {
                self.environment_warning = warning;
                vec![]
            }
            _ => vec![],
        }
    }

    /// Part of `restore`: start discovery and resolve the startup environment
    /// (reads `self.state` for the remembered one).
    pub(super) fn restore_environments(
        &mut self,
        discovery: Option<DiscoveryInput>,
        command_warning: Option<String>,
        now: Instant,
    ) -> Vec<Effect> {
        let _ = now;
        self.environment_selection.command_warning = command_warning;
        let Some(input) = discovery else {
            return vec![];
        };
        self.environment_selection.discovery = Some(input.clone());
        let mut effects = self.resolve_environment();
        effects.insert(0, Effect::DiscoverEnvironments(Box::new(input)));
        effects
    }

    /// Plan a test run of `selected` in `scope` with the active environment
    /// and the overrides the next run gets.
    pub(super) fn plan_for(
        &self,
        selected: &HashSet<String>,
        scope: Scope,
    ) -> anyhow::Result<ExecutionPlan> {
        self.plan_with(selected, scope, &self.run_overrides)
    }

    /// `plan_for` with `run` as the run layer of the overrides.
    pub(super) fn plan_with(
        &self,
        selected: &HashSet<String>,
        scope: Scope,
        run: &crate::overrides::Overrides,
    ) -> anyhow::Result<ExecutionPlan> {
        let (program, python, virtual_env) = self.run_program();
        let config = if python {
            if self.config.python.as_deref() == Some(program.as_str()) {
                Cow::Borrowed(&self.config)
            } else {
                let mut config = self.config.clone();
                config.python = Some(program);
                Cow::Owned(config)
            }
        } else if self.config.python.is_none() && self.config.robot == program {
            Cow::Borrowed(&self.config)
        } else {
            let mut config = self.config.clone();
            config.python = None;
            config.robot = program;
            Cow::Owned(config)
        };
        let config = self.with_overrides(config, run);
        let mut plan = plan(&self.project, &config, selected, &self.compiled, scope)?;
        plan.virtual_env = virtual_env;
        Ok(plan)
    }

    /// What a run starts now: `(program, python, virtual_env)`. `python` means
    /// `program -m …`; `virtual_env` is the environment root the child runs in.
    /// While resolving, this is the fallback without the waiting step. Shared
    /// with history (`rebot --merge`).
    pub(super) fn run_program(&self) -> (String, bool, Option<PathBuf>) {
        match self.effective_environment().as_ref() {
            ActiveEnvironment::Environment { interpreter, .. } => (
                program(interpreter),
                true,
                self.run_environment()
                    .map(|environment| environment.root.clone()),
            ),
            ActiveEnvironment::Command {
                program, python, ..
            } => (program.clone(), *python, None),
            // `effective_environment` never waits.
            ActiveEnvironment::Resolving => (self.config.robot.clone(), false, None),
        }
    }

    /// The discovered environment a run starts in now, if any (see `run_program`).
    pub(super) fn run_environment(&self) -> Option<&Environment> {
        match self.effective_environment().as_ref() {
            ActiveEnvironment::Environment { interpreter, .. } => {
                self.find_environment(interpreter)
            }
            _ => None,
        }
    }

    /// What a run started now records as its environment (`EnvRecord`):
    /// the discovered environment, an interpreter (`--python`)
    /// named by the discovered environment that holds it or by its path, a
    /// `--robot` command by itself; `None` for `robot.command` on `PATH`.
    /// No I/O: an interpreter outside every discovered environment is named
    /// by its path, without versions.
    pub(super) fn run_env_record(&self) -> Option<EnvRecord> {
        if let Some(environment) = self.run_environment() {
            return Some(env_record(environment));
        }
        match self.effective_environment().as_ref() {
            ActiveEnvironment::Command {
                program,
                python: true,
                ..
            } => {
                let path = Path::new(program);
                let holder = (self.environments.iter()).find(|environment| {
                    environment.interpreter == path || path.starts_with(&environment.root)
                });
                Some(match holder {
                    Some(environment) => env_record(environment),
                    None => EnvRecord {
                        name: program.clone(),
                        path: path.to_path_buf(),
                        python: None,
                        robot: None,
                    },
                })
            }
            ActiveEnvironment::Command {
                program,
                python: false,
                reason: EnvReason::Cli,
            } => Some(EnvRecord {
                name: program.clone(),
                path: PathBuf::from(program),
                python: None,
                robot: None,
            }),
            _ => None,
        }
    }

    fn find_environment(&self, interpreter: &Path) -> Option<&Environment> {
        self.environments
            .iter()
            .find(|environment| environment.interpreter == interpreter)
    }

    /// The active environment, or while resolving the fallback a run uses.
    fn effective_environment(&self) -> Cow<'_, ActiveEnvironment> {
        match &self.environment {
            ActiveEnvironment::Resolving => Cow::Owned(self.resolution(false)),
            environment => Cow::Borrowed(environment),
        }
    }

    /// Store a discovered list, keeping earlier probes of the same interpreters;
    /// probe what is unprobed (everything after a refresh) and resolve.
    fn discovered(&mut self, found: Vec<Environment>) -> Vec<Effect> {
        let refreshed = std::mem::take(&mut self.environment_selection.refreshing);
        let mut probes: HashMap<PathBuf, Probe> = self
            .environments
            .drain(..)
            .map(|environment| (environment.interpreter, environment.probe))
            .collect();
        self.environments = found
            .into_iter()
            .map(|mut environment| {
                if let Some(probe) = probes.remove(&environment.interpreter) {
                    environment.probe = probe;
                }
                environment
            })
            .collect();
        self.environment_selection.discovered = true;
        let unprobed: Vec<PathBuf> = self
            .environments
            .iter()
            .filter(|environment| refreshed || environment.probe == Probe::Pending)
            .map(|environment| environment.interpreter.clone())
            .collect();
        let mut effects = vec![];
        if !unprobed.is_empty() {
            effects.push(Effect::ProbeEnvironments(unprobed));
        }
        if refreshed {
            effects.push(Effect::Notify(Notice::EnvironmentsRefreshed {
                found: self.environments.len(),
            }));
        }
        effects.extend(self.resolve_environment());
        effects.extend(self.prompt_environment());
        effects
    }

    /// Re-run startup resolution unless the CLI or a pick decided it; a newly
    /// resolved environment is checked.
    fn resolve_environment(&mut self) -> Vec<Effect> {
        if self.environment_selection.discovery.is_none() || self.config.executable_override {
            return vec![];
        }
        if let ActiveEnvironment::Environment { reason, .. }
        | ActiveEnvironment::Command { reason, .. } = &self.environment
            && matches!(reason, EnvReason::Picked | EnvReason::Cli)
        {
            return vec![];
        }
        let resolved = self.resolution(true);
        if resolved == self.environment {
            return vec![];
        }
        self.environment = resolved;
        match &self.environment {
            ActiveEnvironment::Environment { interpreter, .. } => {
                vec![Effect::CheckEnvironment {
                    program: program(interpreter),
                    python: true,
                }]
            }
            // `robot.command` was checked at startup: with discovery its
            // outcome waits in `Restore::command_warning` until it is what
            // runs use (`startup::discovery_picks_environment`).
            ActiveEnvironment::Command { .. } => {
                self.environment_warning = self.environment_selection.command_warning.clone();
                vec![]
            }
            ActiveEnvironment::Resolving => {
                self.environment_warning = None;
                vec![]
            }
        }
    }

    /// The startup environment (ADR 0002 D4). With `wait`, a pending discovery
    /// or project probe gives `Resolving`; without it, that step is skipped.
    fn resolution(&self, wait: bool) -> ActiveEnvironment {
        let fallback = initial_environment(&self.config);
        if self.config.executable_override {
            return fallback;
        }
        // A remembered pick of the `PATH` row needs no discovery.
        if self.state.robot_command_picked() {
            return ActiveEnvironment::Command {
                program: self.config.robot.clone(),
                python: false,
                reason: EnvReason::Remembered,
            };
        }
        if !self.environment_selection.discovered && wait {
            return ActiveEnvironment::Resolving;
        }
        let pick = |interpreter: &Path, reason| ActiveEnvironment::Environment {
            interpreter: interpreter.to_path_buf(),
            reason,
        };
        if let Some(remembered) = &self.state.environment
            && self.find_environment(remembered).is_some()
        {
            return pick(remembered, EnvReason::Remembered);
        }
        if let Some(environment) = self.default_environment() {
            return pick(&environment.interpreter, EnvReason::Default);
        }
        for environment in &self.environments {
            if environment.source != EnvSource::Project {
                continue;
            }
            match &environment.probe {
                Probe::Pending if wait => return ActiveEnvironment::Resolving,
                Probe::Pending => break,
                Probe::Ready { robot: Some(_), .. } => {
                    return pick(&environment.interpreter, EnvReason::Project);
                }
                Probe::Ready { robot: None, .. } | Probe::Failed(_) => {}
            }
        }
        let active = self
            .environment_selection
            .discovery
            .as_ref()
            .and_then(|input| input.vars.get("VIRTUAL_ENV"))
            .filter(|root| !root.is_empty())
            .map(PathBuf::from);
        if let Some(root) = active
            && let Some(environment) = self
                .environments
                .iter()
                .find(|environment| environment.root == root)
        {
            return pick(&environment.interpreter, EnvReason::Active);
        }
        fallback
    }

    /// The discovered environment `environments.default` names, if any.
    fn default_environment(&self) -> Option<&Environment> {
        let default = self.config.environments.default.trim();
        if default.is_empty() {
            return None;
        }
        let home = (self.environment_selection.discovery.as_ref())
            .map(|input| input.home.clone())
            .unwrap_or_default();
        (self.environments.iter()).find(|environment| matches_default(environment, default, &home))
    }

    /// `PromptEnvironment`, decided once when the first discovery's probes
    /// settle: no CLI override, no remembered choice that still exists, no
    /// default that matches, nothing picked, and more than one environment
    /// with Robot. A default that matches no discovered environment counts
    /// as unset and is reported (`EnvironmentDefaultNotFound`).
    fn prompt_environment(&mut self) -> Vec<Effect> {
        let selection = &self.environment_selection;
        if selection.prompt_decided
            || !selection.discovered
            || self
                .environments
                .iter()
                .any(|environment| environment.probe == Probe::Pending)
        {
            return vec![];
        }
        self.environment_selection.prompt_decided = true;
        let picked = matches!(
            self.environment,
            ActiveEnvironment::Environment {
                reason: EnvReason::Picked,
                ..
            } | ActiveEnvironment::Command {
                reason: EnvReason::Picked,
                ..
            }
        );
        let with_robot = self
            .environments
            .iter()
            .filter(|environment| matches!(environment.probe, Probe::Ready { robot: Some(_), .. }))
            .count();
        let remembered = self.state.robot_command_picked()
            || (self.state.environment.as_ref())
                .is_some_and(|interpreter| self.find_environment(interpreter).is_some());
        let default = self.config.environments.default.trim();
        let default_found = self.default_environment().is_some();
        let mut effects = vec![];
        if self.config.executable_override {
            return effects;
        }
        if !default.is_empty() && !default_found {
            effects.push(Effect::Notify(Notice::EnvironmentDefaultNotFound {
                default: default.to_owned(),
            }));
        }
        if !(remembered || default_found || picked || with_robot < 2) {
            effects.push(Effect::PromptEnvironment);
        }
        effects
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        config::Config,
        environments::{
            ActiveEnvironment, DiscoveryInput, EnvReason, EnvSource, Environment, Probe,
        },
        history::EnvRecord,
        model::Project,
        protocol::{Command, CoreEvent, Effect},
        session::{Restore, Session},
    };
    use std::{path::PathBuf, time::Instant};

    fn discovering(effects: &[Effect]) -> bool {
        (effects.iter()).any(|effect| matches!(effect, Effect::DiscoverEnvironments(_)))
    }

    #[test]
    fn scanning_lasts_from_each_discovery_to_its_answer() {
        let now = Instant::now();
        let mut session = Session::new(Project::default(), Config::default(), true);
        assert!(!session.environments_scanning(), "nothing asked yet");
        let input = DiscoveryInput {
            project: PathBuf::from("/project"),
            home: PathBuf::from("/home/user"),
            vars: Default::default(),
            search_paths: vec![],
            include: vec![],
        };
        let restore = Restore {
            discovery: Some(input),
            ..Restore::default()
        };
        assert!(discovering(&session.restore(restore, now)));
        assert!(session.environments_scanning(), "before the first list");
        session.handle(CoreEvent::EnvironmentsDiscovered(vec![]), now);
        assert!(!session.environments_scanning(), "an empty list ends it");
        let effects = session.apply(Command::RefreshEnvironments, now);
        assert!(discovering(&effects));
        assert!(session.environments_scanning(), "a rescan");
        session.handle(CoreEvent::EnvironmentsDiscovered(vec![]), now);
        assert!(!session.environments_scanning());
    }

    fn restored(command_warning: Option<&str>) -> Session {
        let mut session = Session::new(Project::default(), Config::default(), true);
        let restore = Restore {
            discovery: Some(DiscoveryInput {
                project: PathBuf::from("/project"),
                home: PathBuf::from("/home/user"),
                vars: Default::default(),
                search_paths: vec![],
                include: vec![],
            }),
            command_warning: command_warning.map(Into::into),
            ..Restore::default()
        };
        session.restore(restore, Instant::now());
        session
    }

    #[test]
    fn the_robot_command_warning_shows_only_when_runs_fall_back_to_it() {
        let warning = "Robot Framework version check failed (exit 127): robot: command not found";
        // A project environment with Robot runs: nothing to warn about.
        let mut session = restored(Some(warning));
        let venv = Environment {
            name: ".venv".into(),
            source: EnvSource::Project,
            root: PathBuf::from("/project/.venv"),
            interpreter: PathBuf::from("/project/.venv/bin/python"),
            probe: Probe::Ready {
                python: "3.12.7".into(),
                robot: Some("7.1.1".into()),
            },
        };
        session.handle(
            CoreEvent::EnvironmentsDiscovered(vec![venv]),
            Instant::now(),
        );
        assert!(matches!(
            session.environment(),
            ActiveEnvironment::Environment { .. }
        ));
        assert_eq!(session.environment_warning(), None);
        // Nothing found: runs use `robot.command`, and its check speaks.
        let mut session = restored(Some(warning));
        session.handle(CoreEvent::EnvironmentsDiscovered(vec![]), Instant::now());
        assert!(matches!(
            session.environment(),
            ActiveEnvironment::Command {
                reason: EnvReason::Path,
                ..
            }
        ));
        assert_eq!(session.environment_warning(), Some(warning));
        let mut session = restored(None);
        session.handle(CoreEvent::EnvironmentsDiscovered(vec![]), Instant::now());
        assert_eq!(session.environment_warning(), None);
    }

    fn prompts(effects: &[Effect]) -> bool {
        (effects.iter()).any(|effect| matches!(effect, Effect::PromptEnvironment))
    }
    fn with_robot(name: &str) -> Environment {
        let root = PathBuf::from("/project").join(name);
        Environment {
            name: name.into(),
            source: EnvSource::Project,
            interpreter: root.join("bin/python"),
            root,
            probe: Probe::Ready {
                python: "3.12.7".into(),
                robot: Some("7.1.1".into()),
            },
        }
    }

    #[test]
    fn a_picked_path_row_is_remembered_and_used_without_a_prompt() {
        let now = Instant::now();
        // Two environments with Robot: the first run prompts.
        let mut session = restored(None);
        let found = vec![with_robot(".venv"), with_robot("venv")];
        let effects = session.handle(CoreEvent::EnvironmentsDiscovered(found.clone()), now);
        assert!(prompts(&effects));
        session.apply(Command::SelectRobotCommand, now);
        assert!(session.state().robot_command_picked());
        // The next launch restores that state: `robot.command`, no prompt.
        let state = session.state().clone();
        let mut next = Session::new(Project::default(), Config::default(), true);
        let restore = Restore {
            state,
            discovery: Some(DiscoveryInput {
                project: PathBuf::from("/project"),
                home: PathBuf::from("/home/user"),
                vars: Default::default(),
                search_paths: vec![],
                include: vec![],
            }),
            ..Restore::default()
        };
        next.restore(restore, now);
        let effects = next.handle(CoreEvent::EnvironmentsDiscovered(found), now);
        assert!(!prompts(&effects), "{effects:?}");
        assert_eq!(
            next.environment(),
            &ActiveEnvironment::Command {
                program: "robot".into(),
                python: false,
                reason: EnvReason::Remembered,
            }
        );
        // Picking an environment replaces the marker.
        next.apply(
            Command::SelectEnvironment {
                interpreter: PathBuf::from("/project/venv/bin/python"),
            },
            now,
        );
        assert!(!next.state().robot_command_picked());
    }

    /// A session whose CLI chose `python` or `robot`, after discovery found `.venv`.
    fn overridden(python: Option<&str>, robot: &str) -> Session {
        let config = Config {
            python: python.map(Into::into),
            robot: robot.into(),
            executable_override: python.is_some() || robot != "robot",
            ..Config::default()
        };
        let mut session = Session::new(Project::default(), config, true);
        session.restore(
            Restore {
                discovery: Some(DiscoveryInput {
                    project: PathBuf::from("/project"),
                    home: PathBuf::from("/home/user"),
                    vars: Default::default(),
                    search_paths: vec![],
                    include: vec![],
                }),
                ..Restore::default()
            },
            Instant::now(),
        );
        let found = vec![with_robot(".venv")];
        session.handle(CoreEvent::EnvironmentsDiscovered(found), Instant::now());
        session
    }

    #[test]
    fn runs_record_the_interpreter_or_command_the_cli_chose() {
        // `--python` inside a discovered environment: that environment.
        let record = overridden(Some("/project/.venv/bin/python"), "robot").run_env_record();
        let record = record.expect("a record");
        assert_eq!(record.name, ".venv");
        assert_eq!(record.robot.as_deref(), Some("7.1.1"));
        // Elsewhere: the interpreter path, versions unknown.
        let record = overridden(Some("/opt/py/bin/python3"), "robot").run_env_record();
        assert_eq!(
            record,
            Some(EnvRecord {
                name: "/opt/py/bin/python3".into(),
                path: PathBuf::from("/opt/py/bin/python3"),
                python: None,
                robot: None,
            })
        );
        // `--robot`: the command, not "PATH".
        let record = overridden(None, "my-robot")
            .run_env_record()
            .expect("a record");
        assert_eq!((record.name.as_str(), record.python), ("my-robot", None));
        // `robot.command` on PATH without the CLI: no record (History says PATH).
        let record = restored(None);
        assert_eq!(record.run_env_record(), None, "nothing discovered: PATH");
    }

    #[test]
    fn the_cli_executable_wins_over_a_remembered_path_row() {
        let now = Instant::now();
        let config = Config {
            python: Some("/usr/bin/python3".into()),
            executable_override: true,
            ..Config::default()
        };
        let mut session = Session::new(Project::default(), config, true);
        let mut state = crate::state::ProjectState::default();
        state.environment = Some(PathBuf::from(crate::state::ROBOT_COMMAND));
        let restore = Restore {
            state,
            ..Restore::default()
        };
        session.restore(restore, now);
        assert!(matches!(
            session.environment(),
            ActiveEnvironment::Command {
                python: true,
                reason: EnvReason::Cli,
                ..
            }
        ));
    }

    #[test]
    fn without_a_discovery_nothing_is_ever_scanning() {
        let now = Instant::now();
        let mut session = Session::new(Project::default(), Config::default(), true);
        session.restore(Restore::default(), now);
        assert!(!session.environments_scanning());
        assert!(!discovering(
            &session.apply(Command::RefreshEnvironments, now)
        ));
        assert!(!session.environments_scanning());
    }
}
