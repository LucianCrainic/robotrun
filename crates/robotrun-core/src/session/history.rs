//! Run history: the entry list, the viewed run, reset, pin, delete, merge and
//! retention (ADR 0002 D5, D6).
//!
//! The tree shows exactly one run. While `view_live` it is the session's own
//! run (`RunState`, live statuses while active); otherwise it is `viewed`, a
//! history entry with its results associated to the project's tests, or
//! nothing (reset). `Finished` inserts the run's entry and views it, so right
//! after a run both give the same answers.
use super::{Association, Review, ReviewBlocked, RunTarget, Session, Verdict, associate, notify};
use crate::{
    execution::{
        ExecutionPlan, PlanKind,
        results::{RunResults, Status, TestResult},
    },
    history::{
        self, Counts, HistoryEntry, Loaded, RunMeta, SIDECAR_FORMAT, fill_missing_sources,
        merge_plan, new_run_dir, prune_candidates_for, utc_rfc3339,
    },
    model::Project,
    protocol::{Command, CoreEvent, Effect, Notice},
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Instant, UNIX_EPOCH},
};

/// Why a run in progress can be neither viewed, merged nor deleted.
const IN_PROGRESS: &str = "The run is still in progress";

/// The history entry whose statuses the tree shows, with its results
/// associated to the project's tests.
#[derive(Debug)]
pub(super) struct ViewedRun {
    pub(super) id: String,
    /// Empty until the entry's results are loaded.
    pub(super) results: Arc<RunResults>,
    pub(super) association: Association,
}

impl ViewedRun {
    fn new(id: String, results: Arc<RunResults>, project: &Project) -> Self {
        let association = associate(project, &results.tests);
        Self {
            id,
            results,
            association,
        }
    }
}

impl Session {
    /// Every run, newest first.
    pub fn history(&self) -> &[HistoryEntry] {
        &self.history
    }
    pub fn history_entry(&self, id: &str) -> Option<&HistoryEntry> {
        self.history.iter().find(|entry| entry.id == id)
    }
    /// The run whose statuses the tree shows; `None` while reset, before any
    /// run, and while the session's own run is shown (it has no entry until
    /// it finishes).
    pub fn viewed(&self) -> Option<&HistoryEntry> {
        if self.view_live {
            return None;
        }
        self.history_entry(&self.viewed.as_ref()?.id)
    }
    /// Whether the active run is the viewed one.
    pub fn viewing_active(&self) -> bool {
        self.view_live && self.run.active()
    }
    pub fn results_reset(&self) -> bool {
        self.state.results_reset
    }
    /// The result of project test `test` in the viewed run.
    /// While the session's run is shown, a test it left out keeps the result
    /// shown before it (`RunState::carried`).
    pub fn test_result(&self, test: usize) -> Option<&TestResult> {
        let id = &self.project.tests[test].id;
        let shown = self.shown()?;
        let result = (shown.result_by_id.get(id)).and_then(|&index| shown.results.get(index));
        match result {
            None if self.shows_own_run() => self.run.carried.get(id),
            result => result,
        }
    }
    /// Whether the shown run is the session's latest run, live or recorded:
    /// the results it carried over from before apply to it alone.
    pub(super) fn shows_own_run(&self) -> bool {
        self.view_live
            || (self.viewed.as_ref().zip(self.run.last_plan.as_ref())).is_some_and(
                |(viewed, plan)| {
                    plan.output_dir
                        .file_name()
                        .is_some_and(|name| name == viewed.id.as_str())
                },
            )
    }
    /// The viewed run's verdict; `Idle` when nothing is viewed.
    pub fn viewed_verdict(&self) -> Verdict {
        if self.view_live {
            return self.run.verdict();
        }
        self.viewed().map_or(Verdict::Idle, entry_verdict)
    }
    /// Run ids awaiting `ConfirmDelete`.
    pub fn pending_delete(&self) -> Option<&[String]> {
        self.pending_delete.as_deref()
    }

    /// `RefreshHistory`, `ViewRun`, `FocusRun`, `ResetResults`, `MergeRuns`,
    /// `TogglePin`, `DeleteRuns`, `ConfirmDelete`, `DismissDelete`.
    pub(super) fn apply_history(&mut self, command: Command, now: Instant) -> Vec<Effect> {
        let _ = now;
        match command {
            Command::RefreshHistory => {
                let mut effects = vec![Effect::ScanHistory {
                    dir: self.history_dir(),
                }];
                // Runs that another RobotRun has started since.
                if self.finds_live_runs {
                    effects.push(self.discover_live_runs());
                }
                effects
            }
            Command::ViewRun { id } => self.view_run(&id),
            Command::FocusRun { id } => self.load_run(&id),
            Command::ResetResults => self.reset_results(),
            Command::MergeRuns { ids } => self.merge_runs(&ids),
            Command::TogglePin { id } => self.toggle_pin(&id),
            Command::DeleteRuns { ids } => {
                let live = (ids.iter())
                    .find(|id| self.history_entry(id).is_some_and(|entry| entry.live))
                    .cloned();
                let ids = self.deletable(ids);
                self.pending_delete = (!ids.is_empty()).then_some(ids);
                match live {
                    Some(id) if self.pending_delete.is_none() => notify(Notice::RunUnavailable {
                        id,
                        reason: IN_PROGRESS.into(),
                    }),
                    _ => vec![],
                }
            }
            Command::ConfirmDelete => {
                let ids = self.pending_delete.take().unwrap_or_default();
                let runs: Vec<_> = (self.deletable(ids).iter())
                    .filter_map(|id| self.history_entry(id))
                    .map(|entry| (entry.id.clone(), entry.dir.clone()))
                    .collect();
                if runs.is_empty() {
                    return vec![];
                }
                vec![Effect::DeleteRuns { runs, prune: false }]
            }
            Command::DismissDelete => {
                self.pending_delete = None;
                vec![]
            }
            _ => vec![],
        }
    }

    /// `HistoryScanned`, `RunLoaded`, `RunRecorded`, `RunsDeleted`, `RunMetaUpdated`.
    pub(super) fn handle_history(&mut self, event: CoreEvent, now: Instant) -> Vec<Effect> {
        let _ = now;
        match event {
            CoreEvent::HistoryScanned(Ok(entries)) => self.history_scanned(entries),
            CoreEvent::HistoryScanned(Err(error)) => notify(Notice::HistoryFailed { error }),
            CoreEvent::ResultsDirResolved { dir, result } => match result {
                Ok(resolved) => self.use_results_dir(Some(dir), resolved),
                Err(error) => notify(Notice::ResultsDirInvalid { error }),
            },
            CoreEvent::RunLoaded { id, results } => self.run_loaded(&id, results),
            CoreEvent::RunRecorded { id, result } => self.run_recorded(&id, result),
            CoreEvent::RunsDeleted { ids, errors, prune } => {
                let deleted: HashSet<&String> = ids.iter().collect();
                self.history.retain(|entry| !deleted.contains(&entry.id));
                self.unrecorded.retain(|id, _| !deleted.contains(id));
                if let Some(pending) = &mut self.pending_delete {
                    pending.retain(|id| !deleted.contains(id));
                    if pending.is_empty() {
                        self.pending_delete = None;
                    }
                }
                if self
                    .viewed
                    .as_ref()
                    .is_some_and(|viewed| deleted.contains(&viewed.id))
                {
                    self.viewed = None;
                }
                fill_missing_sources(&mut self.history);
                notify(Notice::RunsDeleted {
                    count: ids.len(),
                    errors,
                    prune,
                })
            }
            CoreEvent::RunMetaUpdated { id, result } => {
                // Sidecar writes land in request order, but their answers may
                // not arrive in it: only a read-back with no later write
                // pending, showing the last pin asked for, replaces the entry's.
                let mut current = true;
                if let Some((pending, pinned)) = self.meta_updates.get_mut(&id) {
                    *pending = pending.saturating_sub(1);
                    current =
                        *pending == 0 && result.as_ref().is_ok_and(|meta| meta.pinned == *pinned);
                    if *pending == 0 {
                        self.meta_updates.remove(&id);
                    }
                }
                match result {
                    Ok(meta) => {
                        if current && let Some(entry) = self.entry_mut(&id) {
                            entry.counts = entry.counts.or(meta.counts);
                            entry.meta = Some(meta);
                        }
                        fill_missing_sources(&mut self.history);
                        vec![]
                    }
                    Err(error) => notify(Notice::HistoryFailed { error }),
                }
            }
            _ => vec![],
        }
    }

    /// Part of `restore`: record runs from now on and scan the history directory.
    pub(super) fn restore_history(&mut self, now: Instant) -> Vec<Effect> {
        let _ = now;
        self.history_enabled = true;
        if self.state.results_reset && !self.run.active() {
            self.view_live = false;
            self.viewed = None;
        }
        vec![Effect::ScanHistory {
            dir: self.history_dir(),
        }]
    }

    /// `ConfirmRun` started `plan`: effects between `Notify(Launching)` and
    /// `Start` (retention: `DeleteRuns { prune: true }`, only when something is
    /// pruned). A merge does not count against `history.keep`, and its sources
    /// are kept.
    pub(super) fn history_run_started(&mut self, plan: &ExecutionPlan) -> Vec<Effect> {
        if !self.history_enabled {
            return vec![];
        }
        let (protected, counts_new) = match &plan.kind {
            PlanKind::Merge { sources } => (sources.as_slice(), false),
            PlanKind::Run => (&[][..], true),
        };
        let ids = prune_candidates_for(
            &self.history,
            self.config.history_keep,
            protected,
            counts_new,
        );
        let runs: Vec<_> = (ids.iter())
            .filter_map(|id| self.history_entry(id))
            .map(|entry| (entry.id.clone(), entry.dir.clone()))
            .collect();
        if runs.is_empty() {
            return vec![];
        }
        vec![Effect::DeleteRuns { runs, prune: true }]
    }

    /// `Finished` was handled (`self.run` holds the outcome, `results` the
    /// parsed output when there is one): insert the run's entry, view it, and
    /// ask the engine to record it. Effects come after `Notify(RunFinished)`
    /// and before a quit's `Exit`.
    pub(super) fn history_run_finished(&mut self, results: Option<Arc<RunResults>>) -> Vec<Effect> {
        let Some(plan) = &self.run.last_plan else {
            return vec![];
        };
        let Some(id) = plan.output_dir.file_name() else {
            return vec![];
        };
        let id = id.to_string_lossy().into_owned();
        let counts = results.as_deref().map(counts_of);
        let adoption = self.run.adoption.clone();
        // An adopted run may have been pinned while it was live.
        let pinned = self.history_entry(&id).is_some_and(HistoryEntry::pinned);
        let meta = RunMeta {
            format: SIDECAR_FORMAT,
            start: String::new(),
            // An adopted run's start is known; a run of this session's is
            // stamped by the engine.
            start_unix_ms: adoption
                .as_ref()
                .map_or(0, |adoption| adoption.started_unix_ms),
            elapsed_ms: Some(u64::try_from(self.run.elapsed.as_millis()).unwrap_or(u64::MAX)),
            exit_code: self.run.exit_code,
            verdict: verdict_name(self.run.verdict()).to_owned(),
            scope: self.run_label.clone(),
            planned: plan.test_ids.clone(),
            command: plan.command_display(),
            merged_from: match &plan.kind {
                PlanKind::Merge { sources } => sources.clone(),
                PlanKind::Run => vec![],
            },
            pinned,
            counts,
            // Selecting is locked during a run: this is the run's environment.
            environment: match &adoption {
                Some(adoption) => adoption.environment.clone(),
                None => self.run_env_record(),
            },
        };
        // Only the run's owner records it (ADR 0003 D4).
        let records = adoption.as_ref().is_none_or(|adoption| adoption.owner);
        let dir = plan.output_dir.clone();
        let entry = HistoryEntry {
            id: id.clone(),
            dir: dir.clone(),
            meta: Some(meta.clone()),
            started: None,
            counts,
            results: match &results {
                Some(results) => Loaded::Ready(results.clone()),
                None => Loaded::Failed(self.run.result_error.clone().unwrap_or_default()),
            },
            broken: None,
            missing_sources: vec![],
            live: false,
        };
        self.history.retain(|entry| entry.id != id);
        self.history.insert(0, entry);
        fill_missing_sources(&mut self.history);
        if records {
            self.unrecorded.insert(id.clone(), pinned);
        }
        self.viewed = Some(ViewedRun::new(
            id,
            results.unwrap_or_default(),
            &self.project,
        ));
        self.view_live = false;
        let mut effects = vec![];
        if self.history_enabled && records {
            effects.push(Effect::RecordRun {
                dir,
                meta: Box::new(meta),
            });
        }
        if self.state.results_reset {
            self.state.results_reset = false;
            effects.extend(self.save_state());
        }
        effects
    }

    /// Re-associate the viewed entry after the project changed.
    pub(super) fn reassociate_viewed(&mut self) {
        if let Some(viewed) = &mut self.viewed {
            viewed.association = associate(&self.project, &viewed.results.tests);
        }
    }

    /// Where runs are written: `config.output_dir`, resolved like the planner
    /// does (relative to the working directory, else the project).
    pub(super) fn history_dir(&self) -> PathBuf {
        let output = &self.config.output_dir;
        if output.is_absolute() {
            return output.clone();
        }
        self.working_dir().join(output)
    }

    /// The opened directory, or the one of an opened file.
    pub(super) fn project_dir(&self) -> PathBuf {
        let root = &self.project.root;
        if root.is_dir() {
            root.clone()
        } else {
            root.parent().map(Path::to_path_buf).unwrap_or_default()
        }
    }

    /// Where Robot runs.
    fn working_dir(&self) -> PathBuf {
        let base = self.project_dir();
        match &self.config.working_dir {
            Some(directory) => base.join(directory),
            None => base,
        }
    }

    /// The folder that gets a new folder per run, and what the project's own
    /// setting for it is (`None`: the configuration's).
    pub fn results_dir(&self) -> (PathBuf, Option<&str>) {
        (self.history_dir(), self.state.results_dir.as_deref())
    }

    /// `SetResultsDir`: only the engine can tell where a folder really is.
    pub(super) fn set_results_dir(&mut self, dir: Option<String>) -> Vec<Effect> {
        if self.results_dir_locked() {
            return notify(Notice::ResultsDirLocked);
        }
        let dir = dir.filter(|dir| !dir.trim().is_empty());
        match dir {
            Some(dir) => vec![Effect::ResolveResultsDir {
                dir,
                project_dir: self.project_dir(),
                working_dir: self.working_dir(),
            }],
            None if self.state.results_dir.is_none() => vec![],
            None => self.use_results_dir(None, self.configured_output_dir.clone()),
        }
    }

    /// A run belongs to the folder it was started in until it is recorded.
    fn results_dir_locked(&self) -> bool {
        self.busy() || self.finalizing > 0 || !self.unrecorded.is_empty()
    }

    /// Keep runs in `resolved` from now on, and show the ones already there.
    fn use_results_dir(&mut self, dir: Option<String>, resolved: PathBuf) -> Vec<Effect> {
        // A run may have started while the engine looked.
        if self.results_dir_locked() {
            return notify(Notice::ResultsDirLocked);
        }
        self.state.results_dir = dir;
        let mut effects = self.save_state();
        effects.push(Effect::Notify(Notice::ResultsDirSet {
            dir: resolved.clone(),
        }));
        if self.config.output_dir == resolved {
            return effects;
        }
        self.config.output_dir = resolved;
        self.history.clear();
        self.viewed = None;
        self.pending_delete = None;
        self.live_runs.clear();
        // Its sources are in the other folder.
        if (self.review.as_ref()).is_some_and(|review| self.is_merge_review(&review.plan)) {
            self.review = None;
        }
        effects.extend(self.replan_review());
        if self.history_enabled {
            effects.push(Effect::ScanHistory {
                dir: self.history_dir(),
            });
        }
        if self.finds_live_runs {
            effects.push(self.discover_live_runs());
        }
        effects
    }

    fn entry_mut(&mut self, id: &str) -> Option<&mut HistoryEntry> {
        self.history.iter_mut().find(|entry| entry.id == id)
    }

    fn view_run(&mut self, id: &str) -> Vec<Effect> {
        if self.run.active() {
            return notify(Notice::WaitForActiveRun);
        }
        let Some(entry) = self.history_entry(id) else {
            return notify(Notice::RunUnavailable {
                id: id.to_owned(),
                reason: "The run is not in the history".into(),
            });
        };
        if let Some(reason) = unavailable(entry) {
            return notify(Notice::RunUnavailable {
                id: id.to_owned(),
                reason,
            });
        }
        let mut effects = self.view_entry(id);
        self.state.results_reset = false;
        effects.extend(self.save_state());
        effects
    }

    /// View entry `id` (it exists), loading its results when needed.
    fn view_entry(&mut self, id: &str) -> Vec<Effect> {
        let results = match self.history_entry(id).map(|entry| &entry.results) {
            Some(Loaded::Ready(results)) => results.clone(),
            _ => Arc::default(),
        };
        self.viewed = Some(ViewedRun::new(id.to_owned(), results, &self.project));
        self.view_live = false;
        self.load_run(id)
    }

    /// `LoadRun` for a readable entry whose results are not loaded yet.
    fn load_run(&mut self, id: &str) -> Vec<Effect> {
        let Some(entry) = self.entry_mut(id) else {
            return vec![];
        };
        if entry.live || entry.broken.is_some() || !matches!(entry.results, Loaded::NotLoaded) {
            return vec![];
        }
        entry.results = Loaded::Loading;
        vec![Effect::LoadRun {
            id: entry.id.clone(),
            output: entry.output(),
        }]
    }

    fn reset_results(&mut self) -> Vec<Effect> {
        if self.run.active() {
            return notify(Notice::WaitForActiveRun);
        }
        self.viewed = None;
        self.view_live = false;
        self.run.carried.clear();
        self.state.results_reset = true;
        let mut effects = notify(Notice::ResultsReset);
        effects.extend(self.save_state());
        effects
    }

    fn merge_runs(&mut self, ids: &[String]) -> Vec<Effect> {
        if self.busy() {
            return vec![Effect::Notify(Notice::RunAlreadyActive), Effect::ShowOutput];
        }
        let Some((count, plan)) = self.plan_merge(ids) else {
            return notify(Notice::MergeNeedsTwoRuns);
        };
        let target = Some(RunTarget {
            label: format!("merge of {count} runs"),
            ids: HashSet::new(),
            record: None,
        });
        let (plan, notice) = match plan {
            Ok(plan) => (Ok(plan), Notice::Review { tests: 0 }),
            Err(error) => {
                let error = format!("{error:#}");
                (
                    Err(ReviewBlocked::Plan(error.clone())),
                    Notice::PlanFailed { error },
                )
            }
        };
        self.review = Some(Review { target, plan });
        notify(notice)
    }

    /// A `rebot --merge` plan of the readable runs among `ids` and how many
    /// they are; `None` with fewer than two. Shared by `MergeRuns` and the
    /// merge that ends a chain of automatic reruns.
    pub(super) fn plan_merge(
        &self,
        ids: &[String],
    ) -> Option<(usize, anyhow::Result<ExecutionPlan>)> {
        let mut seen = HashSet::new();
        let sources: Vec<&HistoryEntry> = (ids.iter())
            .filter(|id| seen.insert(id.as_str()))
            .filter_map(|id| self.history_entry(id))
            .filter(|entry| unavailable(entry).is_none())
            .collect();
        if sources.len() < 2 {
            return None;
        }
        // The program a run would use now: an environment's python, else
        // `--python`, else the robot command (`rebot` beside it).
        let (program, python, virtual_env) = self.run_program();
        let mut config = self.config.clone();
        if python {
            config.python = Some(program);
        } else {
            config.python = None;
            config.robot = program;
        }
        let plan = new_run_dir(&self.history_dir()).and_then(|output_dir| {
            let mut plan = merge_plan(&config, self.run_environment(), &sources, output_dir)?;
            plan.virtual_env = virtual_env;
            Ok(plan)
        });
        Some((sources.len(), plan))
    }

    fn toggle_pin(&mut self, id: &str) -> Vec<Effect> {
        let recorded = !self.unrecorded.contains_key(id);
        let Some(entry) = self.entry_mut(id) else {
            return notify(Notice::RunUnavailable {
                id: id.to_owned(),
                reason: "The run is not in the history".into(),
            });
        };
        if history::record_unreadable(entry)
            && let Some(reason) = &entry.broken
        {
            // An unreadable sidecar is never replaced by a pin.
            return notify(Notice::RunUnavailable {
                id: id.to_owned(),
                reason: reason.clone(),
            });
        }
        let mut meta = entry.meta.clone().unwrap_or_else(|| minimal_meta(entry));
        meta.pinned = !meta.pinned;
        let pinned = meta.pinned;
        entry.meta = Some(meta.clone());
        let dir = entry.dir.clone();
        let mut effects = vec![];
        // An unrecorded run's pin is written once it is recorded.
        if recorded {
            effects.push(update_run_meta(&mut self.meta_updates, id, &dir, &meta));
        }
        effects.push(Effect::Notify(Notice::RunPinned { pinned }));
        effects
    }

    /// `ids` that name history entries, once each, other than runs in
    /// progress (another RobotRun's too), the active run's and, while a merge
    /// is active, its sources.
    fn deletable(&self, ids: Vec<String>) -> Vec<String> {
        let active = (self.run.active())
            .then_some(self.run.last_plan.as_ref())
            .flatten();
        let sources: &[String] = match active.map(|plan| &plan.kind) {
            Some(PlanKind::Merge { sources }) => sources,
            _ => &[],
        };
        let mut seen = HashSet::new();
        ids.into_iter()
            .filter(|id| seen.insert(id.clone()))
            .filter(|id| !sources.contains(id))
            .filter(|id| {
                self.history_entry(id).is_some_and(|entry| {
                    !entry.live && Some(&entry.dir) != active.map(|plan| &plan.output_dir)
                })
            })
            .collect()
    }

    fn history_scanned(&mut self, scanned: Vec<HistoryEntry>) -> Vec<Effect> {
        // Runs this session finished but has not recorded stay, newest first.
        let mut entries: Vec<_> = (self.history.iter())
            .filter(|entry| self.unrecorded.contains_key(&entry.id))
            .cloned()
            .collect();
        let mut retry = vec![];
        for mut entry in scanned {
            if self.unrecorded.contains_key(&entry.id) {
                continue;
            }
            if let Some(old) = self.history_entry(&entry.id) {
                // output.xml is never rewritten: loaded (or loading) results stay.
                if matches!(entry.results, Loaded::NotLoaded)
                    && matches!(old.results, Loaded::Ready(_) | Loaded::Loading)
                {
                    entry.results = old.results.clone();
                }
                // It may have ended since, or its output.xml was unfinished.
                if old.live || matches!(old.results, Loaded::Failed(_)) {
                    retry.push(entry.id.clone());
                }
                entry.counts = entry.counts.or(old.counts);
            }
            entries.push(entry);
        }
        fill_missing_sources(&mut entries);
        self.history = entries;
        let mut effects: Vec<_> = retry.iter().flat_map(|id| self.load_run(id)).collect();
        if self.run.active() || (self.view_live && self.run.last_plan.is_some()) {
            // The session's own run stays in view.
            return effects;
        }
        if self.state.results_reset {
            self.viewed = None;
            self.view_live = false;
            return effects;
        }
        if let Some(viewed) = &self.viewed
            && !self.view_live
            && self.history_entry(&viewed.id).is_some()
        {
            return effects;
        }
        let newest = (self.history.iter())
            .find(|entry| unavailable(entry).is_none())
            .map(|entry| entry.id.clone());
        match newest {
            Some(id) => effects.extend(self.view_entry(&id)),
            None => {
                self.viewed = None;
                self.view_live = false;
            }
        }
        effects
    }

    fn run_loaded(&mut self, id: &str, results: Result<RunResults, String>) -> Vec<Effect> {
        let viewed = !self.view_live && self.viewed.as_ref().is_some_and(|v| v.id == id);
        let Some(entry) = self.entry_mut(id) else {
            return vec![];
        };
        match results {
            Ok(results) => {
                let results = Arc::new(results);
                entry.counts = entry.counts.or(Some(counts_of(&results)));
                entry.results = Loaded::Ready(results.clone());
                if viewed {
                    self.viewed = Some(ViewedRun::new(id.to_owned(), results, &self.project));
                }
                vec![]
            }
            Err(error) => {
                entry.results = Loaded::Failed(error.clone());
                if viewed {
                    return notify(Notice::RunUnavailable {
                        id: id.to_owned(),
                        reason: error,
                    });
                }
                vec![]
            }
        }
    }

    fn run_recorded(&mut self, id: &str, result: Result<HistoryEntry, String>) -> Vec<Effect> {
        let sent = self.unrecorded.remove(id);
        let mut entry = match result {
            Ok(entry) => entry,
            Err(error) => return notify(Notice::HistoryFailed { error }),
        };
        let mut effects = vec![];
        match self.history.iter().position(|old| old.id == id) {
            Some(index) => {
                let old = &self.history[index];
                if matches!(entry.results, Loaded::NotLoaded) {
                    entry.results = old.results.clone();
                }
                entry.counts = entry.counts.or(old.counts);
                // A pin changed since the run was sent to be recorded; else
                // the recorded one holds, which another RobotRun may have set.
                if sent.is_some_and(|sent| old.pinned() != sent)
                    && old.pinned() != entry.pinned()
                    && let Some(meta) = &mut entry.meta
                {
                    meta.pinned = old.pinned();
                    effects.push(update_run_meta(
                        &mut self.meta_updates,
                        id,
                        &entry.dir,
                        meta,
                    ));
                }
                self.history[index] = entry;
            }
            None => {
                self.history.push(entry);
                history::sort_newest_first(&mut self.history);
            }
        }
        fill_missing_sources(&mut self.history);
        effects
    }
}

/// `UpdateRunMeta` of `meta` for run `id`, counted in `updates` so that
/// read-backs of earlier writes are ignored.
fn update_run_meta(
    updates: &mut HashMap<String, (usize, bool)>,
    id: &str,
    dir: &Path,
    meta: &RunMeta,
) -> Effect {
    let (pending, pinned) = updates.entry(id.to_owned()).or_default();
    *pending += 1;
    *pinned = meta.pinned;
    Effect::UpdateRunMeta {
        dir: dir.to_owned(),
        meta: Box::new(meta.clone()),
    }
}

/// Why `entry` cannot be viewed or merged.
fn unavailable(entry: &HistoryEntry) -> Option<String> {
    if entry.live {
        return Some(IN_PROGRESS.into());
    }
    match (&entry.broken, &entry.results) {
        (Some(reason), _) | (None, Loaded::Failed(reason)) => Some(reason.clone()),
        _ => None,
    }
}

fn counts_of(results: &RunResults) -> Counts {
    Counts {
        passed: results.passed(),
        failed: results.failed(),
        skipped: results.skipped(),
    }
}

/// The sidecar `verdict` of a finished run.
fn verdict_name(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Passed => "passed",
        Verdict::Failed => "failed",
        Verdict::Cancelled => "cancelled",
        Verdict::ExecutionError | Verdict::Running | Verdict::Idle => "error",
    }
}

/// An entry's verdict: its sidecar's, else what its results show.
fn entry_verdict(entry: &HistoryEntry) -> Verdict {
    match entry.meta.as_ref().map(|meta| meta.verdict.as_str()) {
        Some("passed") => return Verdict::Passed,
        Some("failed") => return Verdict::Failed,
        Some("cancelled") => return Verdict::Cancelled,
        Some("error") => return Verdict::ExecutionError,
        _ => {}
    }
    match &entry.results {
        _ if entry.broken.is_some() => Verdict::ExecutionError,
        Loaded::Ready(results) if results.tests.iter().any(|t| t.status == Status::Fail) => {
            Verdict::Failed
        }
        Loaded::Ready(_) => Verdict::Passed,
        Loaded::Failed(_) => Verdict::ExecutionError,
        Loaded::NotLoaded | Loaded::Loading => Verdict::Idle,
    }
}

/// The sidecar written when a run without one is pinned.
fn minimal_meta(entry: &HistoryEntry) -> RunMeta {
    let start_unix_ms = entry
        .started
        .and_then(|started| started.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        });
    RunMeta {
        format: SIDECAR_FORMAT,
        start: entry.started.map(utc_rfc3339).unwrap_or_default(),
        start_unix_ms,
        counts: entry.counts,
        ..RunMeta::default()
    }
}
