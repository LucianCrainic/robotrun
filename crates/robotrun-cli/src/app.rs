//! Front-end state and key handling. Keys resolve through the keymap table
//! (`ui/keymap.rs`) to actions; actions become `Command`s for the core
//! `Session`; everything kept here is view state (ADR 0001 §4).
use crate::config::{Notify, TuiConfig};
use crate::ui::{
    chrome,
    keymap::{self, Action, Context},
    mouse::Regions,
    osc,
};
use crossterm::event::{KeyEvent, KeyEventKind};
use robotrun_core::{
    config::Config,
    environments::{ActiveEnvironment, Probe},
    execution::{
        PlanKind,
        results::{Status, plain_message},
    },
    filter::Filter,
    model::{Project, Test},
    overrides::OverrideScope,
    protocol::{Command, CoreEvent, Effect, FilterField, Notice, RunOutcome},
    session::{Restore, Session},
    tree::{Node, NodeKind},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

pub mod history;
pub mod layout;
pub mod monitor;
mod mouse;
pub mod overrides;
pub mod picker;

pub use history::{HistoryFocus, HistoryView, Opener};
pub use layout::LayoutView;
pub use monitor::MonitorView;
pub use overrides::OverridesView;
pub use picker::PickerView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Explorer,
    Filters,
    Help,
    /// Monitor mode (`M`): the run as a full-screen dashboard.
    Monitor,
}
/// The detail pane's tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Source,
    Output,
    History,
}
impl Pane {
    pub const ALL: [Pane; 3] = [Pane::Source, Pane::Output, Pane::History];
    pub fn label(self) -> &'static str {
        match self {
            Pane::Source => "Source",
            Pane::Output => "Output",
            Pane::History => "History",
        }
    }
    pub fn key(self) -> char {
        match self {
            Pane::Source => '1',
            Pane::Output => '2',
            Pane::History => '3',
        }
    }
}

/// How long a status change stays highlighted in the explorer.
pub const FLASH: Duration = Duration::from_millis(1400);
/// How long an info toast stays; error toasts stay until the next key.
pub const TOAST: Duration = Duration::from_secs(4);
/// Rows `PageUp`/`PageDown` move the tree cursor.
pub const TREE_PAGE: isize = 15;
/// Lines `PageUp`/`PageDown` scroll the source, output and help.
pub const PAGE: usize = 12;
/// How long the delete confirmation ignores keys after it is first drawn, so
/// keys typed ahead (or pasted where bracketed paste is missing) cannot
/// answer it, however long that frame took.
pub const DELETE_PAUSE: Duration = Duration::from_millis(150);

/// A transient notice in the footer's right side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub text: String,
    /// Red and sticky until the next key.
    pub error: bool,
    pub at: Instant,
}

/// The clock the view reads. Frozen in snapshots so frames are reproducible.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    pub instant: Option<Instant>,
    pub wall: Option<SystemTime>,
}
impl Clock {
    pub fn now(&self) -> Instant {
        self.instant.unwrap_or_else(Instant::now)
    }
    pub fn wall(&self) -> SystemTime {
        self.wall.unwrap_or_else(SystemTime::now)
    }
}

/// Where the workspace was when the filter popup opened; Esc returns there.
#[derive(Clone, Copy, Debug)]
struct ViewSnapshot {
    cursor: usize,
    tree_offset: usize,
    source_scroll: usize,
}

pub struct App {
    pub session: Session,
    /// The effective `[tui]` configuration.
    pub tui: TuiConfig,
    pub view: View,
    pub pane: Pane,
    /// The detail pane has the keys (else the explorer).
    pub detail_focus: bool,
    pub cursor: usize,
    pub tree_offset: usize,
    pub source_scroll: usize,
    pub help_scroll: usize,
    /// Lines above the newest output line (0 = the end).
    pub log_scroll: usize,
    pub follow_output: bool,
    pub input: Option<FilterField>,
    pub tag_cursor: usize,
    pub dialog_scroll: usize,
    pub history: HistoryView,
    /// `Some` while the environment picker is open.
    pub picker: Option<PickerView>,
    /// `Some` while the run environment editor is open (`E`).
    pub overrides: Option<OverridesView>,
    /// `Some(cursor)` while the list of runs in progress is open (`a` in History).
    pub attach: Option<usize>,
    pub layout: LayoutView,
    /// What monitor mode records of the active run.
    pub monitor: MonitorView,
    /// Where closing the help returns: the workspace or the monitor.
    pub help_back: View,
    /// The text of the latest notice (a review that cannot run explains itself with it).
    pub notice: String,
    pub toast: Option<Toast>,
    /// Recent status changes, rendered as a fading highlight.
    pub flashes: HashMap<String, (Status, Instant)>,
    pub finished_at: Option<Instant>,
    /// The tree cursor follows the running test until the user moves it.
    pub follow_running: bool,
    pub clock: Clock,
    pub opener: Opener,
    /// Collapsed to `~` in displayed paths.
    pub home: Option<PathBuf>,
    /// Where the last frame drew what a click can hit (`tui.mouse`).
    pub regions: Regions,
    /// Escape sequences (clipboard, notification) the event loop writes
    /// after the next frame.
    pub escapes: Vec<String>,
    filter_view: Option<ViewSnapshot>,
    /// When (`clock`) the delete confirmation opened, then when it was first
    /// drawn (`drawn`): keys before `DELETE_PAUSE` after it are ignored.
    delete_opened: Option<Instant>,
    /// The delete confirmation has been drawn since it opened.
    delete_shown: bool,
    /// The first-run environment prompt waits for the text field in edit.
    prompt_deferred: bool,
}

impl App {
    pub fn new(session: Session) -> Self {
        Self::with_config(session, TuiConfig::default())
    }
    pub fn with_config(session: Session, tui: TuiConfig) -> Self {
        let mut app = Self {
            layout: LayoutView::new(&tui),
            monitor: MonitorView::default(),
            help_back: View::Explorer,
            tui,
            session,
            view: View::Explorer,
            pane: Pane::Source,
            detail_focus: false,
            cursor: 0,
            tree_offset: 0,
            source_scroll: 0,
            help_scroll: 0,
            log_scroll: 0,
            follow_output: true,
            input: None,
            tag_cursor: 0,
            dialog_scroll: 0,
            history: HistoryView::default(),
            picker: None,
            overrides: None,
            attach: None,
            notice: "Select tests with Space · r reviews a run · ? shows help".into(),
            toast: None,
            flashes: HashMap::new(),
            finished_at: None,
            follow_running: false,
            clock: Clock::default(),
            opener: Opener::System,
            home: std::env::var_os("HOME").map(PathBuf::from),
            regions: Regions::default(),
            escapes: vec![],
            filter_view: None,
            delete_opened: None,
            delete_shown: false,
            prompt_deferred: false,
        };
        // The explorer's order (`[tui] sort`…); the default keeps the session's.
        let sort = app.tui.tree_sort();
        app.session.apply(
            robotrun_core::protocol::Command::SetTreeSort(sort),
            Instant::now(),
        );
        app.init_layout();
        app
    }

    pub fn current_node(&self) -> Option<&Node> {
        self.session.tree().row(self.cursor)
    }
    pub fn current_test(&self) -> Option<&Test> {
        let node = self.current_node()?;
        (node.kind == NodeKind::Test).then(|| &self.session.project().tests[node.tests[0]])
    }
    /// The highlight strength of a recent status change, from 1.0 down to 0.0.
    pub fn flash(&self, id: &str) -> Option<(Status, f32)> {
        let (status, at) = self.flashes.get(id)?;
        let age = self
            .clock
            .now()
            .saturating_duration_since(*at)
            .as_secs_f32()
            / FLASH.as_secs_f32();
        (age < 1.0).then_some((*status, 1.0 - age))
    }
    /// Whether the screen needs periodic redraws: a run, a probe or a
    /// resolution in progress, a fading highlight or toast.
    pub fn animating(&self) -> bool {
        let session = &self.session;
        session.run().active()
            || !self.flashes.is_empty()
            || self.toast.as_ref().is_some_and(|toast| !toast.error)
            || matches!(session.environment(), ActiveEnvironment::Resolving)
            || (self.picker.is_some() && session.environments_scanning())
            || (self.picker.is_some() || session.environments().len() < 64)
                && (session.environments().iter())
                    .any(|environment| environment.probe == Probe::Pending)
    }
    /// The animation clock ticked: drop what has faded.
    pub fn tick(&mut self) {
        let now = self.clock.now();
        self.flashes
            .retain(|_, (_, at)| now.saturating_duration_since(*at) < FLASH);
        if self
            .toast
            .as_ref()
            .is_some_and(|toast| !toast.error && now.saturating_duration_since(toast.at) >= TOAST)
        {
            self.toast = None;
        }
    }
    /// Show a detail tab and give the detail pane the keys.
    pub fn show_pane(&mut self, pane: Pane) {
        self.pane = pane;
        self.view = View::Explorer;
        self.detail_focus = true;
    }
    /// What `show_pane` does behind an open monitor: the workspace is ready
    /// when the monitor closes, and the monitor stays.
    fn show_pane_behind(&mut self, pane: Pane) {
        let monitor = self.monitor_open();
        self.show_pane(pane);
        if monitor {
            self.view = View::Monitor;
        }
    }
    /// The monitor is open (or the help over it).
    pub fn monitor_open(&self) -> bool {
        self.view == View::Monitor || (self.view == View::Help && self.help_back == View::Monitor)
    }
    /// `path` for display: relative to the project, else with `~` for home.
    pub fn display_path(&self, path: &Path) -> String {
        display_path(&self.session.project().root, self.home.as_deref(), path)
    }
    /// `text` with the project root and home directory shortened, for paths
    /// embedded in commands.
    pub fn display_text(&self, text: &str) -> String {
        let mut text = text.to_owned();
        let root = &self.session.project().root;
        let base = if root.is_file() {
            root.parent().unwrap_or(root)
        } else {
            root.as_path()
        };
        let base = base.to_string_lossy();
        if !base.is_empty() && base != "/" {
            text = text.replace(&format!("{base}{}", std::path::MAIN_SEPARATOR), "");
        }
        if let Some(home) = &self.home {
            let home = home.to_string_lossy();
            if !home.is_empty() && home != "/" {
                text = text.replace(home.as_ref(), "~");
            }
        }
        text
    }

    // ---- toasts ----

    pub fn toast_info(&mut self, text: String) {
        self.toast(text, false);
    }
    pub fn toast_error(&mut self, text: String) {
        self.toast(text, true);
    }
    fn toast(&mut self, text: String, error: bool) {
        self.notice = text.clone();
        self.toast = Some(Toast {
            text,
            error,
            at: self.clock.now(),
        });
    }
    fn notify(&mut self, notice: &Notice) {
        let text = match notice {
            // Name the next action with the count the header shows.
            Notice::RunFinished(RunOutcome::Failures) => {
                let (_, failed, _, _) = self.session.progress();
                format!("{failed} failed · F reruns failures · H history")
            }
            // A merge is reviewed like a run, but it runs no tests.
            Notice::Review { .. } if self.merge_review().is_some() => {
                let runs = self.merge_review().unwrap_or_default();
                format!("Review the merge of {runs} runs before starting")
            }
            notice => notice_text(notice),
        };
        // The explorer's border counts the selection, the header shows a
        // starting run and the review dialog its tests or runs: those
        // notices are not repeated in a toast.
        if matches!(
            notice,
            Notice::SelectionChanged { .. } | Notice::Launching | Notice::Review { .. }
        ) {
            self.notice = text;
            return;
        }
        self.toast(text, is_error(notice));
    }

    /// `tui.notify` when a run finishes: the bell, or a desktop notification
    /// that says what the header says (`robotrun: FAILED · ✓8 ✗2`).
    fn notify_finished(&mut self) {
        match self.tui.notify {
            Notify::Off => {}
            Notify::Bell => self.escapes.push(osc::BELL.into()),
            Notify::Osc => {
                let text = self.finished_text();
                self.escapes.push(osc::notification(&text));
            }
        }
    }
    /// The finished run's verdict and non-zero counts.
    pub fn finished_text(&self) -> String {
        let (pass, fail, skip, _) = self.session.progress();
        let verdict = chrome::verdict(self.session.viewed_verdict());
        let mut text = format!(
            "robotrun: {}",
            verdict.map_or("FINISHED", |(label, _)| label)
        );
        let counts: Vec<String> = [(pass, '✓'), (fail, '✗'), (skip, '↷')]
            .into_iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, glyph)| format!("{glyph}{count}"))
            .collect();
        if !counts.is_empty() {
            text.push_str(" · ");
            text.push_str(&counts.join(" "));
        }
        text
    }

    // ---- the clipboard (OSC 52) ----

    /// Queue `text` for the clipboard and say so: `Copied <what>` with what
    /// was copied as an aside. Control characters never reach the clipboard
    /// (a name could otherwise end a bracketed paste in the user's shell);
    /// `multiline` text keeps its line breaks and tabs.
    fn copy(&mut self, what: &str, text: &str, aside: Option<String>, multiline: bool) {
        let text = osc::clipboard_text(text, multiline);
        let (sequence, cut) = osc::copy(&text);
        self.escapes.push(sequence);
        let mut toast = format!("Copied {what}");
        if cut {
            toast.push_str(&format!(" (its first {} KiB)", osc::MAX_COPY / 1024));
        }
        if let Some(aside) = aside {
            toast.push_str(" · ");
            toast.push_str(&osc::sanitize(&aside));
        }
        self.toast_info(toast);
    }
    /// `y`: History's run directory when History has the keys, else the
    /// Robot long name of the cursor's test or suite.
    fn copy_name(&mut self) {
        if self.detail_focus && self.pane == Pane::History {
            match self.history_cursor_entry().map(|entry| entry.dir.clone()) {
                Some(dir) => {
                    let text = dir.to_string_lossy().into_owned();
                    let shown = self.display_path(&dir);
                    self.copy("the run directory", &text, Some(shown), false);
                }
                None => self.toast_info("No run to copy".into()),
            }
            return;
        }
        let project = self.session.project();
        let name = match self.current_node() {
            Some(node) if node.kind == NodeKind::Test => {
                let test = &project.tests[node.tests[0]];
                Some((
                    "the test name",
                    format!("{}.{}", test.suite_name, test.name),
                ))
            }
            Some(node) if node.kind == NodeKind::Suite => (node.tests.first())
                .map(|&test| ("the suite name", project.tests[test].suite_name.clone())),
            _ => None,
        };
        match name {
            Some((what, name)) => self.copy(what, &name, Some(name.clone()), false),
            None => self.toast_info("Move to a test or a suite to copy its name".into()),
        }
    }
    /// `Y` in Source: the message of the cursor test's result.
    fn copy_message(&mut self) {
        let message = (self.current_node())
            .filter(|node| node.kind == NodeKind::Test)
            .and_then(|node| self.session.test_result(node.tests[0]))
            .map(|result| plain_message(&result.message).into_owned())
            .filter(|message| !message.trim().is_empty());
        match message {
            Some(message) => self.copy("the result message", &message, None, true),
            None => self.toast_info("No result message to copy".into()),
        }
    }

    /// The number of runs the open review merges, when it is a merge.
    fn merge_review(&self) -> Option<usize> {
        let plan = self.session.review()?.plan.as_ref().ok()?;
        match &plan.kind {
            PlanKind::Merge { sources } => Some(sources.len()),
            PlanKind::Run => None,
        }
    }

    // ---- the loop's entry points ----

    /// map_key + apply.
    pub fn key(&mut self, key: KeyEvent, now: Instant) -> Vec<Effect> {
        let commands = self.map_key(key);
        self.apply(commands, now)
    }
    /// Pasted text (bracketed paste): it joins the text field in edit or the
    /// picker's query, as one line; anywhere else it is ignored, so a paste
    /// can never act as keys.
    pub fn paste(&mut self, text: &str, now: Instant) -> Vec<Effect> {
        let text = pasted_line(text);
        let commands = match self.contexts()[0] {
            Context::FilterInput => match self.input {
                Some(field) => {
                    let mut value = field_value(self.session.filter(), field).to_owned();
                    value.push_str(&text);
                    vec![Command::SetFilterField { field, value }]
                }
                None => vec![],
            },
            Context::Picker => {
                self.picker_paste(&text);
                vec![]
            }
            Context::OverrideInput => {
                self.overrides_paste(&text);
                vec![]
            }
            _ => vec![],
        };
        self.apply(commands, now)
    }
    /// Apply commands to the session, react to front-end effects; returns engine effects and `Exit`.
    pub fn apply(&mut self, commands: Vec<Command>, now: Instant) -> Vec<Effect> {
        let mut out = vec![];
        for command in commands {
            let cancel = command == Command::CancelFilterEdit;
            let focus = self.focus();
            let deleting = self.session.pending_delete().is_some();
            let effects = self.session.apply(command, now);
            if !deleting && self.session.pending_delete().is_some() {
                self.delete_opened = Some(self.clock.now());
                self.delete_shown = false;
                self.dialog_scroll = 0;
            }
            self.react(effects, now, &mut out);
            self.refocus(focus);
            // Esc in the filter popup also returns the workspace to where it was.
            if cancel && let Some(view) = self.filter_view.take() {
                let rows = self.session.tree().visible().len();
                self.cursor = view.cursor.min(rows.saturating_sub(1));
                self.tree_offset = view.tree_offset;
                self.source_scroll = view.source_scroll;
            }
        }
        self.clamp_history();
        self.refresh_overrides();
        self.open_deferred_prompt();
        out
    }
    /// Feed an engine event to the session, react to front-end effects; returns engine effects and `Exit`.
    pub fn handle(&mut self, event: CoreEvent, now: Instant) -> Vec<Effect> {
        let mut out = vec![];
        let focus = self.focus();
        let picked = self.picker_identity();
        let console = self.console_lines();
        let effects = self.session.handle(event, now);
        // Scrolled back, the view stays on the lines being read while new
        // ones arrive below, as in a terminal's scrollback.
        if !self.follow_output {
            let added = self.console_lines().saturating_sub(console);
            self.log_scroll = self.log_scroll.saturating_add(added);
        }
        self.follow_picker(picked);
        self.react(effects, now, &mut out);
        self.refocus(focus);
        self.clamp_history();
        self.follow();
        self.open_deferred_prompt();
        out
    }
    /// `Session::restore` once at startup, reacting like `handle`, then the
    /// saved layout; returns engine effects.
    pub fn restore(&mut self, restore: Restore, now: Instant) -> Vec<Effect> {
        let mut out = vec![];
        let focus = self.focus();
        let effects = self.session.restore(restore, now);
        self.react(effects, now, &mut out);
        self.refocus(focus);
        self.restore_layout();
        out
    }

    /// The focused key and tree generation, to follow the cursor across a rebuild.
    fn focus(&self) -> (Option<String>, u64) {
        let key = self.current_node().map(|node| node.key.clone());
        (key, self.session.tree().generation())
    }
    fn refocus(&mut self, (key, generation): (Option<String>, u64)) {
        let tree = self.session.tree();
        if tree.generation() != generation {
            self.cursor = tree.refocus(key.as_deref(), self.cursor);
            self.source_scroll = 0;
        }
    }
    /// During a run the cursor sits on the running test (`tui.follow_running`)
    /// until the user moves it.
    fn follow(&mut self) {
        if !self.follow_running || !self.session.run().active() {
            return;
        }
        let Some(test) = self.session.running_test() else {
            return;
        };
        let id = &self.session.project().tests[test].id;
        if let Some(row) = self.session.tree().row_of(id)
            && row != self.cursor
        {
            self.cursor = row;
            self.source_scroll = 0;
        }
    }
    fn react(&mut self, effects: Vec<Effect>, now: Instant, out: &mut Vec<Effect>) {
        // An automatic rerun of failures (or the merge after the last one)
        // ends a run and starts the next in one batch: its toast says so and
        // must outlive the start.
        let mut rerun_notice = false;
        for effect in effects {
            match effect {
                Effect::Notify(notice) => {
                    rerun_notice |= matches!(
                        notice,
                        Notice::AutoRerun { .. } | Notice::MergingReruns { .. }
                    );
                    self.notify(&notice);
                }
                Effect::StatusChanged { id, status } => {
                    self.monitor.record(&id, status, now);
                    self.flashes.insert(id, (status, now));
                }
                Effect::RunStarted => {
                    // What the review said is done; an error stays to be read.
                    if !rerun_notice && self.toast.as_ref().is_some_and(|toast| !toast.error) {
                        self.toast = None;
                    }
                    self.monitor.start();
                    self.flashes.clear();
                    self.finished_at = None;
                    self.log_scroll = 0;
                    self.follow_output = true;
                    self.follow_running = self.tui.follow_running;
                    self.history.marks.clear();
                    self.history.cursor = 0;
                    self.history.detail_scroll = 0;
                    self.show_pane_behind(Pane::Output);
                }
                Effect::RunEnded => {
                    self.finished_at = Some(now);
                    self.follow_running = false;
                    self.monitor.end();
                    // The finished run is the newest entry.
                    self.history.cursor = 0;
                    self.history.detail_scroll = 0;
                    // An automatic rerun or the merge of the reruns starts
                    // in the same batch: only the end of the chain rings.
                    if !self.session.run().active() {
                        self.notify_finished();
                    }
                }
                Effect::ShowOutput => self.show_pane_behind(Pane::Output),
                // Not over a text field in edit: typing would go to the picker.
                Effect::PromptEnvironment if self.editing_text() => self.prompt_deferred = true,
                Effect::PromptEnvironment => self.open_picker(),
                // Engine work and Exit belong to the loop.
                effect => out.push(effect),
            }
        }
    }

    /// A text field is in edit, or the filter popup (made of fields) is open.
    fn editing_text(&self) -> bool {
        self.input.is_some() || self.view == View::Filters
    }
    /// The first-run prompt deferred while a field was in edit, once it is not.
    fn open_deferred_prompt(&mut self) {
        if self.prompt_deferred && !self.editing_text() {
            self.prompt_deferred = false;
            self.open_picker();
        }
    }

    // ---- keys ----

    /// The keymap contexts active now, most specific first.
    pub fn contexts(&self) -> Vec<Context> {
        if self.input.is_some() {
            return vec![Context::FilterInput];
        }
        if self.session.cancel_prompt().is_some() {
            return vec![Context::Cancel];
        }
        if self.session.pending_delete().is_some() {
            return vec![Context::DeleteConfirm];
        }
        if self.session.review().is_some() {
            return vec![Context::Review];
        }
        if self.picker.is_some() {
            return vec![Context::Picker];
        }
        if self.attach.is_some() {
            return vec![Context::Attach];
        }
        if self.view != View::Help
            && let Some(view) = &self.overrides
        {
            return vec![if view.input.is_some() {
                Context::OverrideInput
            } else {
                Context::Overrides
            }];
        }
        match self.view {
            View::Help => return vec![Context::Help],
            View::Filters => return vec![Context::Filters],
            View::Monitor => return vec![Context::Monitor],
            View::Explorer => {}
        }
        let pane = if !self.detail_focus {
            Context::Explorer
        } else {
            match self.pane {
                Pane::Source => Context::Source,
                Pane::Output => Context::Output,
                Pane::History => match self.history.focus {
                    HistoryFocus::List => Context::HistoryList,
                    HistoryFocus::Detail => Context::HistoryDetail,
                },
            }
        };
        vec![pane, Context::Global]
    }
    /// The footer's mode pill.
    pub fn mode(&self) -> &'static str {
        match self.contexts()[0] {
            Context::FilterInput if self.view == View::Filters => "FILTERS",
            Context::FilterInput => "SEARCH",
            Context::Cancel => "CANCEL",
            Context::DeleteConfirm => "DELETE",
            Context::Review => "REVIEW",
            Context::Picker => "ENVIRONMENT",
            Context::Help => "HELP",
            Context::Monitor => "MONITOR",
            Context::Overrides | Context::OverrideInput => "RUN ENV",
            Context::Attach => "ATTACH",
            Context::Filters => "FILTERS",
            Context::Explorer | Context::Global => "EXPLORER",
            Context::Source => "SOURCE",
            Context::Output => "OUTPUT",
            Context::HistoryList | Context::HistoryDetail => "HISTORY",
        }
    }

    /// A frame was drawn. The delete confirmation's pause restarts when it is
    /// first on screen: the loop draws between two keys, so a slow frame
    /// after the key that opened it must not let a key typed with it answer.
    pub fn drawn(&mut self) {
        if self.session.pending_delete().is_some() && !self.delete_shown {
            self.delete_opened = Some(self.clock.now());
            self.delete_shown = true;
        }
    }

    /// Pure input mapping through the keymap: updates view-only state and
    /// returns the commands to send.
    pub fn map_key(&mut self, key: KeyEvent) -> Vec<Command> {
        if key.kind == KeyEventKind::Release {
            return vec![];
        }
        // Keys typed ahead of the delete confirmation do not answer it.
        if self.session.pending_delete().is_some()
            && self.contexts()[0] == Context::DeleteConfirm
            && (self.delete_opened)
                .is_some_and(|at| self.clock.now().saturating_duration_since(at) < DELETE_PAUSE)
        {
            return vec![];
        }
        // An error toast stays until the next key.
        if self.toast.as_ref().is_some_and(|toast| toast.error) {
            self.toast = None;
        }
        let Some(binding) = keymap::resolve(&self.contexts(), &key) else {
            return vec![];
        };
        self.perform(binding.context, binding.action, key)
    }

    fn perform(&mut self, context: Context, action: Action, key: KeyEvent) -> Vec<Command> {
        match context {
            Context::Global => self.global(action),
            Context::Explorer => self.explorer(action),
            Context::Source => self.source(action),
            Context::Output => self.output(action),
            Context::HistoryList if action == Action::OpenAttach => {
                self.open_attach();
                vec![]
            }
            Context::HistoryList | Context::HistoryDetail => self.history_action(action),
            Context::Picker => self.picker_action(action, key),
            Context::DeleteConfirm => self.delete_confirm(action),
            Context::Review => self.review(action),
            Context::Cancel => match action {
                Action::StopRun => vec![Command::ConfirmCancel],
                // Only quitting leaves the run going; the stop dialog stays.
                Action::LeaveRunning if self.session.cancel_prompt().is_some_and(|p| p.quit) => {
                    vec![Command::QuitLeavingRun]
                }
                Action::LeaveRunning => vec![],
                _ => vec![Command::DismissCancel],
            },
            Context::Filters => self.filters(action),
            Context::FilterInput => self.filter_input(action, key),
            Context::Help => self.help(action),
            Context::Monitor => self.monitor_action(action),
            Context::Overrides => match action {
                Action::OpenHelp => {
                    self.view = View::Help;
                    self.help_back = View::Explorer;
                    self.help_scroll = 0;
                    vec![]
                }
                Action::Quit => vec![Command::Quit],
                _ => self.overrides_action(action),
            },
            Context::OverrideInput => self.override_input_action(action, key),
            Context::Attach => self.attach_action(action),
        }
    }

    /// Monitor mode's keys: the run's own actions, and the way back.
    fn monitor_action(&mut self, action: Action) -> Vec<Command> {
        match action {
            Action::CloseMonitor => self.view = View::Explorer,
            Action::OpenHelp => {
                self.view = View::Help;
                self.help_back = View::Monitor;
                self.help_scroll = 0;
            }
            Action::Quit => return vec![Command::Quit],
            Action::Cancel => return vec![Command::RequestCancel],
            Action::RerunFailed => {
                self.dialog_scroll = 0;
                return vec![Command::ReviewFailed];
            }
            Action::CycleRerun => return self.cycle_rerun(),
            _ => {}
        }
        vec![]
    }
    /// `A`: automatic reruns of failures off, then up to 1, 2 and 3 times.
    fn cycle_rerun(&self) -> Vec<Command> {
        let attempts = match self.session.rerun_failed() {
            0 => 1,
            1 => 2,
            2 => 3,
            _ => 0,
        };
        vec![Command::SetRerunFailed { attempts }]
    }

    fn global(&mut self, action: Action) -> Vec<Command> {
        match action {
            Action::Quit => return vec![Command::Quit],
            Action::OpenHelp => {
                self.view = View::Help;
                self.help_back = View::Explorer;
                self.help_scroll = 0;
            }
            Action::OpenMonitor => self.view = View::Monitor,
            Action::OpenOverrides => self.open_overrides(),
            Action::CycleRerun => return self.cycle_rerun(),
            Action::ShowPane(pane) => {
                self.show_pane(pane);
                return self.persist();
            }
            Action::PrevTab => {
                self.cycle_pane(false);
                return self.persist();
            }
            Action::NextTab => {
                self.cycle_pane(true);
                return self.persist();
            }
            Action::FocusHistory => {
                self.show_pane(Pane::History);
                self.history.focus = HistoryFocus::List;
                return self.persist();
            }
            Action::OpenPicker => self.open_picker(),
            Action::ResetResults => return vec![Command::ResetResults],
            Action::Zoom => {
                self.zoom();
                return self.persist();
            }
            Action::CycleLayout => {
                self.cycle_layout();
                return self.persist();
            }
            Action::Shrink | Action::Grow => {
                self.resize(action == Action::Grow);
                return self.persist();
            }
            Action::ToggleFocus => self.detail_focus = !self.detail_focus,
            Action::FocusExplorer => self.detail_focus = false,
            Action::OpenFilters => return self.open_filters(),
            Action::Search => self.input = Some(FilterField::Search),
            Action::ReviewSelection => {
                self.dialog_scroll = 0;
                return vec![Command::ReviewSelection];
            }
            Action::RunCursor => return self.run_current(),
            Action::RerunFailed => {
                self.dialog_scroll = 0;
                return vec![Command::ReviewFailed];
            }
            // The session ignores a refresh while refreshing or running.
            Action::Refresh => {
                let session = &self.session;
                if session.refreshing() || session.run().active() {
                    return vec![Command::Refresh];
                }
                return vec![Command::Refresh, Command::RefreshHistory];
            }
            // Only an active run asks; otherwise nothing happens.
            Action::Cancel => return vec![Command::RequestCancel],
            Action::Copy => self.copy_name(),
            _ => {}
        }
        vec![]
    }

    /// Review whatever the explorer cursor points at.
    fn run_current(&mut self) -> Vec<Command> {
        let Some(node) = self.current_node() else {
            return vec![];
        };
        let key = node.key.clone();
        self.dialog_scroll = 0;
        vec![Command::ReviewNode { key }]
    }

    fn explorer(&mut self, action: Action) -> Vec<Command> {
        let tree = self.session.tree();
        if matches!(
            action,
            Action::Down
                | Action::Up
                | Action::PageDown
                | Action::PageUp
                | Action::Top
                | Action::Bottom
                | Action::CollapseOrParent
        ) {
            // The user took the cursor: stop following the running test.
            self.follow_running = false;
        }
        match action {
            Action::Down => self.move_cursor(1),
            Action::Up => self.move_cursor(-1),
            Action::PageDown => self.move_cursor(TREE_PAGE),
            Action::PageUp => self.move_cursor(-TREE_PAGE),
            Action::Top => {
                self.cursor = 0;
                self.source_scroll = 0;
            }
            Action::Bottom => {
                self.cursor = tree.visible().len().saturating_sub(1);
                self.source_scroll = 0;
            }
            Action::CollapseOrParent => {
                if let Some(node) = self.current_node() {
                    if node.kind != NodeKind::Test && tree.expanded().contains(&node.key) {
                        let key = node.key.clone();
                        return vec![Command::SetExpanded {
                            key,
                            expanded: false,
                        }];
                    }
                    if let Some(parent) = tree.parent_row(self.cursor) {
                        self.cursor = parent;
                        self.source_scroll = 0;
                    }
                }
            }
            // Expansion always resets the source pane, even when nothing changes.
            Action::Expand => {
                if let Some(node) = self.current_node() {
                    let key = node.key.clone();
                    self.source_scroll = 0;
                    return vec![Command::SetExpanded {
                        key,
                        expanded: true,
                    }];
                }
            }
            Action::Activate => {
                if self.current_test().is_some() {
                    self.show_pane(Pane::Source);
                    return self.persist();
                } else if let Some(node) = self.current_node() {
                    let key = node.key.clone();
                    self.source_scroll = 0;
                    return vec![Command::ToggleExpanded { key }];
                }
            }
            Action::CollapseAll => {
                // The cursor's outermost ancestor stays visible, so focus moves there.
                if let Some(root) = tree.root_row(self.cursor) {
                    self.cursor = root;
                }
                self.source_scroll = 0;
                return vec![Command::CollapseAll];
            }
            Action::ExpandAll => {
                self.source_scroll = 0;
                return vec![Command::ExpandAll];
            }
            Action::ToggleSelection => {
                if let Some(node) = self.current_node() {
                    let key = node.key.clone();
                    return vec![Command::ToggleSelection { key }];
                }
            }
            Action::SelectAll => return vec![Command::SelectAllMatching],
            Action::ClearSelection => return vec![Command::ClearSelection],
            Action::CycleScope => return vec![Command::CycleScope { forward: true }],
            _ => {}
        }
        vec![]
    }

    fn source(&mut self, action: Action) -> Vec<Command> {
        match action {
            Action::Down => self.source_scroll = self.source_scroll.saturating_add(1),
            Action::Up => self.source_scroll = self.source_scroll.saturating_sub(1),
            Action::PageDown => self.source_scroll = self.source_scroll.saturating_add(PAGE),
            Action::PageUp => self.source_scroll = self.source_scroll.saturating_sub(PAGE),
            Action::Top => self.source_scroll = 0,
            // The bottom; drawing clamps it to the last screenful.
            Action::Bottom => self.source_scroll = usize::from(u16::MAX),
            Action::OpenResult => return self.open_result(),
            Action::CopyMessage => self.copy_message(),
            _ => {}
        }
        vec![]
    }
    /// Source `Enter`: the viewed run, in History's detail.
    fn open_result(&mut self) -> Vec<Command> {
        let Some(id) = self.session.viewed().map(|entry| entry.id.clone()) else {
            self.toast_info("No run is viewed · r reviews a run".into());
            return vec![];
        };
        let row = self.session.history().iter().position(|e| e.id == id);
        self.history.cursor = row.unwrap_or(0);
        self.history.focus = HistoryFocus::Detail;
        self.history.detail_scroll = 0;
        self.show_pane(Pane::History);
        self.persist()
    }

    fn output(&mut self, action: Action) -> Vec<Command> {
        let logs = self.console_lines();
        let lines: isize = match action {
            Action::Down => 1,
            Action::Up => -1,
            Action::PageDown => PAGE as isize,
            Action::PageUp => -(PAGE as isize),
            Action::Top => {
                self.log_scroll = logs.saturating_sub(1);
                self.follow_output = false;
                return vec![];
            }
            Action::Bottom => {
                self.log_scroll = 0;
                self.follow_output = true;
                return vec![];
            }
            Action::RerunLast => {
                self.dialog_scroll = 0;
                return vec![Command::ReviewLastRun];
            }
            _ => return vec![],
        };
        self.scroll_output(lines);
        vec![]
    }
    /// Console lines the Output tab can show: complete ones and the unfinished last.
    fn console_lines(&self) -> usize {
        let run = self.session.run();
        run.logs.len() + usize::from(run.pending.is_some())
    }
    /// Scroll the output `lines` towards the newest (negative: the oldest);
    /// at the newest line it follows again. The Output tab clamps the
    /// oldest end to what fills the pane.
    fn scroll_output(&mut self, lines: isize) {
        let logs = self.console_lines();
        self.log_scroll = self
            .log_scroll
            .saturating_add_signed(-lines)
            .min(logs.saturating_sub(1));
        self.follow_output = self.log_scroll == 0;
    }

    fn review(&mut self, action: Action) -> Vec<Command> {
        let Some(review) = self.session.review() else {
            return vec![];
        };
        // A target has a fixed scope: exactly its tests.
        let scoped = review.target.is_none();
        let runnable = review.plan.is_ok();
        match action {
            Action::Down => self.dialog_scroll = self.dialog_scroll.saturating_add(1),
            Action::Up => self.dialog_scroll = self.dialog_scroll.saturating_sub(1),
            Action::PageDown => self.dialog_scroll = self.dialog_scroll.saturating_add(15),
            Action::PageUp => self.dialog_scroll = self.dialog_scroll.saturating_sub(15),
            Action::CloseReview => return vec![Command::CloseReview],
            Action::ScopeBack if scoped => {
                self.dialog_scroll = 0;
                return vec![Command::CycleScope { forward: false }];
            }
            Action::ScopeForward if scoped => {
                self.dialog_scroll = 0;
                return vec![Command::CycleScope { forward: true }];
            }
            Action::ConfirmRun if runnable => return vec![Command::ConfirmRun],
            Action::CycleRerun => return self.cycle_rerun(),
            _ => {}
        }
        vec![]
    }

    /// The delete confirmation: `y` deletes (not while the terminal is too
    /// small to show what), `n`/`Esc` keep, the list scrolls.
    fn delete_confirm(&mut self, action: Action) -> Vec<Command> {
        match action {
            Action::ConfirmDelete if self.layout.tiny => {
                self.toast_info("Enlarge the terminal to see what would be deleted".into());
            }
            Action::ConfirmDelete => return vec![Command::ConfirmDelete],
            Action::KeepRuns => return vec![Command::DismissDelete],
            Action::Down => self.dialog_scroll = self.dialog_scroll.saturating_add(1),
            Action::Up => self.dialog_scroll = self.dialog_scroll.saturating_sub(1),
            Action::PageDown => self.dialog_scroll = self.dialog_scroll.saturating_add(PAGE),
            Action::PageUp => self.dialog_scroll = self.dialog_scroll.saturating_sub(PAGE),
            _ => {}
        }
        vec![]
    }

    fn filters(&mut self, action: Action) -> Vec<Command> {
        match action {
            Action::CancelFilters => {
                self.view = View::Explorer;
                self.input = None;
                // `apply` restores the view snapshot once the draft is restored.
                return vec![Command::CancelFilterEdit];
            }
            Action::ApplyFilters => return self.apply_filters(),
            Action::Down => self.move_cursor(1),
            Action::Up => self.move_cursor(-1),
            Action::AddTag => {
                let tags = &self.session.project().tags;
                if let Some(tag) = tags.keys().nth(self.tag_cursor) {
                    let tag = tag.clone();
                    return vec![Command::AddTag { tag }];
                }
            }
            Action::EditField(field) => self.input = Some(field),
            Action::NextField => self.next_filter_field(),
            Action::Operator(operator) => return vec![Command::AppendOperator(operator)],
            Action::RemoveTerm => return vec![Command::RemoveLastTerm],
            Action::ClearFilters => return vec![Command::ClearFilter],
            Action::Quit => return vec![Command::Quit],
            _ => {}
        }
        vec![]
    }

    fn filter_input(&mut self, action: Action, key: KeyEvent) -> Vec<Command> {
        let Some(field) = self.input else {
            return vec![];
        };
        let mut value = field_value(self.session.filter(), field).to_owned();
        match action {
            Action::ApplyFromField if self.view == View::Filters => return self.apply_filters(),
            // Outside the popup Ctrl+Enter only finishes the field, like Enter.
            Action::ApplyFromField | Action::FinishField => self.input = None,
            Action::NextField if self.view == View::Filters => self.next_filter_field(),
            Action::Erase => {
                value.pop();
                return vec![Command::SetFilterField { field, value }];
            }
            Action::ClearField => {
                return vec![Command::SetFilterField {
                    field,
                    value: String::new(),
                }];
            }
            Action::Type => {
                if let crossterm::event::KeyCode::Char(c) = key.code {
                    value.push(c);
                    return vec![Command::SetFilterField { field, value }];
                }
            }
            _ => {}
        }
        vec![]
    }

    fn help(&mut self, action: Action) -> Vec<Command> {
        match action {
            Action::CloseHelp => {
                self.view = self.help_back;
                self.help_back = View::Explorer;
            }
            Action::Down => self.help_scroll = self.help_scroll.saturating_add(1),
            Action::Up => self.help_scroll = self.help_scroll.saturating_sub(1),
            Action::PageDown => self.help_scroll = self.help_scroll.saturating_add(PAGE),
            Action::PageUp => self.help_scroll = self.help_scroll.saturating_sub(PAGE),
            Action::Top => self.help_scroll = 0,
            Action::Bottom => self.help_scroll = usize::from(u16::MAX),
            Action::Quit => return vec![Command::Quit],
            _ => {}
        }
        vec![]
    }

    fn open_filters(&mut self) -> Vec<Command> {
        self.filter_view = Some(ViewSnapshot {
            cursor: self.cursor,
            tree_offset: self.tree_offset,
            source_scroll: self.source_scroll,
        });
        self.view = View::Filters;
        self.input = None;
        vec![Command::BeginFilterEdit]
    }
    /// An invalid draft stays open; the session explains why.
    fn apply_filters(&mut self) -> Vec<Command> {
        if self.session.filter_error().is_none() {
            self.filter_view = None;
            self.view = View::Explorer;
            self.input = None;
        }
        vec![Command::ApplyFilterEdit]
    }
    fn next_filter_field(&mut self) {
        self.input = match self.input {
            None => Some(FilterField::Search),
            Some(FilterField::Search) => Some(FilterField::Suite),
            Some(FilterField::Suite) => Some(FilterField::Directory),
            Some(FilterField::Directory) => Some(FilterField::Expression),
            Some(FilterField::Expression) => None,
        };
    }
    fn cycle_pane(&mut self, forward: bool) {
        let at = Pane::ALL.iter().position(|p| *p == self.pane).unwrap_or(0);
        let next = (at + if forward { 1 } else { Pane::ALL.len() - 1 }) % Pane::ALL.len();
        self.show_pane(Pane::ALL[next]);
    }
    fn move_cursor(&mut self, delta: isize) {
        let (cursor, length) = if self.view == View::Filters {
            (&mut self.tag_cursor, self.session.project().tags.len())
        } else {
            self.source_scroll = 0;
            (&mut self.cursor, self.session.tree().visible().len())
        };
        *cursor = cursor
            .saturating_add_signed(delta)
            .min(length.saturating_sub(1));
    }
}

/// `path` relative to the project root's directory, else `~`-collapsed, else as is.
pub fn display_path(root: &Path, home: Option<&Path>, path: &Path) -> String {
    let base = if root.extension().is_some() {
        root.parent().unwrap_or(root)
    } else {
        root
    };
    if let Ok(relative) = path.strip_prefix(base)
        && !relative.as_os_str().is_empty()
    {
        return relative.display().to_string();
    }
    if let Some(home) = home
        && let Ok(relative) = path.strip_prefix(home)
        && !home.as_os_str().is_empty()
    {
        return Path::new("~").join(relative).display().to_string();
    }
    path.display().to_string()
}

/// Pasted text as one line of a field: line breaks and tabs become spaces
/// (a trailing line break is dropped), other control characters go.
pub fn pasted_line(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    text.trim_end_matches(['\r', '\n'])
        .chars()
        .filter_map(|c| match c {
            '\r' | '\n' | '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// The text of one filter field.
pub fn field_value(filter: &Filter, field: FilterField) -> &str {
    match field {
        FilterField::Search => &filter.search,
        FilterField::Suite => &filter.suite,
        FilterField::Directory => &filter.directory,
        FilterField::Expression => &filter.expression,
    }
}

/// Notices shown as red, sticky toasts: something failed or must be fixed.
pub fn is_error(notice: &Notice) -> bool {
    match notice {
        Notice::FilterInvalidForApply
        | Notice::FilterInvalidForRun { .. }
        | Notice::PlanFailed { .. }
        | Notice::CancelFailed { .. }
        | Notice::StartFailed { .. }
        | Notice::StartLost
        | Notice::RunLost
        | Notice::RunFinished(RunOutcome::ReconciliationFailed)
        | Notice::RefreshFailed { .. }
        | Notice::EnvironmentWithoutRobot { .. }
        | Notice::RunUnavailable { .. }
        | Notice::HistoryFailed { .. }
        | Notice::StateUnreadable { .. }
        | Notice::StateSaveFailed { .. }
        | Notice::OverridesInvalid { .. }
        | Notice::AdoptFailed { .. }
        | Notice::LiveRunUnreadable { .. } => true,
        Notice::RunsDeleted { errors, .. } => !errors.is_empty(),
        _ => false,
    }
}

/// How the TUI words a session notice.
pub fn notice_text(notice: &Notice) -> String {
    match notice {
        Notice::SelectionChanged {
            selected,
            selected_matching,
        } => format!("{selected} selected · {selected_matching} selected matching filters"),
        Notice::CollapsedAll => "Collapsed every group · + expands them again".into(),
        Notice::ExpandedAll => "Expanded every group".into(),
        Notice::FiltersApplied {
            matching,
            selected_matching,
        } => {
            format!("Filters applied · {matching} matching · {selected_matching} selected matches")
        }
        Notice::FiltersCancelled => "Filter changes cancelled".into(),
        Notice::FilterInvalidForApply => "Fix the filter expression before applying".into(),
        Notice::Review { tests } => {
            format!("Review {tests} test{} before starting", plural(*tests))
        }
        Notice::FilterInvalidForRun { error } => {
            format!("Fix the filter expression before execution: {error}")
        }
        Notice::PlanFailed { error } => error.clone(),
        Notice::RunAlreadyActive => "An execution is already active".into(),
        Notice::WaitForActiveRun => "Wait for the active execution to finish".into(),
        Notice::NothingToRun { label } => format!("Nothing to run for {label}"),
        Notice::NoResultToRerun => "No result to rerun".into(),
        Notice::ResultNotAssociated { label } => {
            format!("{label} is not uniquely associated with a source test")
        }
        Notice::NoFailuresToRerun => "No uniquely associated failed tests to rerun".into(),
        Notice::NoPreviousRun => "No previous execution to rerun".into(),
        Notice::OverridesSet { scope } => match scope {
            OverrideScope::Persistent => "Saved overrides updated: every run uses them".into(),
            OverrideScope::Run => "Next-run overrides updated".into(),
        },
        Notice::OverridesReset { scope } => match scope {
            Some(OverrideScope::Persistent) => "Saved overrides cleared".into(),
            Some(OverrideScope::Run) => "Next-run overrides cleared".into(),
            None => "Overrides cleared: runs use the configuration as it is".into(),
        },
        Notice::OverridesInvalid { error } => format!("Overrides not applied: {error}"),
        Notice::RunAdopted {
            label,
            running,
            owner,
        } => {
            let label = if label.is_empty() {
                "a run"
            } else {
                label.as_str()
            };
            match (running, owner) {
                (true, true) => format!("Reconnected to {label}, still running"),
                (true, false) => {
                    format!("Watching {label}, still running; another RobotRun records it")
                }
                (false, _) => format!("{label} finished while RobotRun was closed"),
            }
        }
        Notice::AdoptFailed { error } => format!("Cannot reconnect to the run: {error}"),
        Notice::LeavingRun => "The run goes on: the next RobotRun reconnects to it".into(),
        Notice::RunsRecovered { count } => format!(
            "{count} run{} that ended while RobotRun was closed {} in History",
            plural(*count),
            if *count == 1 { "is" } else { "are" }
        ),
        Notice::LiveRunUnreadable { id, reason } => {
            format!("Run {id} cannot be recovered: {reason}")
        }
        Notice::OtherRunsInProgress { count } => format!(
            "{count} other run{} of this project {} in progress · 3 History, then a, attaches to one",
            plural(*count),
            if *count == 1 { "is" } else { "are" }
        ),
        Notice::RunOverridesApplied { count } => format!(
            "This run uses {count} next-run override{}; the next run has none",
            plural(*count)
        ),
        Notice::RerunFailedSet { attempts: 0 } => "Failed tests are not rerun automatically".into(),
        Notice::RerunFailedSet { attempts } => format!(
            "Failures rerun automatically, up to {attempts} time{}",
            plural(*attempts as usize)
        ),
        Notice::AutoRerun {
            failed,
            attempt,
            attempts,
        } => format!("{failed} failed · rerunning them ({attempt} of {attempts})"),
        Notice::MergingReruns { runs } => {
            format!("Merging the run and its reruns ({runs} runs) into one report…")
        }
        Notice::Launching => "Checking Robot Framework environment…".into(),
        Notice::Cancelling { quit: true } => {
            "Cancelling execution; quit after the process has stopped".into()
        }
        Notice::Cancelling { quit: false } => "Cancellation requested".into(),
        Notice::CancelFailed { error } => format!("Cancellation failed: {error}"),
        Notice::StartFailed { error } => format!("Cannot start execution: {error}"),
        Notice::StartCancelled => "Execution startup cancelled".into(),
        Notice::StartLost => "Execution startup task ended unexpectedly".into(),
        Notice::RunLost => "Execution task ended unexpectedly".into(),
        Notice::RunFinished(RunOutcome::Cancelled) => {
            "Execution cancelled. Partial artifacts may be incomplete.".into()
        }
        Notice::RunFinished(RunOutcome::ReconciliationFailed) => {
            "Execution ended; result reconciliation failed. See execution output.".into()
        }
        // The header states the verdict and counts; the toast names what's next.
        Notice::RunFinished(RunOutcome::Failures) => {
            "Run failed · F reruns failures · H history".into()
        }
        Notice::RunFinished(RunOutcome::Passed) => "Run passed · H history".into(),
        Notice::Refreshing => "Refreshing project…".into(),
        Notice::Refreshed { tests, elapsed } => format!("Refreshed {tests} tests in {elapsed:.0?}"),
        Notice::RefreshFailed { error } => format!("Refresh failed: {error}"),
        Notice::EnvironmentSelected {
            name,
            robot: Some(robot),
        } => format!("Using {name} · Robot {robot}"),
        Notice::EnvironmentSelected { name, robot: None } => format!("Using {name}"),
        Notice::EnvironmentWithoutRobot { name } => {
            format!("{name} has no Robot Framework installed")
        }
        Notice::EnvironmentLocked => {
            "Wait for the active run before changing the environment".into()
        }
        Notice::EnvironmentsRefreshed { found } => {
            format!("Found {found} environment{}", plural(*found))
        }
        Notice::EnvironmentDefaultNotFound { default } => {
            format!("environments.default \"{default}\" matches no environment; it is ignored")
        }
        Notice::ResultsReset => "Results cleared · nothing was deleted · H history".into(),
        Notice::MergeNeedsTwoRuns => "Mark at least two readable runs to merge".into(),
        Notice::RunUnavailable { id, reason } => format!("Run {id} is unavailable: {reason}"),
        Notice::RunsDeleted {
            count,
            errors,
            prune,
        } => {
            let verb = if *prune { "Pruned" } else { "Deleted" };
            let mut text = format!("{verb} {count} run{}", plural(*count));
            if let Some(error) = errors.first() {
                text.push_str(&format!(" · {} failed: {error}", errors.len()));
            }
            text
        }
        Notice::RunPinned { pinned: true } => "Run pinned".into(),
        Notice::RunPinned { pinned: false } => "Run unpinned".into(),
        Notice::HistoryFailed { error } => format!("Cannot read the run history: {error}"),
        Notice::StateUnreadable { error } => {
            format!("Ignoring unreadable project state: {error}")
        }
        Notice::StateSaveFailed { error } => format!("Cannot save project state: {error}"),
        Notice::ProjectConfigIgnored { path } => format!(
            "{} is ignored · use --config or robotrun --init-config",
            path.display()
        ),
    }
}

pub fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// Launch the terminal explorer with no initial browsing filters; `[tui]` comes
/// from `config` without command-line overrides.
pub async fn run(project: Project, config: Config, respect_gitignore: bool) -> anyhow::Result<()> {
    crate::ui::run(project, config, respect_gitignore).await
}

/// Launch with filters supplied on the command line and the effective `[tui]`.
pub async fn run_with_filter(
    project: Project,
    config: Config,
    tui: TuiConfig,
    respect_gitignore: bool,
    filter: Filter,
) -> anyhow::Result<()> {
    crate::ui::run_with_filter(project, config, tui, respect_gitignore, filter).await
}

#[cfg(test)]
mod tests;
