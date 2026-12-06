//! Application state and keyboard actions. Core discovery, filters and execution remain UI independent.
use crate::{
    config::Config,
    execution::{
        ExecutionPlan, Scope, plan,
        progress::{ConsoleTest, ProgressTracker},
        results::{RunResults, Status, TestResult},
    },
    filter::{CompiledFilter, Filter},
    model::Project,
};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::Path,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Explorer,
    Filters,
    Help,
}
/// Content of the persistent right-hand detail pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Inspector,
    Execution,
    Results,
}
impl Pane {
    pub const ALL: [Pane; 3] = [Pane::Inspector, Pane::Execution, Pane::Results];
    pub fn label(self) -> &'static str {
        match self {
            Pane::Inspector => "Source",
            Pane::Execution => "Output",
            Pane::Results => "Results",
        }
    }
    pub fn key(self) -> char {
        match self {
            Pane::Inspector => '1',
            Pane::Execution => '2',
            Pane::Results => '3',
        }
    }
}

/// How long a status change stays highlighted in the explorer and results.
pub const FLASH: Duration = Duration::from_millis(1400);

/// A run of something other than the explorer selection: one test, one
/// suite, or the failures of the last run. The user's selection is untouched.
#[derive(Clone, Debug)]
pub struct RunTarget {
    pub label: String,
    pub ids: HashSet<String>,
}

struct FilterSnapshot {
    filter: Filter,
    compiled: CompiledFilter,
    matching: Vec<usize>,
    filter_error: Option<String>,
    cursor: usize,
    tree_offset: usize,
    inspector_scroll: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NodeKind {
    #[default]
    Directory,
    Suite,
    Test,
}
#[derive(Clone, Debug, Default)]
pub struct Node {
    pub key: String,
    pub label: String,
    pub depth: usize,
    pub kind: NodeKind,
    pub tests: Vec<usize>,
    /// Byte length of a leading test-case code in `label`, e.g. `T01-TC02`; 0 when none.
    pub code_end: usize,
    /// Where the readable title starts in `label`.
    pub title_start: usize,
    /// Leading bytes of the code repeated from the parent's code, e.g. `T01-`.
    pub code_shared: usize,
    /// Width of the widest code among siblings, so titles line up in a column.
    pub code_column: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Search,
    Suite,
    Directory,
    Expression,
}
#[derive(Clone, Debug)]
pub enum Dialog {
    Confirm,
    Cancel { quit: bool },
}
#[derive(Debug)]
pub enum Action {
    None,
    Quit,
    Start(Box<ExecutionPlan>),
    Cancel,
    Refresh,
}

pub struct App {
    pub project: Project,
    pub config: Config,
    pub respect_gitignore: bool,
    pub view: View,
    pub pane: Pane,
    filter_snapshot: Option<FilterSnapshot>,
    pub filter: Filter,
    pub compiled: CompiledFilter,
    pub filter_error: Option<String>,
    pub matching: Vec<usize>,
    pub selected: HashSet<String>,
    pub expanded: HashSet<String>,
    pub nodes: Vec<Node>,
    pub visible: Vec<usize>,
    /// Tree rails per visible row: bit `d` is set when the row (at `d` equal to
    /// its depth) or its ancestor at depth `d` has a later visible sibling.
    pub rails: Vec<u128>,
    pub cursor: usize,
    pub tree_offset: usize,
    pub inspector_scroll: usize,
    pub result_scroll: usize,
    pub help_scroll: usize,
    pub inspector_focus: bool,
    pub input: Option<Field>,
    pub tag_cursor: usize,
    pub scope: Scope,
    pub dialog: Option<Dialog>,
    pub dialog_scroll: usize,
    pub preview: Option<ExecutionPlan>,
    pub notice: String,
    pub active: bool,
    pub quit_after_cancel: bool,
    pub refreshing: bool,
    pub started: Option<Instant>,
    pub elapsed: Duration,
    pub exit_code: Option<i32>,
    pub cancelled: bool,
    pub logs: VecDeque<(bool, String)>,
    pub log_scroll: usize,
    pub follow_output: bool,
    pub results: Vec<TestResult>,
    pub result_cursor: usize,
    pub result_by_id: HashMap<String, usize>,
    pub result_error: Option<String>,
    pub last_plan: Option<ExecutionPlan>,
    /// Provisional statuses read from the console during the active run.
    pub live: HashMap<String, Status>,
    tracker: ProgressTracker,
    /// Test ids of the active or most recent plan.
    pub planned: HashSet<String>,
    /// Recent status changes, rendered as a fading highlight.
    pub flashes: HashMap<String, (Status, Instant)>,
    pub target: Option<RunTarget>,
    pub finished_at: Option<Instant>,
}

impl App {
    pub fn new(project: Project, config: Config, respect_gitignore: bool) -> Self {
        let filter = Filter::default();
        let compiled = filter.compile().expect("empty filter is valid");
        let matching = compiled.matching(&project);
        let nodes = build_nodes(&project);
        let expanded = nodes
            .iter()
            .filter(|n| n.kind != NodeKind::Test)
            .map(|n| n.key.clone())
            .collect();
        let mut app = Self {
            project,
            config,
            respect_gitignore,
            view: View::Explorer,
            pane: Pane::Inspector,
            filter_snapshot: None,
            filter,
            compiled,
            filter_error: None,
            matching,
            selected: HashSet::new(),
            expanded,
            nodes,
            visible: vec![],
            rails: vec![],
            cursor: 0,
            tree_offset: 0,
            inspector_scroll: 0,
            result_scroll: 0,
            help_scroll: 0,
            inspector_focus: false,
            input: None,
            tag_cursor: 0,
            scope: Scope::SelectedMatching,
            dialog: None,
            dialog_scroll: 0,
            preview: None,
            notice: "Select tests with Space · r reviews a run · ? shows help".into(),
            active: false,
            quit_after_cancel: false,
            refreshing: false,
            started: None,
            elapsed: Duration::ZERO,
            exit_code: None,
            cancelled: false,
            logs: VecDeque::new(),
            log_scroll: 0,
            follow_output: true,
            results: vec![],
            result_cursor: 0,
            result_by_id: HashMap::new(),
            result_error: None,
            last_plan: None,
            live: HashMap::new(),
            tracker: ProgressTracker::default(),
            planned: HashSet::new(),
            flashes: HashMap::new(),
            target: None,
            finished_at: None,
        };
        app.rebuild_visible();
        app
    }

    pub fn current_node(&self) -> Option<&Node> {
        self.visible.get(self.cursor).map(|&i| &self.nodes[i])
    }
    pub fn current_test(&self) -> Option<&crate::model::Test> {
        let node = self.current_node()?;
        (node.kind == NodeKind::Test).then(|| &self.project.tests[node.tests[0]])
    }
    pub fn selected_matching(&self) -> usize {
        self.matching
            .iter()
            .filter(|&&i| self.selected.contains(&self.project.tests[i].id))
            .count()
    }
    pub fn selected_in(&self, node: &Node) -> usize {
        node.tests
            .iter()
            .filter(|&&i| self.selected.contains(&self.project.tests[i].id))
            .count()
    }
    /// Whether `r` runs only the selection, so tests outside it stay idle.
    pub fn selection_scoped(&self) -> bool {
        matches!(self.scope, Scope::Selected | Scope::SelectedMatching) && !self.selected.is_empty()
    }
    /// Final status from output.xml, else the provisional console status.
    pub fn status_of(&self, test: usize) -> Option<Status> {
        let id = &self.project.tests[test].id;
        self.result_by_id
            .get(id)
            .map(|&i| self.results[i].status)
            .or_else(|| self.live.get(id).copied())
    }
    /// The test Robot is executing now: the first planned test without a
    /// status in the innermost open suite (Robot runs suites in source order).
    pub fn running_test(&self) -> Option<usize> {
        if !self.active {
            return None;
        }
        let suite = self.tracker.current_suite()?;
        self.project.tests.iter().position(|test| {
            suite.matches(&test.suite_name)
                && self.planned.contains(&test.id)
                && !self.live.contains_key(&test.id)
        })
    }
    /// Progress through the plan: (passed, failed, skipped, planned).
    pub fn progress(&self) -> (usize, usize, usize, usize) {
        let mut counts = [0; 3];
        let mut count = |status: Status| {
            counts[match status {
                Status::Pass => 0,
                Status::Fail => 1,
                Status::Skip => 2,
            }] += 1
        };
        if self.active {
            self.live.values().copied().for_each(&mut count);
        } else {
            self.results.iter().map(|r| r.status).for_each(&mut count);
        }
        let planned = if self.active || self.results.is_empty() {
            self.planned.len()
        } else {
            self.results.len()
        };
        (counts[0], counts[1], counts[2], planned)
    }
    /// The highlight strength of a recent status change, from 1.0 down to 0.0.
    pub fn flash(&self, id: &str) -> Option<(Status, f32)> {
        let (status, at) = self.flashes.get(id)?;
        let age = at.elapsed().as_secs_f32() / FLASH.as_secs_f32();
        (age < 1.0).then_some((*status, 1.0 - age))
    }
    /// Whether the screen needs periodic redraws for spinners or highlights.
    pub fn animating(&self) -> bool {
        self.active || !self.flashes.is_empty()
    }
    pub fn tick(&mut self) {
        self.flashes.retain(|_, (_, at)| at.elapsed() < FLASH);
    }
    fn record_console(&mut self, event: ConsoleTest) {
        let mut candidates = self.project.tests.iter().filter(|test| {
            self.planned.contains(&test.id)
                && event.suite.matches(&test.suite_name)
                && event.test.matches(&test.name)
                && !self.live.contains_key(&test.id)
        });
        // Ambiguous console names never mark a test; output.xml settles them.
        if let Some(test) = candidates.next() {
            let id = test.id.clone();
            if candidates.next().is_none() {
                self.flashes
                    .insert(id.clone(), (event.status, Instant::now()));
                self.live.insert(id, event.status);
            }
        }
    }
    /// A source path relative to the opened project, for display.
    pub fn relative<'a>(&self, path: &'a Path) -> &'a Path {
        let root = &self.project.root;
        path.strip_prefix(root)
            .ok()
            .filter(|relative| !relative.as_os_str().is_empty())
            .or_else(|| {
                root.parent()
                    .and_then(|parent| path.strip_prefix(parent).ok())
            })
            .unwrap_or(path)
    }
    pub fn elapsed_now(&self) -> Duration {
        if self.active {
            self.started.map(|s| s.elapsed()).unwrap_or_default()
        } else {
            self.elapsed
        }
    }
    pub fn refresh_filter(&mut self) {
        match self.filter.compile() {
            Ok(compiled) => {
                self.compiled = compiled;
                self.matching = self.compiled.matching(&self.project);
                self.filter_error = None;
                self.rebuild_visible();
            }
            Err(err) => self.filter_error = Some(err.to_string()),
        }
    }
    fn rebuild_visible(&mut self) {
        let focused = self.current_node().map(|n| n.key.clone());
        let mut matching = vec![false; self.project.tests.len()];
        for &i in &self.matching {
            matching[i] = true;
        }
        self.visible.clear();
        let mut collapsed_depth = None;
        for (i, node) in self.nodes.iter().enumerate() {
            if let Some(depth) = collapsed_depth {
                if node.depth > depth {
                    continue;
                }
                collapsed_depth = None;
            }
            if !node.tests.iter().any(|&t| matching[t]) {
                continue;
            }
            self.visible.push(i);
            if node.kind != NodeKind::Test && !self.expanded.contains(&node.key) {
                collapsed_depth = Some(node.depth);
            }
        }
        // Walk upwards: a row has a later sibling while a row of the same depth
        // follows it before any shallower row closes its parent.
        self.rails = vec![0; self.visible.len()];
        let mut open: u128 = 0;
        for row in (0..self.visible.len()).rev() {
            let depth = self.nodes[self.visible[row]].depth.min(126);
            let bit = 1u128 << depth;
            open &= (bit << 1) - 1;
            self.rails[row] = open;
            open |= bit;
        }
        if let Some(key) = focused
            && let Some(position) = self.visible.iter().position(|&i| self.nodes[i].key == key)
        {
            self.cursor = position;
        }
        self.cursor = self.cursor.min(self.visible.len().saturating_sub(1));
        self.inspector_scroll = 0;
    }
    pub fn replace_project(&mut self, project: Project) {
        self.project = project;
        let ids: HashSet<_> = self.project.tests.iter().map(|t| t.id.as_str()).collect();
        self.selected.retain(|id| ids.contains(id.as_str()));
        self.nodes = build_nodes(&self.project);
        self.refresh_filter();
        self.associate_results();
        self.refreshing = false;
        self.notice = format!(
            "Refreshed {} tests in {:.0?}",
            self.project.tests.len(),
            self.project.discovery_elapsed
        );
    }
    pub fn append_output(&mut self, stderr: bool, line: String) {
        const MAX_LINES: usize = 5_000;
        if self.logs.len() == MAX_LINES {
            self.logs.pop_front();
        }
        let line: String = line
            .chars()
            .filter(|c| !c.is_control() || *c == '\t')
            .take(4096)
            .collect();
        if !stderr
            && self.active
            && let Some(event) = self.tracker.feed(&line)
        {
            self.record_console(event);
        }
        self.logs.push_back((stderr, line));
    }
    pub fn finish(
        &mut self,
        code: Option<i32>,
        cancelled: bool,
        elapsed: Duration,
        results: std::result::Result<RunResults, String>,
    ) {
        self.active = false;
        if matches!(self.dialog, Some(Dialog::Cancel { .. })) {
            self.dialog = None;
        }
        self.elapsed = elapsed;
        self.exit_code = code;
        self.cancelled = cancelled;
        match results {
            Ok(results) => {
                self.results = results.tests;
                self.result_error = None;
            }
            Err(error) => {
                self.results.clear();
                self.result_error = Some(error);
            }
        }
        self.result_cursor = 0;
        self.result_scroll = 0;
        self.associate_results();
        // Flash final statuses the console could not report or reported differently.
        let now = Instant::now();
        for (id, &index) in &self.result_by_id {
            let status = self.results[index].status;
            if self.live.get(id) != Some(&status) {
                self.flashes.insert(id.clone(), (status, now));
            }
        }
        self.live.clear();
        self.finished_at = Some(now);
        self.notice = if cancelled {
            "Execution cancelled. Partial artifacts may be incomplete.".into()
        } else if self.result_error.is_some() {
            "Execution ended; result reconciliation failed. See execution output.".into()
        } else if self.results.iter().any(|r| r.status == Status::Fail) {
            // The header already states the verdict and counts; say what's next.
            "Run finished · 3 shows each failure · F reruns the failed tests".into()
        } else {
            "Run finished · 3 lists results and artifacts".into()
        };
    }
    fn associate_results(&mut self) {
        self.result_by_id.clear();
        let mut identities: HashMap<String, Vec<usize>> =
            HashMap::with_capacity(self.project.tests.len());
        for (index, test) in self.project.tests.iter().enumerate() {
            identities
                .entry(format!("{}.{}", test.suite_name, test.name))
                .or_default()
                .push(index);
        }
        for (result_index, result) in self.results.iter().enumerate() {
            let Some(indices) = identities.get(&result.long_name) else {
                continue;
            };
            let mut candidates = indices
                .iter()
                .map(|&index| &self.project.tests[index])
                .filter(|test| {
                    result.source.as_ref().is_none_or(|path| path == &test.path)
                        && result.line.is_none_or(|line| line == test.start_line)
                });
            if let Some(test) = candidates.next()
                && candidates.next().is_none()
            {
                self.result_by_id.insert(test.id.clone(), result_index);
            }
        }
    }
    fn current_field_mut(&mut self, field: Field) -> &mut String {
        match field {
            Field::Search => &mut self.filter.search,
            Field::Suite => &mut self.filter.suite,
            Field::Directory => &mut self.filter.directory,
            Field::Expression => &mut self.filter.expression,
        }
    }
    fn update_preview(&mut self) {
        self.dialog_scroll = 0;
        self.preview = None;
        if let Some(err) = &self.filter_error {
            self.notice = format!("Fix the filter expression before execution: {err}");
            return;
        }
        let (selected, scope) = match &self.target {
            Some(target) => (&target.ids, Scope::Selected),
            None => (&self.selected, self.scope),
        };
        match plan(&self.project, &self.config, selected, &self.compiled, scope) {
            Ok(plan) => {
                let count = plan.test_ids.len();
                self.notice = format!("Review {count} test{} before starting", plural(count));
                self.preview = Some(plan);
            }
            Err(err) => self.notice = err.to_string(),
        }
    }
    fn open_confirmation(&mut self) {
        if self.active {
            self.notice = "An execution is already active".into();
            self.show_pane(Pane::Execution);
            return;
        }
        self.update_preview();
        self.dialog = Some(Dialog::Confirm);
    }
    fn close_dialog(&mut self) {
        self.dialog = None;
        self.preview = None;
        self.target = None;
    }
    /// Review a run of exactly these tests without changing the selection.
    fn run_target(&mut self, label: String, ids: HashSet<String>) {
        if self.active {
            self.notice = "Wait for the active execution to finish".into();
            return;
        }
        if ids.is_empty() {
            self.notice = format!("Nothing to run for {label}");
            return;
        }
        self.target = Some(RunTarget { label, ids });
        self.open_confirmation();
    }
    /// Run whatever the focused pane points at: an explorer node, the
    /// inspected test, or the highlighted result.
    fn run_current(&mut self) {
        if self.inspector_focus && self.pane == Pane::Results {
            let Some(result) = self.results.get(self.result_cursor) else {
                self.notice = "No result to rerun".into();
                return;
            };
            let label = result.name.clone();
            let id = self
                .result_by_id
                .iter()
                .find(|(_, index)| **index == self.result_cursor)
                .map(|(id, _)| id.clone());
            match id {
                Some(id) => self.run_target(label, HashSet::from([id])),
                None => {
                    self.notice = format!("{label} is not uniquely associated with a source test")
                }
            }
            return;
        }
        let Some(node) = self.current_node() else {
            return;
        };
        let label = node.label.trim_end_matches('/').to_owned();
        let ids = node
            .tests
            .iter()
            .map(|&i| self.project.tests[i].id.clone())
            .collect();
        self.run_target(label, ids);
    }
    fn cycle_pane(&mut self, forward: bool) {
        let at = Pane::ALL.iter().position(|p| *p == self.pane).unwrap_or(0);
        let next = (at + if forward { 1 } else { Pane::ALL.len() - 1 }) % Pane::ALL.len();
        self.show_pane(Pane::ALL[next]);
    }
    fn change_scope(&mut self, forward: bool) {
        let scopes = [
            Scope::SelectedMatching,
            Scope::Selected,
            Scope::Matching,
            Scope::Project,
        ];
        let at = scopes
            .iter()
            .position(|s| *s == self.scope)
            .unwrap_or_default();
        self.scope = scopes[(at + if forward { 1 } else { 3 }) % scopes.len()];
    }
    fn toggle_current(&mut self) {
        let Some(node) = self.current_node() else {
            return;
        };
        let ids: Vec<_> = node
            .tests
            .iter()
            .map(|&i| self.project.tests[i].id.clone())
            .collect();
        let all_selected = ids.iter().all(|id| self.selected.contains(id));
        for id in ids {
            if all_selected {
                self.selected.remove(&id);
            } else {
                self.selected.insert(id);
            }
        }
        self.notice = format!(
            "{} selected · {} selected matching filters",
            self.selected.len(),
            self.selected_matching()
        );
    }
    fn move_cursor(&mut self, delta: isize) {
        let (cursor, length) = if self.view == View::Filters {
            (&mut self.tag_cursor, self.project.tags.len())
        } else if self.inspector_focus && self.pane == Pane::Results {
            self.result_scroll = 0;
            (&mut self.result_cursor, self.results.len())
        } else {
            self.inspector_scroll = 0;
            (&mut self.cursor, self.visible.len())
        };
        *cursor = cursor
            .saturating_add_signed(delta)
            .min(length.saturating_sub(1));
    }

    pub fn open_filters(&mut self) {
        if self.view == View::Filters {
            return;
        }
        self.filter_snapshot = Some(FilterSnapshot {
            filter: self.filter.clone(),
            compiled: self.compiled.clone(),
            matching: self.matching.clone(),
            filter_error: self.filter_error.clone(),
            cursor: self.cursor,
            tree_offset: self.tree_offset,
            inspector_scroll: self.inspector_scroll,
        });
        self.view = View::Filters;
        self.input = None;
    }
    fn cancel_filters(&mut self) {
        if let Some(snapshot) = self.filter_snapshot.take() {
            self.filter = snapshot.filter;
            self.compiled = snapshot.compiled;
            self.matching = snapshot.matching;
            self.filter_error = snapshot.filter_error;
            self.rebuild_visible();
            self.cursor = snapshot.cursor.min(self.visible.len().saturating_sub(1));
            self.tree_offset = snapshot.tree_offset;
            self.inspector_scroll = snapshot.inspector_scroll;
        }
        self.view = View::Explorer;
        self.input = None;
        self.notice = "Filter changes cancelled".into();
    }
    fn apply_filters(&mut self) {
        if self.filter_error.is_some() {
            self.notice = "Fix the filter expression before applying".into();
            return;
        }
        self.filter_snapshot = None;
        self.view = View::Explorer;
        self.input = None;
        self.notice = format!(
            "Filters applied · {} matching · {} selected matches",
            self.matching.len(),
            self.selected_matching()
        );
    }
    fn next_filter_field(&mut self) {
        self.input = match self.input {
            None => Some(Field::Search),
            Some(Field::Search) => Some(Field::Suite),
            Some(Field::Suite) => Some(Field::Directory),
            Some(Field::Directory) => Some(Field::Expression),
            Some(Field::Expression) => None,
        };
    }
    pub fn show_pane(&mut self, pane: Pane) {
        self.pane = pane;
        self.view = View::Explorer;
        self.inspector_focus = true;
    }
    fn add_tag(&mut self) {
        if let Some(tag) = self.project.tags.keys().nth(self.tag_cursor) {
            let quoted = format!("\"{}\"", tag.replace('\\', "\\\\").replace('"', "\\\""));
            let expression = self.filter.expression.trim_end();
            let separator = if expression.is_empty()
                || expression.ends_with('(')
                || expression.ends_with("AND")
                || expression.ends_with("OR")
                || expression.ends_with("NOT")
            {
                " "
            } else {
                " AND "
            };
            self.filter.expression = format!("{expression}{separator}{quoted}")
                .trim_start()
                .to_string();
            self.refresh_filter();
        }
    }
    fn append_operator(&mut self, operator: &str) {
        if !self.filter.expression.is_empty() {
            self.filter.expression.push(' ');
        }
        self.filter.expression.push_str(operator);
        self.refresh_filter();
    }
    pub fn start_state(&mut self, plan: ExecutionPlan) {
        self.planned = plan.test_ids.iter().cloned().collect();
        self.live.clear();
        self.flashes.clear();
        self.tracker = ProgressTracker::default();
        self.target = None;
        self.finished_at = None;
        self.active = true;
        self.started = Some(Instant::now());
        self.elapsed = Duration::ZERO;
        self.quit_after_cancel = false;
        self.cancelled = false;
        self.exit_code = None;
        self.result_error = None;
        self.results.clear();
        self.result_by_id.clear();
        self.result_cursor = 0;
        self.result_scroll = 0;
        self.logs.clear();
        self.log_scroll = 0;
        self.follow_output = true;
        self.last_plan = Some(plan);
        self.show_pane(Pane::Execution);
        self.dialog = None;
        self.notice =
            "Running · live output; test counts will be reconciled from output.xml".into();
    }
    fn rerun_failed(&mut self) {
        if self.active {
            self.notice = "Wait for the active execution to finish".into();
            return;
        }
        let failed_ids: HashSet<_> = self
            .result_by_id
            .iter()
            .filter(|(_, index)| self.results[**index].status == Status::Fail)
            .map(|(id, _)| id.clone())
            .collect();
        let failed_count = self
            .results
            .iter()
            .filter(|r| r.status == Status::Fail)
            .count();
        if failed_ids.is_empty() || failed_ids.len() != failed_count {
            self.notice = "No uniquely associated failed tests to rerun".into();
            return;
        }
        let label = format!("{failed_count} failed test{}", plural(failed_count));
        self.run_target(label, failed_ids);
    }
    pub fn key(&mut self, key: KeyEvent) -> Action {
        if key.kind == crossterm::event::KeyEventKind::Release {
            return Action::None;
        }
        if let Some(field) = self.input {
            match key.code {
                KeyCode::Enter
                    if self.view == View::Filters
                        && key.modifiers.contains(KeyModifiers::CONTROL) =>
                {
                    self.apply_filters()
                }
                KeyCode::Tab if self.view == View::Filters => self.next_filter_field(),
                KeyCode::Esc | KeyCode::Enter => self.input = None,
                KeyCode::Backspace => {
                    self.current_field_mut(field).pop();
                    self.refresh_filter();
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.current_field_mut(field).clear();
                    self.refresh_filter();
                }
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    self.current_field_mut(field).push(c);
                    self.refresh_filter();
                }
                _ => {}
            }
            return Action::None;
        }
        if let Some(dialog) = self.dialog.clone() {
            match dialog {
                Dialog::Confirm => match key.code {
                    KeyCode::Char('j') | KeyCode::Down => {
                        self.dialog_scroll = self.dialog_scroll.saturating_add(1)
                    }
                    KeyCode::Char('k') | KeyCode::Up => {
                        self.dialog_scroll = self.dialog_scroll.saturating_sub(1)
                    }
                    KeyCode::PageDown => self.dialog_scroll = self.dialog_scroll.saturating_add(15),
                    KeyCode::PageUp => self.dialog_scroll = self.dialog_scroll.saturating_sub(15),
                    KeyCode::Esc | KeyCode::Char('q') => self.close_dialog(),
                    // A focused target has a fixed scope: exactly its tests.
                    KeyCode::Left | KeyCode::Char('h') if self.target.is_none() => {
                        self.change_scope(false);
                        self.update_preview();
                    }
                    KeyCode::Right | KeyCode::Char('l') | KeyCode::Tab | KeyCode::Char('s')
                        if self.target.is_none() =>
                    {
                        self.change_scope(true);
                        self.update_preview();
                    }
                    KeyCode::Enter => {
                        if let Some(plan) = self.preview.take() {
                            self.dialog = None;
                            self.target = None;
                            return Action::Start(Box::new(plan));
                        }
                    }
                    _ => {}
                },
                Dialog::Cancel { quit } => match key.code {
                    KeyCode::Esc | KeyCode::Char('n') => self.dialog = None,
                    KeyCode::Enter | KeyCode::Char('y') => {
                        self.dialog = None;
                        self.quit_after_cancel = quit;
                        self.notice = if quit {
                            "Cancelling execution; quit after the process has stopped".into()
                        } else {
                            "Cancellation requested".into()
                        };
                        return Action::Cancel;
                    }
                    _ => {}
                },
            }
            return Action::None;
        }
        let quit = key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
        if quit || key.code == KeyCode::Char('q') && self.view == View::Explorer {
            if self.active {
                self.dialog = Some(Dialog::Cancel { quit: true });
                return Action::None;
            }
            return Action::Quit;
        }
        if self.view == View::Filters {
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('f') => self.cancel_filters(),
                KeyCode::Enter => self.apply_filters(),
                _ => self.filter_key(key),
            }
            return Action::None;
        }
        if self.view == View::Help {
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?') => {
                    self.view = View::Explorer
                }
                KeyCode::Char('j') | KeyCode::Down => {
                    self.help_scroll = self.help_scroll.saturating_add(1)
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    self.help_scroll = self.help_scroll.saturating_sub(1)
                }
                KeyCode::PageDown => self.help_scroll = self.help_scroll.saturating_add(12),
                KeyCode::PageUp => self.help_scroll = self.help_scroll.saturating_sub(12),
                KeyCode::Home | KeyCode::Char('g') => self.help_scroll = 0,
                KeyCode::End | KeyCode::Char('G') => self.help_scroll = 45,
                _ => {}
            }
            return Action::None;
        }
        match key.code {
            KeyCode::Char('1') => self.show_pane(Pane::Inspector),
            KeyCode::Char('2') => self.show_pane(Pane::Execution),
            KeyCode::Char('3') | KeyCode::Char('4') => self.show_pane(Pane::Results),
            KeyCode::Char(']') => self.cycle_pane(true),
            KeyCode::Char('[') => self.cycle_pane(false),
            KeyCode::Char('f') => self.open_filters(),
            KeyCode::Char('?') => {
                self.view = View::Help;
                self.help_scroll = 0;
            }
            KeyCode::Esc => self.inspector_focus = false,
            KeyCode::Tab => self.inspector_focus = !self.inspector_focus,
            KeyCode::Char('R') if !self.refreshing && !self.active => {
                self.refreshing = true;
                self.notice = "Refreshing project…".into();
                return Action::Refresh;
            }
            KeyCode::Char('r') if self.inspector_focus && self.pane == Pane::Execution => {
                if self.active {
                    self.notice = "An execution is already active".into();
                } else if let Some(previous) = &self.last_plan {
                    match previous.fresh_run() {
                        Ok(next) => {
                            self.scope = next.scope;
                            self.dialog_scroll = 0;
                            self.preview = Some(next);
                            self.dialog = Some(Dialog::Confirm);
                        }
                        Err(error) => self.notice = error.to_string(),
                    }
                } else {
                    self.notice = "No previous execution to rerun".into();
                }
            }
            KeyCode::Char('r') => {
                self.target = None;
                self.open_confirmation()
            }
            KeyCode::Char('t') => self.run_current(),
            KeyCode::Enter if self.inspector_focus && self.pane == Pane::Results => {
                self.run_current()
            }
            KeyCode::Char('F') => self.rerun_failed(),
            KeyCode::Char('c') if self.active => self.dialog = Some(Dialog::Cancel { quit: false }),
            KeyCode::Char('/') => self.input = Some(Field::Search),
            _ if self.inspector_focus => self.pane_key(key),
            _ => self.tree_key(key),
        }
        Action::None
    }
    fn tree_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.move_cursor(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_cursor(-1),
            KeyCode::Home | KeyCode::Char('g') => {
                self.cursor = 0;
                self.inspector_scroll = 0;
            }
            KeyCode::End | KeyCode::Char('G') => {
                self.cursor = self.visible.len().saturating_sub(1);
                self.inspector_scroll = 0;
            }
            KeyCode::PageDown => self.move_cursor(15),
            KeyCode::PageUp => self.move_cursor(-15),
            KeyCode::Char('h') | KeyCode::Left => {
                if let Some(node) = self.current_node() {
                    if node.kind != NodeKind::Test && self.expanded.contains(&node.key) {
                        let key = node.key.clone();
                        self.expanded.remove(&key);
                        self.rebuild_visible();
                    } else {
                        let depth = node.depth;
                        if let Some(parent) = self.visible[..self.cursor]
                            .iter()
                            .rposition(|&i| self.nodes[i].depth < depth)
                        {
                            self.cursor = parent;
                            self.inspector_scroll = 0;
                        }
                    }
                }
            }
            KeyCode::Char('l') | KeyCode::Right => {
                if let Some(node) = self.current_node() {
                    let key = node.key.clone();
                    self.expanded.insert(key);
                    self.rebuild_visible();
                }
            }
            KeyCode::Enter => {
                if self.current_test().is_some() {
                    self.show_pane(Pane::Inspector);
                } else if let Some(node) = self.current_node() {
                    let key = node.key.clone();
                    if !self.expanded.remove(&key) {
                        self.expanded.insert(key);
                    }
                    self.rebuild_visible();
                }
            }
            KeyCode::Char('-') => {
                // The cursor's outermost ancestor stays visible, so focus moves there.
                if let Some(root) = self.visible
                    [..=self.cursor.min(self.visible.len().saturating_sub(1))]
                    .iter()
                    .rposition(|&i| self.nodes[i].depth == 0)
                {
                    self.cursor = root;
                }
                self.expanded.clear();
                self.rebuild_visible();
                self.notice = "Collapsed every group · + expands them again".into();
            }
            KeyCode::Char('+') | KeyCode::Char('=') => {
                self.expanded = self
                    .nodes
                    .iter()
                    .filter(|n| n.kind != NodeKind::Test)
                    .map(|n| n.key.clone())
                    .collect();
                self.rebuild_visible();
                self.notice = "Expanded every group".into();
            }
            KeyCode::Char(' ') => self.toggle_current(),
            KeyCode::Char('a') => {
                for &i in &self.matching {
                    self.selected.insert(self.project.tests[i].id.clone());
                }
            }
            KeyCode::Char('u') => self.selected.clear(),
            KeyCode::Char('s') => self.change_scope(true),
            _ => {}
        }
    }
    fn pane_key(&mut self, key: KeyEvent) {
        let delta = match key.code {
            KeyCode::Char('j') | KeyCode::Down => 1,
            KeyCode::Char('k') | KeyCode::Up => -1,
            KeyCode::PageDown => 12,
            KeyCode::PageUp => -12,
            _ => 0,
        };
        match self.pane {
            Pane::Inspector => match key.code {
                KeyCode::Home | KeyCode::Char('g') => self.inspector_scroll = 0,
                KeyCode::End | KeyCode::Char('G') => {
                    self.inspector_scroll = self
                        .current_test()
                        .map(|t| t.source.lines().count() + 16)
                        .unwrap_or(0)
                }
                _ => self.inspector_scroll = self.inspector_scroll.saturating_add_signed(delta),
            },
            Pane::Execution => match key.code {
                KeyCode::Home | KeyCode::Char('g') => {
                    self.log_scroll = self.logs.len().saturating_sub(1);
                    self.follow_output = false;
                }
                KeyCode::End | KeyCode::Char('G') => {
                    self.log_scroll = 0;
                    self.follow_output = true;
                }
                _ if delta != 0 => {
                    self.log_scroll = self
                        .log_scroll
                        .saturating_add_signed(-delta)
                        .min(self.logs.len().saturating_sub(1));
                    self.follow_output = self.log_scroll == 0;
                }
                _ => {}
            },
            Pane::Results => match key.code {
                KeyCode::PageDown => self.result_scroll = self.result_scroll.saturating_add(12),
                KeyCode::PageUp => self.result_scroll = self.result_scroll.saturating_sub(12),
                KeyCode::Home => {
                    self.result_cursor = 0;
                    self.result_scroll = 0;
                }
                KeyCode::End => {
                    self.result_cursor = self.results.len().saturating_sub(1);
                    self.result_scroll = 0;
                }
                _ if delta != 0 => self.move_cursor(delta),
                _ => {}
            },
        }
    }
    fn filter_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.move_cursor(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_cursor(-1),
            KeyCode::Char(' ') => self.add_tag(),
            KeyCode::Char('/') => self.input = Some(Field::Search),
            KeyCode::Char('s') => self.input = Some(Field::Suite),
            KeyCode::Char('d') => self.input = Some(Field::Directory),
            KeyCode::Char('e') => self.input = Some(Field::Expression),
            KeyCode::Tab | KeyCode::BackTab => self.next_filter_field(),
            KeyCode::Char('&') => self.append_operator("AND"),
            KeyCode::Char('|') => self.append_operator("OR"),
            KeyCode::Char('!') => self.append_operator("NOT"),
            KeyCode::Char('(') => self.append_operator("("),
            KeyCode::Char(')') => self.append_operator(")"),
            KeyCode::Backspace => {
                self.filter.expression = self
                    .filter
                    .expression
                    .trim_end()
                    .rsplit_once(' ')
                    .map(|(left, _)| left.to_string())
                    .unwrap_or_default();
                self.refresh_filter();
            }
            KeyCode::Char('u') => {
                self.filter = Filter::default();
                self.refresh_filter();
            }
            _ => {}
        }
    }
}

pub fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

#[derive(Default)]
struct Branch {
    directories: BTreeMap<String, Branch>,
    suites: Vec<usize>,
}
fn build_nodes(project: &Project) -> Vec<Node> {
    let root_dir = if project.root.is_file() {
        project.root.parent().unwrap_or(Path::new("."))
    } else {
        &project.root
    };
    let mut branch = Branch::default();
    for (i, suite) in project.suites.iter().enumerate() {
        let relative = suite.path.strip_prefix(root_dir).unwrap_or(&suite.path);
        let mut at = &mut branch;
        if let Some(parent) = relative.parent() {
            for component in parent.components() {
                at = at
                    .directories
                    .entry(component.as_os_str().to_string_lossy().to_string())
                    .or_default();
            }
        }
        at.suites.push(i);
    }
    fn flatten(
        branch: &Branch,
        path: &Path,
        depth: usize,
        project: &Project,
        out: &mut Vec<Node>,
    ) -> Vec<usize> {
        let mut descendants = vec![];
        for (name, child) in &branch.directories {
            let child_path = path.join(name);
            let index = out.len();
            out.push(Node {
                key: format!("dir:{}", child_path.display()),
                label: format!("{name}/"),
                depth,
                kind: NodeKind::Directory,
                ..Node::default()
            });
            let tests = flatten(child, &child_path, depth + 1, project, out);
            descendants.extend(&tests);
            out[index].tests = tests;
        }
        let mut suites = branch.suites.clone();
        suites.sort_by_key(|&i| &project.suites[i].path);
        for i in suites {
            let suite = &project.suites[i];
            // Robot's own suite name (`T01 Authentication`), not the file name.
            out.push(Node {
                key: format!("suite:{}", suite.path.display()),
                label: suite.name.clone(),
                depth,
                kind: NodeKind::Suite,
                tests: suite.tests.clone(),
                ..Node::default()
            });
            descendants.extend(&suite.tests);
            for &test_index in &suite.tests {
                let test = &project.tests[test_index];
                out.push(Node {
                    key: test.id.clone(),
                    label: test.name.clone(),
                    depth: depth + 1,
                    kind: NodeKind::Test,
                    tests: vec![test_index],
                    ..Node::default()
                });
            }
        }
        descendants
    }
    let mut nodes = vec![];
    flatten(&branch, root_dir, 0, project, &mut nodes);
    annotate_codes(&mut nodes);
    nodes
}

/// Split test-case codes from titles, find the part each code repeats from
/// its parent (`T01-` under `T01`), and size one code column per sibling group.
fn annotate_codes(nodes: &mut [Node]) {
    let mut parents = vec![None; nodes.len()];
    let mut stack: Vec<usize> = vec![];
    for i in 0..nodes.len() {
        if let Some((end, start)) = crate::model::split_code(&nodes[i].label) {
            nodes[i].code_end = end;
            nodes[i].title_start = start;
        }
        while stack
            .last()
            .is_some_and(|&p| nodes[p].depth >= nodes[i].depth)
        {
            stack.pop();
        }
        parents[i] = stack.last().copied();
        if let Some(p) = parents[i] {
            let parent = &nodes[p].label[..nodes[p].code_end];
            let code = &nodes[i].label[..nodes[i].code_end];
            if !parent.is_empty()
                && code.len() > parent.len() + 1
                && code.starts_with(parent)
                && b"-_.".contains(&code.as_bytes()[parent.len()])
            {
                nodes[i].code_shared = parent.len() + 1;
            }
        }
        stack.push(i);
    }
    let mut widest: HashMap<Option<usize>, usize> = HashMap::new();
    for (node, parent) in nodes.iter().zip(&parents) {
        let width = widest.entry(*parent).or_default();
        *width = (*width).max(node.code_end);
    }
    for (node, parent) in nodes.iter_mut().zip(&parents) {
        node.code_column = widest[parent];
    }
}

/// Launch the terminal explorer with no initial browsing filters.
pub async fn run(project: Project, config: Config, respect_gitignore: bool) -> Result<()> {
    crate::ui::run(project, config, respect_gitignore).await
}

/// Launch with filters supplied on the command line.
pub async fn run_with_filter(
    project: Project,
    config: Config,
    respect_gitignore: bool,
    filter: Filter,
) -> Result<()> {
    crate::ui::run_with_filter(project, config, respect_gitignore, filter).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Suite, Test};
    use std::path::PathBuf;
    fn app() -> App {
        let mut project = Project {
            root: PathBuf::from("/project"),
            ..Project::default()
        };
        project.tests = (0..3)
            .map(|i| Test {
                id: format!("id{i}"),
                name: format!("Test {i}"),
                suite_name: "Project.Suite".into(),
                path: PathBuf::from("/project/sub/suite.robot"),
                ..Test::default()
            })
            .collect();
        project.suites.push(Suite {
            name: "Suite".into(),
            long_name: "Project.Suite".into(),
            path: PathBuf::from("/project/sub/suite.robot"),
            tests: vec![0, 1, 2],
        });
        App::new(project, Config::default(), true)
    }
    fn key(app: &mut App, code: KeyCode) {
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
    #[test]
    fn recursive_selection_has_no_duplicates_and_clears() {
        let mut app = app();
        assert_eq!(app.nodes[0].kind, NodeKind::Directory);
        key(&mut app, KeyCode::Char(' '));
        assert_eq!(app.selected.len(), 3);
        key(&mut app, KeyCode::Down);
        key(&mut app, KeyCode::Char(' '));
        assert!(app.selected.is_empty());
        key(&mut app, KeyCode::Down);
        key(&mut app, KeyCode::Char(' '));
        assert_eq!(app.selected.len(), 1);
        assert_eq!(app.selected_in(&app.nodes[0]), 1);
    }
    fn families() -> App {
        let mut project = Project {
            root: PathBuf::from("/project"),
            ..Project::default()
        };
        for (suite, names) in [
            (
                "T01 Login",
                &["T01-TC01 Valid", "T01-TC02 Invalid", "T01-TC10 Locked"][..],
            ),
            ("T02 Data", &["T02-TC01 Fields", "Untracked case"][..]),
        ] {
            let path = PathBuf::from(format!("/project/{}.robot", &suite[..3]));
            let first = project.tests.len();
            for name in names {
                project.tests.push(Test {
                    id: format!("{suite}/{name}"),
                    name: (*name).into(),
                    suite_name: format!("Project.{suite}"),
                    path: path.clone(),
                    ..Test::default()
                });
            }
            project.suites.push(Suite {
                name: suite.into(),
                long_name: format!("Project.{suite}"),
                path,
                tests: (first..project.tests.len()).collect(),
            });
        }
        App::new(project, Config::default(), true)
    }
    #[test]
    fn family_codes_share_a_column_and_rails_close_each_group() {
        let app = families();
        let labels: Vec<_> = app.nodes.iter().map(|n| n.label.as_str()).collect();
        assert_eq!(labels[0], "T01 Login", "suites use Robot names, not files");
        let valid = &app.nodes[1];
        assert_eq!(&valid.label[..valid.code_end], "T01-TC01");
        assert_eq!(&valid.label[valid.title_start..], "Valid");
        assert_eq!(&valid.label[..valid.code_shared], "T01-");
        assert_eq!(valid.code_column, 8);
        let untracked = app
            .nodes
            .iter()
            .find(|n| n.label == "Untracked case")
            .unwrap();
        assert_eq!((untracked.code_end, untracked.code_column), (0, 8));
        assert_eq!(app.nodes[0].code_column, 3, "suites align among suites");
        // Rows: T01, three tests, T02, two tests.
        let has_next_sibling: Vec<_> = (0..app.visible.len())
            .map(|row| {
                let depth = app.nodes[app.visible[row]].depth;
                app.rails[row] & (1 << depth) != 0
            })
            .collect();
        assert_eq!(
            has_next_sibling,
            [true, true, true, false, false, true, false]
        );
    }
    #[test]
    fn minus_collapses_everything_onto_the_cursor_family_and_plus_restores() {
        let mut app = families();
        app.cursor = 6; // the last test of T02
        key(&mut app, KeyCode::Char('-'));
        assert_eq!(app.visible.len(), 2);
        assert_eq!(app.current_node().unwrap().label, "T02 Data");
        key(&mut app, KeyCode::Char('+'));
        assert_eq!(app.visible.len(), 7);
        assert_eq!(app.current_node().unwrap().label, "T02 Data");
    }
    #[test]
    fn collapse_navigation_and_search_preserve_selection() {
        let mut app = app();
        key(&mut app, KeyCode::Char('a'));
        key(&mut app, KeyCode::Left);
        assert_eq!(app.visible.len(), 1);
        key(&mut app, KeyCode::Right);
        assert_eq!(app.visible.len(), 5);
        key(&mut app, KeyCode::Char('/'));
        key(&mut app, KeyCode::Char('q'));
        assert!(app.input.is_some());
        assert_eq!(app.filter.search, "q");
        assert_eq!(app.selected.len(), 3);
        key(&mut app, KeyCode::Esc);
        assert!(app.input.is_none());
    }
    #[test]
    fn filter_popup_previews_then_applies_or_restores_the_workspace() {
        let mut app = app();
        key(&mut app, KeyCode::Char('a'));
        app.cursor = 3;
        app.inspector_scroll = 2;
        app.show_pane(Pane::Execution);
        app.open_filters();
        key(&mut app, KeyCode::Char('/'));
        key(&mut app, KeyCode::Char('0'));
        assert_eq!(app.matching.len(), 1);
        key(&mut app, KeyCode::Enter); // finish text, keep popup open
        assert_eq!(app.view, View::Filters);
        key(&mut app, KeyCode::Esc); // cancel draft
        assert_eq!(app.view, View::Explorer);
        assert_eq!(app.pane, Pane::Execution);
        assert!(app.inspector_focus);
        assert_eq!((app.cursor, app.inspector_scroll), (3, 2));
        assert_eq!(app.matching.len(), 3);
        assert_eq!(app.selected.len(), 3);
        app.open_filters();
        key(&mut app, KeyCode::Char('/'));
        key(&mut app, KeyCode::Char('0'));
        key(&mut app, KeyCode::Enter);
        key(&mut app, KeyCode::Enter); // apply
        assert_eq!(app.view, View::Explorer);
        assert_eq!(app.matching.len(), 1);
        assert_eq!(app.selected.len(), 3);
    }
    #[test]
    fn invalid_popup_draft_cannot_apply_and_shortcuts_remain_text() {
        let mut app = app();
        app.open_filters();
        key(&mut app, KeyCode::Char('e'));
        for c in "smoke AND".chars() {
            key(&mut app, KeyCode::Char(c));
        }
        key(&mut app, KeyCode::Enter);
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.view, View::Filters);
        assert!(app.filter_error.is_some());
        key(&mut app, KeyCode::Esc);
        assert_eq!(app.view, View::Explorer);
        assert!(app.filter.expression.is_empty());
        assert!(app.filter_error.is_none());
        app.open_filters();
        key(&mut app, KeyCode::Char('/'));
        for c in "q134rf".chars() {
            key(&mut app, KeyCode::Char(c));
        }
        assert_eq!(app.view, View::Filters);
        assert_eq!(app.filter.search, "q134rf");
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL));
        assert_eq!(app.view, View::Explorer);
    }
    #[test]
    fn pane_shortcuts_keep_the_tree_and_selection_and_switch_focus() {
        let mut app = app();
        key(&mut app, KeyCode::Char('a'));
        app.cursor = 2;
        for (code, pane) in [
            ('2', Pane::Execution),
            ('3', Pane::Results),
            ('1', Pane::Inspector),
            (']', Pane::Execution),
            ('[', Pane::Inspector),
        ] {
            key(&mut app, KeyCode::Char(code));
            assert_eq!(app.view, View::Explorer);
            assert_eq!(app.pane, pane);
            assert!(app.inspector_focus);
            assert_eq!(app.cursor, 2);
            assert_eq!(app.selected.len(), 3);
        }
        key(&mut app, KeyCode::Tab);
        assert!(!app.inspector_focus);
        key(&mut app, KeyCode::Down);
        assert_eq!(app.cursor, 3);
    }
    #[test]
    fn starting_an_execution_opens_output_in_the_same_workspace() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("suite.robot");
        std::fs::write(&path, "*** Test Cases ***\nExample\n    No Operation\n").unwrap();
        let project = crate::discovery::discover(&path, true).unwrap();
        let mut app = App::new(project, Config::default(), true);
        key(&mut app, KeyCode::Char('a'));
        key(&mut app, KeyCode::Char('r'));
        let Action::Start(plan) = app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)) else {
            panic!("execution confirmation did not produce a plan")
        };
        let cursor = app.cursor;
        app.start_state(*plan);
        assert_eq!(app.view, View::Explorer);
        assert_eq!(app.pane, Pane::Execution);
        assert!(app.inspector_focus);
        assert!(app.active);
        assert_eq!(app.cursor, cursor);
        assert_eq!(app.selected.len(), 1);
        // Tab returns to the persistent tree without changing output content.
        key(&mut app, KeyCode::Tab);
        assert!(!app.inspector_focus);
        assert_eq!(app.pane, Pane::Execution);
    }

    #[test]
    fn run_this_targets_the_cursor_without_changing_the_selection() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("suite.robot");
        std::fs::write(
            &path,
            "*** Test Cases ***\nFirst\n    No Operation\nSecond\n    No Operation\n",
        )
        .unwrap();
        let project = crate::discovery::discover(&path, true).unwrap();
        let mut app = App::new(project, Config::default(), true);
        key(&mut app, KeyCode::Char('a'));
        app.cursor = app
            .visible
            .iter()
            .position(|&i| app.nodes[i].label == "Second")
            .unwrap();
        key(&mut app, KeyCode::Char('t'));
        assert!(matches!(app.dialog, Some(Dialog::Confirm)));
        assert_eq!(app.preview.as_ref().unwrap().test_ids.len(), 1);
        // The target's scope is fixed; arrows cannot widen it to the selection.
        key(&mut app, KeyCode::Right);
        assert_eq!(app.preview.as_ref().unwrap().test_ids.len(), 1);
        assert_eq!(app.selected.len(), 2, "selection is untouched");
        key(&mut app, KeyCode::Esc);
        assert!(app.target.is_none());
        key(&mut app, KeyCode::Char('r'));
        assert_eq!(app.preview.as_ref().unwrap().test_ids.len(), 2);
    }

    #[test]
    fn results_rerun_the_highlighted_test_and_failures_keep_the_selection() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("suite.robot");
        std::fs::write(
            &path,
            "*** Test Cases ***\nFirst\n    No Operation\nSecond\n    Fail    no\n",
        )
        .unwrap();
        let project = crate::discovery::discover(&path, true).unwrap();
        let mut app = App::new(project, Config::default(), true);
        let suite = app.project.tests[0].suite_name.clone();
        app.results = ["First", "Second"]
            .into_iter()
            .zip([Status::Pass, Status::Fail])
            .map(|(name, status)| TestResult {
                name: name.into(),
                long_name: format!("{suite}.{name}"),
                source: None,
                line: None,
                status,
                message: String::new(),
            })
            .collect();
        app.associate_results();
        app.show_pane(Pane::Results);
        key(&mut app, KeyCode::Down);
        key(&mut app, KeyCode::Enter);
        let target = app.target.as_ref().unwrap();
        assert_eq!(target.label, "Second");
        assert_eq!(app.preview.as_ref().unwrap().test_ids.len(), 1);
        key(&mut app, KeyCode::Esc);
        key(&mut app, KeyCode::Char('F'));
        assert_eq!(app.target.as_ref().unwrap().label, "1 failed test");
        assert!(
            app.selected.is_empty(),
            "rerunning failures keeps the selection"
        );
    }

    #[test]
    fn console_progress_marks_live_status_and_running_test_then_flashes() {
        let mut app = app();
        app.project.suites[0].long_name = "Project.Suite".into();
        app.planned = app.project.tests.iter().map(|t| t.id.clone()).collect();
        app.active = true;
        for line in [
            "=".repeat(40).as_str(),
            "Project.Suite :: docs",
            "=".repeat(40).as_str(),
            "Test 0 :: something                 | PASS |",
            "-".repeat(40).as_str(),
        ] {
            app.append_output(false, line.into());
        }
        assert_eq!(app.live.get("id0"), Some(&Status::Pass));
        assert_eq!(app.status_of(0), Some(Status::Pass));
        assert_eq!(app.running_test(), Some(1));
        assert!(app.flash("id0").is_some());
        assert!(app.animating());
        // Final XML results replace provisional statuses.
        app.finish(
            Some(1),
            false,
            Duration::from_secs(1),
            Ok(RunResults {
                tests: vec![TestResult {
                    name: "Test 0".into(),
                    long_name: "Project.Suite.Test 0".into(),
                    source: None,
                    line: None,
                    status: Status::Fail,
                    message: "late failure".into(),
                }],
            }),
        );
        assert!(app.live.is_empty());
        assert_eq!(app.status_of(0), Some(Status::Fail));
        assert_eq!(
            app.flash("id0").map(|(status, _)| status),
            Some(Status::Fail)
        );
        assert_eq!(app.running_test(), None);
    }

    #[test]
    fn result_association_requires_a_unique_source_identity() {
        let mut app = app();
        app.project.tests[1].name = app.project.tests[0].name.clone();
        app.project.tests[1].path = PathBuf::from("/project/other/suite.robot");
        app.results = vec![TestResult {
            name: "Test 0".into(),
            long_name: "Project.Suite.Test 0".into(),
            source: None,
            line: None,
            status: Status::Fail,
            message: "failure".into(),
        }];
        app.associate_results();
        assert!(
            app.result_by_id.is_empty(),
            "ambiguous results cannot mark or rerun a source test"
        );
        app.results[0].source = Some(PathBuf::from("/project/other/suite.robot"));
        app.associate_results();
        assert_eq!(app.result_by_id.get("id1"), Some(&0));
        assert!(!app.result_by_id.contains_key("id0"));
    }

    #[test]
    fn output_is_bounded_and_cancel_requires_confirmation() {
        let mut app = app();
        for _ in 0..5100 {
            app.append_output(false, "line".into());
        }
        assert_eq!(app.logs.len(), 5000);
        app.active = true;
        assert!(matches!(
            app.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)),
            Action::None
        ));
        assert!(matches!(app.dialog, Some(Dialog::Cancel { quit: true })));
        assert!(matches!(
            app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            Action::Cancel
        ));
    }

    // Characterization tests: they pin the current behaviour before the
    // state moves into a UI-independent core. Each name starts `characterize_`.

    fn press(app: &mut App, code: KeyCode) -> Action {
        app.key(KeyEvent::new(code, KeyModifiers::NONE))
    }
    fn ctrl(app: &mut App, c: char) -> Action {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
    }
    fn write_files(root: &Path, files: &[(&str, &str)]) {
        for (relative, text) in files {
            let path = root.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
    }
    /// A discovered on-disk project, so plans resolve a real working directory.
    fn disk(files: &[(&str, &str)]) -> (tempfile::TempDir, App) {
        let directory = tempfile::tempdir().unwrap();
        write_files(directory.path(), files);
        let project = crate::discovery::discover(directory.path(), true).unwrap();
        (directory, App::new(project, Config::default(), true))
    }
    const THREE: &str = "*** Test Cases ***\nOne\n    No Operation\nTwo\n    No Operation\nThree\n    No Operation\n";
    fn row(app: &App, label: &str) -> Option<usize> {
        app.visible
            .iter()
            .position(|&i| app.nodes[i].label == label)
    }
    fn id_of(app: &App, name: &str) -> String {
        let test = app.project.tests.iter().find(|t| t.name == name).unwrap();
        test.id.clone()
    }
    fn names(app: &App, ids: &[String]) -> Vec<String> {
        let mut names: Vec<_> = ids
            .iter()
            .map(|id| {
                let test = app.project.tests.iter().find(|t| &t.id == id).unwrap();
                test.name.clone()
            })
            .collect();
        names.sort();
        names
    }
    fn preview_names(app: &App) -> Vec<String> {
        names(app, &app.preview.as_ref().expect("a preview").test_ids)
    }
    fn result(long_name: &str, status: Status) -> TestResult {
        TestResult {
            name: long_name.rsplit('.').next().unwrap().into(),
            long_name: long_name.into(),
            source: None,
            line: None,
            status,
            message: String::new(),
        }
    }
    fn results(tests: Vec<TestResult>) -> std::result::Result<RunResults, String> {
        Ok(RunResults { tests })
    }
    fn console(app: &mut App, stderr: bool, lines: &[&str]) {
        for line in lines {
            app.append_output(stderr, (*line).into());
        }
    }
    const SUITE_HEADER: [&str; 3] = [
        "========================================",
        "Project.Suite :: docs",
        "========================================",
    ];
    fn manual_plan(ids: &[&str]) -> ExecutionPlan {
        ExecutionPlan {
            root: PathBuf::from("/project"),
            program: "robot".into(),
            args: vec!["--outputdir".into(), "/out/run-1".into()],
            cwd: PathBuf::from("/project"),
            output_dir: PathBuf::from("/out/run-1"),
            test_ids: ids.iter().map(|id| (*id).into()).collect(),
            scope: Scope::Project,
            selected_suites: vec![],
            filter_expression: String::new(),
            expected_tests: vec![],
            source_stamps: vec![],
            selection_file: None,
        }
    }

    #[test]
    fn characterize_refresh_keeps_existing_selection_and_expansion_and_reassociates_results() {
        let (directory, mut app) = disk(&[
            (
                "a/one.robot",
                "*** Test Cases ***\nFirst\n    No Operation\nSecond\n    No Operation\n",
            ),
            (
                "b/two.robot",
                "*** Test Cases ***\nThird\n    No Operation\n",
            ),
        ]);
        key(&mut app, KeyCode::Char('a'));
        assert_eq!(app.selected.len(), 3);
        app.cursor = row(&app, "b/").unwrap();
        key(&mut app, KeyCode::Left);
        assert!(row(&app, "Third").is_none(), "b/ is collapsed");
        let expanded = app.expanded.clone();
        let first = id_of(&app, "First");
        let old_third = id_of(&app, "Third");
        let prefix = |app: &App, name: &str| {
            let test = app.project.tests.iter().find(|t| t.name == name).unwrap();
            format!("{}.{}", test.suite_name, test.name)
        };
        app.results = vec![
            result(&prefix(&app, "First"), Status::Fail),
            result(&prefix(&app, "Second"), Status::Pass),
            result(&prefix(&app, "Third"), Status::Pass),
            // A test that only exists after the refresh.
            result(
                &prefix(&app, "First").replace(".A.One.First", ".C.Three.Fourth"),
                Status::Skip,
            ),
        ];
        app.associate_results();
        assert_eq!(app.result_by_id.len(), 3);
        app.refreshing = true;
        // Remove Second, shift Third down a line (ids are line independent) and add c/.
        write_files(
            directory.path(),
            &[
                (
                    "a/one.robot",
                    "*** Test Cases ***\nFirst\n    No Operation\n",
                ),
                (
                    "b/two.robot",
                    "\n*** Test Cases ***\nThird\n    No Operation\n",
                ),
                (
                    "c/three.robot",
                    "*** Test Cases ***\nFourth\n    No Operation\n",
                ),
            ],
        );
        let project = crate::discovery::discover(directory.path(), true).unwrap();
        app.replace_project(project);
        let new_third = id_of(&app, "Third");
        assert_eq!(old_third, new_third, "ids do not embed the start line");
        assert_eq!(
            app.selected,
            HashSet::from([first.clone(), new_third.clone()]),
            "only ids that still exist stay selected"
        );
        assert_eq!(app.expanded, expanded, "expansion is kept as-is");
        let c = row(&app, "c/").expect("the new directory is visible");
        assert!(!app.expanded.contains(&app.nodes[app.visible[c]].key));
        assert!(
            row(&app, "Fourth").is_none(),
            "the new directory is collapsed"
        );
        assert!(row(&app, "Third").is_none(), "b/ stays collapsed");
        assert!(row(&app, "First").is_some());
        assert_eq!(app.results.len(), 4, "results are kept");
        assert_eq!(
            app.result_by_id,
            HashMap::from([(first, 0), (new_third, 2), (id_of(&app, "Fourth"), 3)]),
            "results re-associate against the new project"
        );
        assert!(!app.refreshing);
        assert!(
            app.notice.starts_with("Refreshed 3 tests in "),
            "{}",
            app.notice
        );
    }

    #[test]
    fn characterize_refresh_key_is_blocked_while_refreshing_or_active() {
        let mut app = self::app();
        assert!(matches!(
            press(&mut app, KeyCode::Char('R')),
            Action::Refresh
        ));
        assert!(app.refreshing);
        assert_eq!(app.notice, "Refreshing project…");
        app.notice = "unchanged".into();
        assert!(matches!(press(&mut app, KeyCode::Char('R')), Action::None));
        assert!(app.refreshing);
        assert_eq!(app.notice, "unchanged");
        app.refreshing = false;
        app.active = true;
        assert!(matches!(press(&mut app, KeyCode::Char('R')), Action::None));
        assert!(!app.refreshing);
        assert_eq!(app.notice, "unchanged");
        // Inspector focus does not change the shortcut.
        app.active = false;
        app.show_pane(Pane::Results);
        assert!(matches!(
            press(&mut app, KeyCode::Char('R')),
            Action::Refresh
        ));
    }

    #[test]
    fn characterize_finish_stores_the_outcome_and_chooses_one_of_four_notices() {
        let fail = || result("Project.Suite.Test 0", Status::Fail);
        let pass = || result("Project.Suite.Test 1", Status::Pass);
        let cases: [(bool, std::result::Result<RunResults, String>, &str); 5] = [
            (
                true,
                results(vec![pass()]),
                "Execution cancelled. Partial artifacts may be incomplete.",
            ),
            (
                true,
                Err("broken".into()),
                "Execution cancelled. Partial artifacts may be incomplete.",
            ),
            (
                false,
                Err("broken".into()),
                "Execution ended; result reconciliation failed. See execution output.",
            ),
            (
                false,
                results(vec![pass(), fail()]),
                "Run finished · 3 shows each failure · F reruns the failed tests",
            ),
            (
                false,
                results(vec![pass()]),
                "Run finished · 3 lists results and artifacts",
            ),
        ];
        for (cancelled, outcome, notice) in cases {
            let mut app = self::app();
            let error = outcome.as_ref().err().cloned();
            app.active = true;
            app.dialog = Some(Dialog::Cancel { quit: false });
            app.results = vec![pass(), pass(), pass()];
            app.result_error = Some("stale".into());
            app.live.insert("id2".into(), Status::Pass);
            app.result_cursor = 2;
            app.result_scroll = 4;
            app.finish(Some(3), cancelled, Duration::from_millis(1500), outcome);
            assert_eq!(app.notice, notice);
            assert!(!app.active);
            assert!(app.dialog.is_none(), "an open stop dialog is closed");
            assert!(app.live.is_empty());
            assert_eq!(app.elapsed, Duration::from_millis(1500));
            assert_eq!(app.exit_code, Some(3));
            assert_eq!(app.cancelled, cancelled);
            assert_eq!((app.result_cursor, app.result_scroll), (0, 0));
            assert!(app.finished_at.is_some());
            assert_eq!(app.result_error, error);
            if error.is_some() {
                assert!(app.results.is_empty(), "an error clears the results");
                assert!(app.result_by_id.is_empty());
            } else {
                assert_ne!(app.results.len(), 3, "results are replaced");
            }
        }
        // Only the stop dialog is closed; a review stays open.
        let mut app = self::app();
        app.active = true;
        app.dialog = Some(Dialog::Confirm);
        app.finish(None, false, Duration::ZERO, results(vec![]));
        assert!(matches!(app.dialog, Some(Dialog::Confirm)));
        assert_eq!(app.exit_code, None);
        assert_eq!(app.notice, "Run finished · 3 lists results and artifacts");
    }

    #[test]
    fn characterize_stop_dialog_and_quit_keys() {
        let mut app = self::app();
        // Not active: `c` does nothing, `q` and Ctrl+C quit at once.
        app.notice = "unchanged".into();
        assert!(matches!(press(&mut app, KeyCode::Char('c')), Action::None));
        assert!(app.dialog.is_none());
        assert_eq!(app.notice, "unchanged");
        assert!(matches!(press(&mut app, KeyCode::Char('q')), Action::Quit));
        assert!(matches!(ctrl(&mut app, 'c'), Action::Quit));
        // Ctrl+C quits from the filter popup too, where `q` only closes it.
        app.open_filters();
        assert!(matches!(ctrl(&mut app, 'c'), Action::Quit));
        assert!(matches!(press(&mut app, KeyCode::Char('q')), Action::None));
        assert_eq!(app.view, View::Explorer);
        // In help, `q` closes help instead of quitting.
        key(&mut app, KeyCode::Char('?'));
        assert!(matches!(press(&mut app, KeyCode::Char('q')), Action::None));
        assert_eq!(app.view, View::Explorer);
        // A text field swallows Ctrl+C.
        key(&mut app, KeyCode::Char('/'));
        assert!(matches!(ctrl(&mut app, 'c'), Action::None));
        assert_eq!(app.input, Some(Field::Search));
        key(&mut app, KeyCode::Esc);

        app.active = true;
        for dismiss in [KeyCode::Char('n'), KeyCode::Esc] {
            assert!(matches!(press(&mut app, KeyCode::Char('c')), Action::None));
            assert!(matches!(app.dialog, Some(Dialog::Cancel { quit: false })));
            assert!(matches!(press(&mut app, dismiss), Action::None));
            assert!(app.dialog.is_none());
            assert!(app.active);
        }
        for confirm in [KeyCode::Char('y'), KeyCode::Enter] {
            app.quit_after_cancel = true;
            key(&mut app, KeyCode::Char('c'));
            assert!(matches!(press(&mut app, confirm), Action::Cancel));
            assert!(app.dialog.is_none());
            assert!(!app.quit_after_cancel);
            assert_eq!(app.notice, "Cancellation requested");
            assert!(app.active, "the run stays active until it finishes");
        }
        // Other keys are ignored while the dialog is open.
        key(&mut app, KeyCode::Char('c'));
        assert!(matches!(press(&mut app, KeyCode::Char('q')), Action::None));
        assert!(matches!(app.dialog, Some(Dialog::Cancel { quit: false })));
        key(&mut app, KeyCode::Esc);
        assert!(matches!(ctrl(&mut app, 'c'), Action::None));
        assert!(matches!(app.dialog, Some(Dialog::Cancel { quit: true })));
        assert!(matches!(
            press(&mut app, KeyCode::Char('y')),
            Action::Cancel
        ));
        assert!(app.quit_after_cancel);
        assert_eq!(
            app.notice,
            "Cancelling execution; quit after the process has stopped"
        );
    }

    #[test]
    fn characterize_review_reports_filter_and_plan_errors_but_still_opens() {
        let mut app = self::app();
        app.filter.expression = "smoke AND".into();
        app.refresh_filter();
        key(&mut app, KeyCode::Char('r'));
        assert!(matches!(app.dialog, Some(Dialog::Confirm)));
        assert!(app.preview.is_none());
        assert!(
            app.notice
                .starts_with("Fix the filter expression before execution:"),
            "{}",
            app.notice
        );
        // Enter without a preview does nothing.
        assert!(matches!(press(&mut app, KeyCode::Enter), Action::None));
        assert!(matches!(app.dialog, Some(Dialog::Confirm)));
        key(&mut app, KeyCode::Esc);
        assert!(app.dialog.is_none());

        let mut app = self::app();
        assert_eq!(app.scope, Scope::SelectedMatching);
        key(&mut app, KeyCode::Char('r'));
        assert!(matches!(app.dialog, Some(Dialog::Confirm)));
        assert!(app.preview.is_none());
        assert_eq!(
            app.notice,
            "Execution scope contains zero tests. No process was started"
        );
        // `q` closes the review rather than quitting.
        assert!(matches!(press(&mut app, KeyCode::Char('q')), Action::None));
        assert!(app.dialog.is_none());
    }

    #[test]
    fn characterize_review_scope_cycles_and_updates_the_preview() {
        let (_directory, mut app) = disk(&[("suite.robot", THREE)]);
        for name in ["One", "Two"] {
            app.cursor = row(&app, name).unwrap();
            key(&mut app, KeyCode::Char(' '));
        }
        app.filter.search = "t".into();
        app.refresh_filter();
        key(&mut app, KeyCode::Char('r'));
        assert_eq!(app.scope, Scope::SelectedMatching);
        assert_eq!(preview_names(&app), ["Two"]);
        assert_eq!(app.notice, "Review 1 test before starting");
        let forward = [
            (KeyCode::Right, Scope::Selected, &["One", "Two"][..]),
            (KeyCode::Char('l'), Scope::Matching, &["Three", "Two"][..]),
            (KeyCode::Tab, Scope::Project, &["One", "Three", "Two"][..]),
            (KeyCode::Char('s'), Scope::SelectedMatching, &["Two"][..]),
            (KeyCode::Left, Scope::Project, &["One", "Three", "Two"][..]),
            (KeyCode::Char('h'), Scope::Matching, &["Three", "Two"][..]),
        ];
        for (code, scope, expected) in forward {
            app.dialog_scroll = 5;
            key(&mut app, code);
            assert_eq!(app.scope, scope, "{code:?}");
            assert_eq!(preview_names(&app), expected, "{code:?}");
            assert_eq!(app.dialog_scroll, 0);
        }
        assert_eq!(app.notice, "Review 2 tests before starting");
        // The scope chosen in the review stays after the review closes.
        key(&mut app, KeyCode::Esc);
        assert_eq!(app.scope, Scope::Matching);
        assert!(app.preview.is_none());
    }

    #[test]
    fn characterize_review_while_active_and_start_clears_review_state() {
        let (_directory, mut app) = disk(&[("suite.robot", THREE)]);
        app.active = true;
        key(&mut app, KeyCode::Char('r'));
        assert_eq!(app.notice, "An execution is already active");
        assert_eq!(app.pane, Pane::Execution);
        assert!(app.inspector_focus);
        assert!(app.dialog.is_none());
        assert!(app.preview.is_none());
        app.active = false;
        key(&mut app, KeyCode::Tab);
        app.cursor = row(&app, "Two").unwrap();
        key(&mut app, KeyCode::Char('t'));
        assert!(app.target.is_some());
        let Action::Start(plan) = press(&mut app, KeyCode::Enter) else {
            panic!("the review did not start")
        };
        assert_eq!(names(&app, &plan.test_ids), ["Two"]);
        assert_eq!(plan.scope, Scope::Selected, "a target runs as a selection");
        assert!(app.dialog.is_none());
        assert!(app.target.is_none());
        assert!(app.preview.is_none());
        assert!(!app.active, "only start_state marks the run active");
        assert!(app.selected.is_empty());
    }

    #[test]
    fn characterize_rerun_from_the_output_pane_uses_a_fresh_copy_of_the_last_plan() {
        let (_directory, mut app) = disk(&[("suite.robot", THREE)]);
        app.show_pane(Pane::Execution);
        app.notice = "unchanged".into();
        key(&mut app, KeyCode::Char('r'));
        assert_eq!(app.notice, "No previous execution to rerun");
        assert!(app.dialog.is_none());
        key(&mut app, KeyCode::Tab);
        key(&mut app, KeyCode::Char('a'));
        key(&mut app, KeyCode::Char('r'));
        let Action::Start(plan) = press(&mut app, KeyCode::Enter) else {
            panic!("the review did not start")
        };
        let last = (*plan).clone();
        app.start_state(*plan);
        assert!(app.inspector_focus && app.pane == Pane::Execution);
        key(&mut app, KeyCode::Char('r'));
        assert_eq!(app.notice, "An execution is already active");
        assert!(app.dialog.is_none());
        app.finish(Some(0), false, Duration::ZERO, results(vec![]));
        app.scope = Scope::Project;
        app.dialog_scroll = 3;
        let notice = app.notice.clone();
        key(&mut app, KeyCode::Char('r'));
        assert!(matches!(app.dialog, Some(Dialog::Confirm)));
        let preview = app.preview.as_ref().unwrap();
        assert_ne!(preview.output_dir, last.output_dir);
        assert_eq!(preview.output_dir.parent(), last.output_dir.parent());
        assert_eq!(preview.test_ids, last.test_ids);
        assert_eq!(app.scope, last.scope);
        assert_eq!(app.scope, Scope::SelectedMatching);
        assert_eq!(app.dialog_scroll, 0);
        assert_eq!(app.notice, notice, "the rerun review keeps the notice");
        assert!(app.target.is_none());
        let Action::Start(next) = press(&mut app, KeyCode::Enter) else {
            panic!("the rerun did not start")
        };
        assert_eq!(next.test_ids, last.test_ids);
    }

    #[test]
    fn characterize_rerun_failed_and_run_this_guards() {
        let mut app = self::app();
        app.notice = "unchanged".into();
        key(&mut app, KeyCode::Char('F'));
        assert_eq!(app.notice, "No uniquely associated failed tests to rerun");
        // One failure is associated, another is not: nothing reruns.
        app.results = vec![
            result("Project.Suite.Test 0", Status::Fail),
            result("Project.Suite.Missing", Status::Fail),
        ];
        app.associate_results();
        assert_eq!(app.result_by_id.len(), 1);
        app.notice = "unchanged".into();
        key(&mut app, KeyCode::Char('F'));
        assert_eq!(app.notice, "No uniquely associated failed tests to rerun");
        assert!(app.dialog.is_none() && app.target.is_none());
        app.active = true;
        key(&mut app, KeyCode::Char('F'));
        assert_eq!(app.notice, "Wait for the active execution to finish");
        assert!(app.dialog.is_none());
        key(&mut app, KeyCode::Char('t'));
        assert_eq!(app.notice, "Wait for the active execution to finish");
        assert!(app.dialog.is_none());
        app.active = false;
        // Results pane: an unassociated or missing result cannot rerun.
        app.show_pane(Pane::Results);
        app.result_cursor = 1;
        key(&mut app, KeyCode::Char('t'));
        assert_eq!(
            app.notice,
            "Missing is not uniquely associated with a source test"
        );
        app.results.clear();
        app.result_by_id.clear();
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.notice, "No result to rerun");
        key(&mut app, KeyCode::Char('t'));
        assert_eq!(app.notice, "No result to rerun");
        assert!(app.dialog.is_none());
    }

    #[test]
    fn characterize_run_this_targets_every_test_of_the_node_regardless_of_filters() {
        let (_directory, mut app) = disk(&[("suite.robot", THREE)]);
        app.filter.search = "t".into();
        app.refresh_filter();
        assert_eq!(app.matching.len(), 2);
        let suite = app.project.suites[0].name.clone();
        app.cursor = row(&app, &suite).unwrap();
        key(&mut app, KeyCode::Char('t'));
        let target = app.target.as_ref().unwrap();
        assert_eq!(target.label, suite);
        assert_eq!(target.ids.len(), 3, "hidden tests of the node are included");
        assert_eq!(preview_names(&app), ["One", "Three", "Two"]);
        key(&mut app, KeyCode::Esc);
        // A filter that hides every row leaves no node to run.
        app.filter.search = "nothing matches".into();
        app.refresh_filter();
        assert!(app.visible.is_empty());
        app.notice = "unchanged".into();
        key(&mut app, KeyCode::Char('t'));
        assert!(app.dialog.is_none() && app.target.is_none());
        assert_eq!(app.notice, "unchanged");
        // Directory labels drop their trailing slash.
        let mut app = self::app();
        app.cursor = 0;
        key(&mut app, KeyCode::Char('t'));
        assert_eq!(app.target.as_ref().unwrap().label, "sub");
        assert_eq!(app.target.as_ref().unwrap().ids.len(), 3);
    }

    fn tagged() -> App {
        let mut app = self::app();
        for tag in ["a\"b\\c", "regression", "smoke", "two words"] {
            app.project.tags.insert(tag.into(), vec![]);
        }
        app.open_filters();
        app
    }
    #[test]
    fn characterize_filter_view_builds_tag_expressions() {
        let mut app = tagged();
        let space = |app: &mut App| key(app, KeyCode::Char(' '));
        space(&mut app);
        assert_eq!(app.filter.expression, r#""a\"b\\c""#);
        key(&mut app, KeyCode::Char('&'));
        assert_eq!(app.filter.expression, r#""a\"b\\c" AND"#);
        key(&mut app, KeyCode::Char('j'));
        space(&mut app);
        assert_eq!(app.filter.expression, r#""a\"b\\c" AND "regression""#);
        key(&mut app, KeyCode::Char('|'));
        key(&mut app, KeyCode::Char('!'));
        key(&mut app, KeyCode::Char('j'));
        space(&mut app);
        let built = r#""a\"b\\c" AND "regression" OR NOT "smoke""#;
        assert_eq!(app.filter.expression, built);
        assert!(app.filter_error.is_none());
        space(&mut app);
        assert_eq!(app.filter.expression, format!(r#"{built} AND "smoke""#));
        key(&mut app, KeyCode::Backspace);
        assert_eq!(app.filter.expression, format!("{built} AND"));
        key(&mut app, KeyCode::Backspace);
        assert_eq!(app.filter.expression, built);
        key(&mut app, KeyCode::Backspace);
        key(&mut app, KeyCode::Backspace);
        assert_eq!(app.filter.expression, r#""a\"b\\c" AND "regression" OR"#);
        assert!(app.filter_error.is_some());
        key(&mut app, KeyCode::Char('('));
        space(&mut app);
        key(&mut app, KeyCode::Char(')'));
        assert_eq!(
            app.filter.expression,
            r#""a\"b\\c" AND "regression" OR ( "smoke" )"#
        );
        assert!(app.filter_error.is_none());

        // Operators on an empty expression have no leading space.
        app.filter.expression.clear();
        key(&mut app, KeyCode::Char('('));
        assert_eq!(app.filter.expression, "(");
        space(&mut app);
        assert_eq!(app.filter.expression, r#"( "smoke""#);
        // Backspace removes the last space-separated word, even inside quotes.
        key(&mut app, KeyCode::Char('j'));
        space(&mut app);
        assert_eq!(app.filter.expression, r#"( "smoke" AND "two words""#);
        key(&mut app, KeyCode::Backspace);
        assert_eq!(app.filter.expression, r#"( "smoke" AND "two"#);
        assert!(app.filter_error.is_some());
        key(&mut app, KeyCode::Backspace);
        key(&mut app, KeyCode::Backspace);
        key(&mut app, KeyCode::Backspace);
        assert_eq!(app.filter.expression, "(");
        key(&mut app, KeyCode::Backspace);
        assert_eq!(app.filter.expression, "");
        key(&mut app, KeyCode::Backspace);
        assert_eq!(app.filter.expression, "");

        // The operator check is a case-sensitive suffix test on the raw text.
        app.tag_cursor = 2;
        app.filter.expression = "BRAND".into();
        space(&mut app);
        assert_eq!(app.filter.expression, r#"BRAND "smoke""#);
        assert!(app.filter_error.is_some());
        app.filter.expression = "smoke and".into();
        space(&mut app);
        assert_eq!(app.filter.expression, r#"smoke and AND "smoke""#);
        assert!(app.filter_error.is_some());
        // A cursor past the last tag adds nothing.
        app.tag_cursor = 99;
        app.filter.expression = "smoke".into();
        space(&mut app);
        assert_eq!(app.filter.expression, "smoke");
    }

    #[test]
    fn characterize_filter_view_fields_reset_and_clear() {
        let mut app = tagged();
        for (code, field) in [
            (KeyCode::Tab, Some(Field::Search)),
            (KeyCode::Tab, Some(Field::Suite)),
            (KeyCode::Tab, Some(Field::Directory)),
            (KeyCode::Tab, Some(Field::Expression)),
            (KeyCode::Tab, None),
            (KeyCode::BackTab, Some(Field::Search)),
        ] {
            key(&mut app, code);
            assert_eq!(app.input, field, "{code:?}");
        }
        // BackTab inside a field is ignored.
        key(&mut app, KeyCode::BackTab);
        assert_eq!(app.input, Some(Field::Search));
        key(&mut app, KeyCode::Esc);
        for (open, field, text) in [
            ('/', Field::Search, "te"),
            ('s', Field::Suite, "su"),
            ('d', Field::Directory, "sub"),
            ('e', Field::Expression, "x"),
        ] {
            key(&mut app, KeyCode::Char(open));
            assert_eq!(app.input, Some(field));
            for c in text.chars() {
                key(&mut app, KeyCode::Char(c));
            }
            key(&mut app, KeyCode::Enter);
            assert_eq!(app.input, None);
            assert_eq!(app.view, View::Filters);
        }
        assert_eq!(
            (
                app.filter.search.as_str(),
                app.filter.suite.as_str(),
                app.filter.directory.as_str(),
                app.filter.expression.as_str()
            ),
            ("te", "su", "sub", "x")
        );
        // Ctrl+U clears only the focused field.
        key(&mut app, KeyCode::Char('s'));
        assert!(matches!(ctrl(&mut app, 'u'), Action::None));
        assert_eq!(app.filter.suite, "");
        assert_eq!(app.filter.search, "te");
        assert_eq!(app.filter.expression, "x");
        // Backspace inside a field removes one character.
        key(&mut app, KeyCode::Esc);
        key(&mut app, KeyCode::Char('d'));
        key(&mut app, KeyCode::Backspace);
        assert_eq!(app.filter.directory, "su");
        key(&mut app, KeyCode::Esc);
        // `u` outside a field resets all four fields.
        key(&mut app, KeyCode::Char('u'));
        assert_eq!(
            (
                app.filter.search.as_str(),
                app.filter.suite.as_str(),
                app.filter.directory.as_str(),
                app.filter.expression.as_str()
            ),
            ("", "", "", "")
        );
        assert!(app.filter_error.is_none());
        assert_eq!(app.matching.len(), 3);
        assert_eq!(app.view, View::Filters);
    }

    #[test]
    fn characterize_output_is_sanitized_truncated_and_bounded() {
        let mut app = self::app();
        app.append_output(false, "a\u{1b}[31mb\tc\r\u{7}\u{85}d".into());
        assert_eq!(app.logs.back().unwrap(), &(false, "a[31mb\tcd".to_owned()));
        app.append_output(true, "é".repeat(5000));
        let (stderr, line) = app.logs.back().unwrap();
        assert!(*stderr);
        assert_eq!(line.chars().count(), 4096);
        app.logs.clear();
        for i in 0..5003 {
            app.append_output(false, format!("line {i}"));
        }
        assert_eq!(app.logs.len(), 5000);
        assert_eq!(app.logs.front().unwrap().1, "line 3");
        assert_eq!(app.logs.back().unwrap().1, "line 5002");
    }

    #[test]
    fn characterize_only_active_stdout_feeds_live_status() {
        let status_line = "Test 0 :: something                 | PASS |";
        let mut app = self::app();
        app.planned = app.project.tests.iter().map(|t| t.id.clone()).collect();
        app.active = true;
        console(&mut app, true, &SUITE_HEADER);
        console(&mut app, true, &[status_line]);
        assert!(app.live.is_empty(), "stderr never reports progress");
        assert_eq!(app.running_test(), None, "stderr opens no suite");
        assert_eq!(app.logs.len(), 4);
        assert!(app.logs.iter().all(|(stderr, _)| *stderr));

        let mut app = self::app();
        app.planned = app.project.tests.iter().map(|t| t.id.clone()).collect();
        console(&mut app, false, &SUITE_HEADER);
        console(&mut app, false, &[status_line]);
        assert!(app.live.is_empty(), "inactive output reports no progress");
        assert!(app.flashes.is_empty());
        // The tracker saw nothing while inactive, so a later status line has no suite.
        app.active = true;
        console(&mut app, false, &[status_line]);
        assert!(app.live.is_empty());
        console(&mut app, false, &SUITE_HEADER);
        console(&mut app, false, &[status_line]);
        assert_eq!(app.live.get("id0"), Some(&Status::Pass));
        // Unplanned tests are never marked.
        app.planned.remove("id1");
        console(
            &mut app,
            false,
            &["Test 1                              | FAIL |"],
        );
        assert!(!app.live.contains_key("id1"));
    }

    #[test]
    fn characterize_progress_status_selection_scope_and_running_test() {
        let mut app = self::app();
        app.planned = ["id0", "id1", "id2"].map(String::from).into();
        app.active = true;
        app.live.insert("id0".into(), Status::Pass);
        app.live.insert("id1".into(), Status::Fail);
        app.results = vec![result("Project.Suite.Test 2", Status::Skip)];
        assert_eq!(app.progress(), (1, 1, 0, 3), "active counts live statuses");
        app.active = false;
        assert_eq!(app.progress(), (0, 0, 1, 1), "finished counts results");
        app.results
            .push(result("Project.Suite.Test 0", Status::Pass));
        assert_eq!(app.progress(), (1, 0, 1, 2));
        app.results.clear();
        assert_eq!(app.progress(), (0, 0, 0, 3), "no results: planned count");

        app.results = vec![result("Project.Suite.Test 0", Status::Fail)];
        app.associate_results();
        assert_eq!(app.status_of(0), Some(Status::Fail), "final result wins");
        assert_eq!(
            app.status_of(1),
            Some(Status::Fail),
            "live status otherwise"
        );
        assert_eq!(app.status_of(2), None);

        for (scope, selected, expected) in [
            (Scope::SelectedMatching, false, false),
            (Scope::SelectedMatching, true, true),
            (Scope::Selected, false, false),
            (Scope::Selected, true, true),
            (Scope::Matching, false, false),
            (Scope::Matching, true, false),
            (Scope::Project, false, false),
            (Scope::Project, true, false),
        ] {
            app.scope = scope;
            app.selected.clear();
            if selected {
                app.selected.insert("id0".into());
            }
            assert_eq!(app.selection_scoped(), expected, "{scope:?} {selected}");
        }

        let mut app = self::app();
        app.planned = ["id0", "id1"].map(String::from).into();
        assert_eq!(app.running_test(), None);
        app.active = true;
        assert_eq!(app.running_test(), None, "no suite seen yet");
        console(&mut app, false, &SUITE_HEADER);
        assert_eq!(app.running_test(), Some(0));
        app.active = false;
        assert_eq!(app.running_test(), None, "never while inactive");
        app.active = true;
        console(
            &mut app,
            false,
            &["Test 0                              | PASS |"],
        );
        console(
            &mut app,
            false,
            &["Test 1                              | PASS |"],
        );
        assert_eq!(app.running_test(), None, "every planned test reported");
    }

    #[test]
    fn characterize_ambiguous_console_names_mark_nothing() {
        let mut app = self::app();
        app.project.tests[1].name = "Test 0".into();
        app.planned = app.project.tests.iter().map(|t| t.id.clone()).collect();
        app.active = true;
        console(&mut app, false, &SUITE_HEADER);
        console(
            &mut app,
            false,
            &["Test 0                              | PASS |"],
        );
        assert!(app.live.is_empty());
        assert!(app.flashes.is_empty());
        assert_eq!(app.running_test(), Some(0));
        // With only one of them planned the name is unique again.
        let mut app = self::app();
        app.project.tests[1].name = "Test 0".into();
        app.planned = ["id1"].map(String::from).into();
        app.active = true;
        console(&mut app, false, &SUITE_HEADER);
        console(
            &mut app,
            false,
            &["Test 0                              | PASS |"],
        );
        assert_eq!(app.live, HashMap::from([("id1".into(), Status::Pass)]));
    }

    #[test]
    fn characterize_start_state_resets_the_previous_run() {
        let mut app = self::app();
        app.selected.insert("id1".into());
        app.scope = Scope::Matching;
        app.results = vec![result("Project.Suite.Test 0", Status::Fail)];
        app.associate_results();
        app.result_error = Some("old".into());
        app.result_cursor = 1;
        app.result_scroll = 2;
        app.logs.push_back((false, "old".into()));
        app.log_scroll = 3;
        app.follow_output = false;
        app.live.insert("id0".into(), Status::Pass);
        app.flashes
            .insert("id0".into(), (Status::Pass, Instant::now()));
        app.exit_code = Some(1);
        app.cancelled = true;
        app.quit_after_cancel = true;
        app.elapsed = Duration::from_secs(9);
        app.target = Some(RunTarget {
            label: "old".into(),
            ids: HashSet::new(),
        });
        app.finished_at = Some(Instant::now());
        app.dialog = Some(Dialog::Confirm);
        app.view = View::Help;
        app.pane = Pane::Results;
        app.inspector_focus = false;
        app.start_state(manual_plan(&["id0", "id2"]));
        assert!(app.results.is_empty() && app.result_by_id.is_empty());
        assert_eq!(app.result_error, None);
        assert_eq!((app.result_cursor, app.result_scroll), (0, 0));
        assert!(app.logs.is_empty());
        assert_eq!(app.log_scroll, 0);
        assert!(app.follow_output);
        assert!(app.live.is_empty() && app.flashes.is_empty());
        assert_eq!(app.exit_code, None);
        assert!(!app.cancelled && !app.quit_after_cancel);
        assert!(app.target.is_none() && app.finished_at.is_none());
        assert_eq!(app.elapsed, Duration::ZERO);
        assert!(app.started.is_some());
        assert_eq!(app.planned, ["id0", "id2"].map(String::from).into());
        assert!(app.active);
        assert_eq!(
            app.last_plan.as_ref().unwrap().output_dir,
            PathBuf::from("/out/run-1")
        );
        assert_eq!(app.view, View::Explorer);
        assert_eq!(app.pane, Pane::Execution);
        assert!(app.inspector_focus);
        assert!(app.dialog.is_none());
        assert_eq!(
            app.notice,
            "Running · live output; test counts will be reconciled from output.xml"
        );
        // The selection and browsing scope are not touched.
        assert_eq!(app.selected, HashSet::from(["id1".to_owned()]));
        assert_eq!(app.scope, Scope::Matching);
        assert_eq!(app.progress(), (0, 0, 0, 2));
    }

    #[test]
    fn characterize_tree_navigation_expansion_and_selection() {
        let mut app = self::families();
        // Rows: T01, three tests, T02, two tests.
        app.cursor = 2;
        key(&mut app, KeyCode::Char('h'));
        assert_eq!(app.cursor, 0, "h on a test moves to its parent");
        key(&mut app, KeyCode::Left);
        assert_eq!(app.visible.len(), 4, "Left collapses an expanded group");
        assert_eq!(app.cursor, 0);
        key(&mut app, KeyCode::Left);
        assert_eq!(app.cursor, 0, "a collapsed root has no parent row");
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.visible.len(), 7, "Enter expands a group");
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.visible.len(), 4, "Enter collapses it again");
        key(&mut app, KeyCode::Char('l'));
        assert_eq!(app.visible.len(), 7);
        key(&mut app, KeyCode::Char('G'));
        assert_eq!(app.cursor, 6);
        key(&mut app, KeyCode::Char('g'));
        assert_eq!(app.cursor, 0);
        key(&mut app, KeyCode::End);
        assert_eq!(app.cursor, 6);
        key(&mut app, KeyCode::Home);
        assert_eq!(app.cursor, 0);
        app.cursor = 1;
        app.show_pane(Pane::Execution);
        key(&mut app, KeyCode::Esc);
        assert!(!app.inspector_focus);
        key(&mut app, KeyCode::Enter);
        assert_eq!(
            app.pane,
            Pane::Inspector,
            "Enter on a test shows its source"
        );
        assert!(app.inspector_focus);
        assert_eq!(app.visible.len(), 7);
        key(&mut app, KeyCode::Esc);
        key(&mut app, KeyCode::Char(' '));
        assert_eq!(app.notice, "1 selected · 1 selected matching filters");

        let mut app = self::app();
        app.filter.search = "0".into();
        app.refresh_filter();
        key(&mut app, KeyCode::Char('a'));
        assert_eq!(app.selected, HashSet::from(["id0".to_owned()]));
        key(&mut app, KeyCode::Char('u'));
        assert!(app.selected.is_empty());
        // Space on a group selects its hidden, non-matching tests as well.
        app.cursor = 0;
        key(&mut app, KeyCode::Char(' '));
        assert_eq!(app.selected.len(), 3);
        assert_eq!(app.notice, "3 selected · 1 selected matching filters");
        key(&mut app, KeyCode::Char(' '));
        assert!(app.selected.is_empty());
        assert_eq!(app.notice, "0 selected · 0 selected matching filters");
    }

    #[test]
    fn characterize_initial_filter_narrows_the_tree_and_invalid_keeps_matches() {
        let mut app = self::app();
        app.project.tests[1].tags = vec!["smoke".into()];
        app.project.tests[2].tags = vec!["smoke".into()];
        assert_eq!(app.visible.len(), 5);
        app.filter = Filter {
            search: "test".into(),
            expression: "smoke".into(),
            ..Filter::default()
        };
        app.refresh_filter();
        assert_eq!(app.matching, [1, 2]);
        assert_eq!(app.filter_error, None);
        assert_eq!(app.visible.len(), 4);
        app.filter.search = "2".into();
        app.refresh_filter();
        assert_eq!(app.matching, [2]);
        let visible = app.visible.clone();
        app.filter.expression = "smoke AND".into();
        app.refresh_filter();
        assert!(app.filter_error.is_some());
        assert_eq!(app.matching, [2], "the last valid matches are kept");
        assert_eq!(app.visible, visible);
        assert_eq!(app.filter.expression, "smoke AND");
        // The stale compiled filter still drives planning-related counts.
        assert_eq!(app.compiled.expression_source(), "smoke");
    }
}
