//! The root GPUI view. Every interaction runs
//! `UiAction → map_action → session.apply → effects`; engine effects go to the
//! `EngineLink`, the rest update view state. Engine events are drained on the
//! foreground executor and fed to `session.handle` (ADR 0001 D3, §7).
//!
//! Layout: a title bar (project, run status, appearance), a toolbar (filters
//! and run actions), then three resizable columns — the test explorer, the run
//! dashboard above the Details/Console/Results tabs, and the live failures
//! feed — over a status bar. Colours come from `theme::Palette`.
use crate::{
    assets::Glyph,
    bridge::EngineLink,
    config::GuiConfig,
    console::{Console, Row as ConsoleRow},
    input::{InputEvent, TextInput},
    log_view::{self, LogView, Page},
    profiles::{self, Profile, Profiles},
    project::{Launch, Opened},
    theme::{self, Palette, ThemePreference},
    view_model::{self as vm, Check, GuiState, PaneSize, Role, Tab, TreeRow, UiAction},
};
use gpui::{
    Animation, AnimationExt, AnyElement, App, ClickEvent, ClipboardItem, Context, Div, Entity,
    FocusHandle, Focusable, FontWeight, Hsla, KeyBinding, PathPromptOptions, PromptLevel,
    ScrollStrategy, SharedString, Stateful, Subscription, Task, UniformListScrollHandle, Window,
    actions, div, prelude::*, pulsating_between, px, relative, uniform_list,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable, TitleBar,
    button::{Button, ButtonVariants},
    h_flex,
    resizable::{h_resizable, resizable_panel, v_resizable},
    tab::{Tab as TabItem, TabBar},
    tooltip::Tooltip,
    v_flex,
};
use robotrun_core::{
    config::Accent,
    environments::{self, ActiveEnvironment, DiscoveryInput, Environment},
    protocol::{Command, CoreEvent, Effect},
    session::{Restore, RunPhase, Session, Verdict},
    tree::{Node, NodeKind},
};
use std::{
    ops::Range,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Receiver;

actions!(
    robotrun,
    [CloseWindow, RunSelected, StopRun, RefreshProject, CyclePane]
);

/// Answers of the "close while running" prompt.
pub const STOP_AND_CLOSE: &str = "Stop and close";
pub const KEEP_RUNNING: &str = "Keep running";

/// Tiles drawn on the dashboard's test map; larger plans show a count instead.
const MAX_TILES: usize = 1500;
const ROW_HEIGHT: f32 = 28.;

/// Install the component library and the default (system) appearance.
/// Call once per `App`, before opening a window.
pub fn init(cx: &mut App) {
    gpui_component::init(cx);
    theme::apply(ThemePreference::System, Accent::Default, None, cx);
}

/// Window-level key bindings (text-input bindings live in `input`).
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-q", CloseWindow, None),
        KeyBinding::new("ctrl-w", CloseWindow, None),
        KeyBinding::new("cmd-enter", RunSelected, None),
        KeyBinding::new("ctrl-enter", RunSelected, None),
        KeyBinding::new("cmd-.", StopRun, None),
        KeyBinding::new("ctrl-.", StopRun, None),
        KeyBinding::new("cmd-r", RefreshProject, None),
        KeyBinding::new("ctrl-r", RefreshProject, None),
        KeyBinding::new("cmd-shift-enter", CyclePane, None),
        KeyBinding::new("ctrl-shift-enter", CyclePane, None),
    ]);
}

/// The test suite profiles `main` hands to the window.
pub struct ProfileSetup {
    pub launch: Launch,
    /// Where they are saved; `None` without a known home (not saved then).
    pub path: Option<PathBuf>,
    pub profiles: Profiles,
    /// The profile the window opened with.
    pub active: Option<String>,
    /// Why the saved profiles could not be read.
    pub warning: Option<String>,
}

/// A profile being created or edited (the name lives in its text input).
#[derive(Debug, Default)]
struct ProfileDraft {
    /// The saved name of the profile being edited; `None` for a new one.
    editing: Option<String>,
    root: Option<PathBuf>,
    /// `None`: auto-detect.
    python: Option<PathBuf>,
    /// Environments found for `root`, to pick from.
    environments: Vec<Environment>,
    scanning: bool,
    error: Option<String>,
}

/// The "Test suites" sheet.
#[derive(Debug)]
enum ProfileSheet {
    List,
    Edit(ProfileDraft),
}

pub struct RobotRunApp {
    session: Session,
    state: GuiState,
    link: Box<dyn EngineLink>,
    sent: Vec<Command>,
    notice: String,
    search: Entity<TextInput>,
    tags: Entity<TextInput>,
    focus: FocusHandle,
    tree_scroll: UniformListScrollHandle,
    log_scroll: UniformListScrollHandle,
    theme: ThemePreference,
    accent: Accent,
    log_view: LogView,
    log_page: Page,
    shut_down: bool,
    asking_to_close: bool,
    ticking: bool,
    // Test suite profiles; switching needs `launch` (set by `main`).
    launch: Option<Launch>,
    profiles: Profiles,
    profiles_path: Option<PathBuf>,
    active_profile: Option<String>,
    profile_sheet: Option<ProfileSheet>,
    profile_name: Entity<TextInput>,
    /// The profile being opened.
    switching: Option<String>,
    _switch: Option<Task<()>>,
    _scan: Option<Task<()>>,
    _events: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl RobotRunApp {
    /// `events` is the engine's receiver (`None` when a test feeds events directly).
    pub fn new(
        session: Session,
        link: Box<dyn EngineLink>,
        events: Option<Receiver<CoreEvent>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = GuiState::new(&session);
        let search = cx.new(|cx| {
            TextInput::new("Search tests", &state.search, cx).with_icon(IconName::Search)
        });
        let tags = cx.new(|cx| {
            TextInput::new("Tags, e.g. smoke AND NOT slow", &state.tags, cx).with_icon(Glyph::Tag)
        });
        let tags_focus = tags.focus_handle(cx);
        let subscriptions = vec![
            cx.subscribe_in(
                &search,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::Changed(text) = event {
                        this.act(UiAction::EditSearch(text.clone()), window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &tags,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Changed(text) => {
                        this.act(UiAction::FocusTags, window, cx);
                        this.act(UiAction::EditTags(text.clone()), window, cx);
                    }
                    InputEvent::Submit => this.act(UiAction::ApplyTags, window, cx),
                    InputEvent::Dismiss => this.act(UiAction::CancelTags, window, cx),
                },
            ),
            cx.on_focus(&tags_focus, window, |this, window, cx| {
                this.act(UiAction::FocusTags, window, cx);
            }),
            cx.on_app_quit(|this, _| {
                this.shutdown_link();
                async {}
            }),
            // Follow the OS appearance live while the preference is System.
            cx.observe_window_appearance(window, |this, window, cx| {
                if this.theme == ThemePreference::System {
                    theme::apply(this.theme, this.accent, Some(window), cx);
                    cx.notify();
                }
            }),
        ];
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| this.request_close(window, cx))
                .unwrap_or(true)
        });
        let events = events.map(|events| Self::pump(events, window, cx));
        let profile_name = cx.new(|cx| TextInput::new("Name, e.g. API tests", "", cx));
        // `main` reports a bad [gui] table before the window opens; here the
        // defaults stand in for it (tests build sessions without a file).
        let gui = GuiConfig::from_config(session.config()).unwrap_or_default();
        theme::apply(gui.theme, gui.accent, Some(window), cx);
        let focus = cx.focus_handle();
        window.focus(&focus);
        Self {
            session,
            state,
            link,
            sent: vec![],
            notice: String::new(),
            search,
            tags,
            focus,
            tree_scroll: UniformListScrollHandle::new(),
            log_scroll: UniformListScrollHandle::new(),
            theme: gui.theme,
            accent: gui.accent,
            log_view: LogView::default(),
            log_page: Page::default(),
            shut_down: false,
            asking_to_close: false,
            ticking: false,
            launch: None,
            profiles: Profiles::default(),
            profiles_path: None,
            active_profile: None,
            profile_sheet: None,
            profile_name,
            switching: None,
            _switch: None,
            _scan: None,
            _events: events,
            _subscriptions: subscriptions,
        }
    }

    /// Drain the engine's events into `handle_event` until the window or
    /// the engine goes away.
    fn pump(
        mut events: Receiver<CoreEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.recv().await {
                let handled =
                    this.update_in(cx, |this, window, cx| this.handle_event(event, window, cx));
                if handled.is_err() {
                    break;
                }
            }
        })
    }

    pub fn session(&self) -> &Session {
        &self.session
    }
    pub fn state(&self) -> &GuiState {
        &self.state
    }
    /// Every command sent to the session, in order.
    pub fn sent(&self) -> &[Command] {
        &self.sent
    }
    pub fn notice(&self) -> &str {
        &self.notice
    }
    pub fn search_input(&self) -> &Entity<TextInput> {
        &self.search
    }
    pub fn tags_input(&self) -> &Entity<TextInput> {
        &self.tags
    }
    pub fn theme_preference(&self) -> ThemePreference {
        self.theme
    }

    /// Switch light/dark/system; the palette and every kit widget follow.
    pub fn set_theme(
        &mut self,
        preference: ThemePreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.theme = preference;
        theme::apply(preference, self.accent, Some(window), cx);
        cx.notify();
    }

    /// `Session::restore` once at startup (project state, environments, run
    /// history), its effects routed like any other.
    pub fn restore(&mut self, restore: Restore, cx: &mut Context<Self>) {
        let effects = self.session.restore(restore, Instant::now());
        self.route(effects, cx);
        self.state.sync_filter(&self.session);
        let (search, tags) = (self.state.search.clone(), self.state.tags.clone());
        self.search
            .update(cx, |input, cx| input.set_text(&search, cx));
        self.tags.update(cx, |input, cx| input.set_text(&tags, cx));
        cx.notify();
    }

    // ── Test suite profiles ──────────────────────────────────────────────────

    /// Install the saved profiles and how to open another project.
    pub fn set_profiles(&mut self, setup: ProfileSetup, _: &mut Window, cx: &mut Context<Self>) {
        self.launch = Some(setup.launch);
        self.profiles_path = setup.path;
        self.profiles = setup.profiles;
        self.active_profile = setup.active;
        if let Some(warning) = setup.warning {
            self.notice = warning;
        }
        cx.notify();
    }

    pub fn profiles(&self) -> &Profiles {
        &self.profiles
    }
    pub fn active_profile(&self) -> Option<&str> {
        self.active_profile.as_deref()
    }
    /// Whether the "Test suites" sheet is up.
    pub fn profiles_open(&self) -> bool {
        self.profile_sheet.is_some()
    }

    fn open_profiles(&mut self, cx: &mut Context<Self>) {
        self.profile_sheet = Some(ProfileSheet::List);
        cx.notify();
    }

    fn close_profiles(&mut self, cx: &mut Context<Self>) {
        self.profile_sheet = None;
        self._scan = None;
        cx.notify();
    }

    /// The interpreter the current project runs with, when it is a Python.
    fn current_python(&self) -> Option<PathBuf> {
        match self.session.environment() {
            ActiveEnvironment::Environment { interpreter, .. } => Some(interpreter.clone()),
            ActiveEnvironment::Command {
                program,
                python: true,
                ..
            } => Some(PathBuf::from(program)),
            _ => None,
        }
    }

    /// Start a new profile, empty or from the project that is open.
    fn new_profile(&mut self, from_current: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (root, python) = if from_current {
            (
                Some(self.session.project().root.clone()),
                self.current_python(),
            )
        } else {
            (None, None)
        };
        let name = root
            .as_deref()
            .map(profiles::default_name)
            .unwrap_or_default();
        self.edit_draft(
            ProfileDraft {
                root,
                python,
                ..Default::default()
            },
            &name,
            window,
            cx,
        );
    }

    fn edit_profile(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.profiles.get(name).cloned() else {
            return;
        };
        self.edit_draft(
            ProfileDraft {
                editing: Some(profile.name.clone()),
                root: Some(profile.root),
                python: profile.python,
                ..Default::default()
            },
            &profile.name,
            window,
            cx,
        );
    }

    fn edit_draft(
        &mut self,
        draft: ProfileDraft,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let root = draft.root.clone();
        self.profile_name
            .update(cx, |input, cx| input.set_text(name, cx));
        self.profile_sheet = Some(ProfileSheet::Edit(draft));
        if let Some(root) = root {
            self.scan_environments(root, cx);
        }
        window.focus(&self.profile_name.focus_handle(cx));
        cx.notify();
    }

    fn draft_mut(&mut self) -> Option<&mut ProfileDraft> {
        match &mut self.profile_sheet {
            Some(ProfileSheet::Edit(draft)) => Some(draft),
            _ => None,
        }
    }

    /// Look for the Python environments of `root` (project `.venv`s, the
    /// active one, pyenv, conda, …) without probing them.
    fn scan_environments(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let Some(launch) = &self.launch else {
            return;
        };
        let mut config = self.session.config().environments.clone();
        config.auto_detect = true;
        let project = if root.is_file() {
            root.parent().map(Path::to_path_buf).unwrap_or_default()
        } else {
            root.clone()
        };
        let input = DiscoveryInput::from_env(&project, &config, &launch.dirs);
        if let Some(draft) = self.draft_mut() {
            draft.scanning = true;
            draft.environments.clear();
        }
        self._scan = Some(cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { environments::discover(&input) })
                .await;
            this.update(cx, |this, cx| {
                if let Some(draft) = this.draft_mut()
                    && draft.root.as_ref() == Some(&root)
                {
                    draft.environments = found;
                    draft.scanning = false;
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    /// Ask for the suite folder (or a single suite file).
    fn choose_root(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: false,
            prompt: Some("Use as test suite".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(root) = paths.into_iter().next() else {
                return;
            };
            this.update(cx, |this, cx| {
                if this.profile_name.read(cx).text().trim().is_empty() {
                    let name = profiles::default_name(&root);
                    this.profile_name
                        .update(cx, |input, cx| input.set_text(&name, cx));
                }
                if let Some(draft) = this.draft_mut() {
                    draft.root = Some(root.clone());
                    draft.error = None;
                }
                this.scan_environments(root, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Ask for a virtual environment folder or a Python executable.
    fn choose_python(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: false,
            prompt: Some("Use this Python".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(picked) = paths.into_iter().next() else {
                return;
            };
            this.update(cx, |this, cx| {
                if let Some(draft) = this.draft_mut() {
                    let python = profiles::interpreter_for(&picked);
                    draft.error = (!python.is_file())
                        .then(|| format!("No Python interpreter at {}", python.display()));
                    draft.python = Some(python);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn pick_python(&mut self, python: Option<PathBuf>, cx: &mut Context<Self>) {
        if let Some(draft) = self.draft_mut() {
            draft.python = python;
            draft.error = None;
            cx.notify();
        }
    }

    /// Save the draft; `open` also switches the window to it.
    fn save_profile(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.profile_name.read(cx).text().trim().to_string();
        let Some(ProfileSheet::Edit(draft)) = &mut self.profile_sheet else {
            return;
        };
        let Some(root) = draft.root.clone() else {
            draft.error = Some("Choose the folder of the test suite".into());
            cx.notify();
            return;
        };
        let profile = Profile {
            name: name.clone(),
            root,
            python: draft.python.clone(),
        };
        if let Some(problem) = profile.problem() {
            draft.error = Some(problem);
            cx.notify();
            return;
        }
        let editing = draft.editing.clone();
        if let Err(error) = self.profiles.upsert(editing.as_deref(), profile.clone()) {
            draft.error = Some(error);
            cx.notify();
            return;
        }
        if editing.is_some() && self.active_profile == editing {
            self.active_profile = Some(name);
        }
        self.save_profiles();
        if open {
            self.switch_to(profile, window, cx);
        } else {
            self.profile_sheet = Some(ProfileSheet::List);
            cx.notify();
        }
    }

    /// Forget a profile (its folder and environment are left alone).
    fn delete_profile(&mut self, name: &str, cx: &mut Context<Self>) {
        self.profiles.remove(name);
        if self.active_profile.as_deref() == Some(name) {
            self.active_profile = None;
        }
        self.save_profiles();
        cx.notify();
    }

    fn save_profiles(&mut self) {
        if let Some(path) = &self.profiles_path
            && let Err(error) = self.profiles.save(path)
        {
            self.notice = format!("{error:#}");
        }
    }

    /// Why the window cannot open another project now, if it cannot.
    fn switch_blocked(&self) -> Option<&'static str> {
        if self.launch.is_none() {
            Some("Switching test suites is not available here")
        } else if self.session.run().active() {
            Some("Stop the run before opening another test suite")
        } else if self.switching.is_some() {
            Some("Another test suite is opening")
        } else {
            None
        }
    }

    /// Open `profile` in this window: discovery and the environment check run
    /// in the background; the current project stays until the new one is ready.
    fn switch_to(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(why) = self.switch_blocked() {
            self.notice = why.into();
            cx.notify();
            return;
        }
        let Some(launch) = self.launch.clone() else {
            return;
        };
        self.profile_sheet = None;
        self.switching = Some(profile.name.clone());
        self.notice = format!("Opening {}…", profile.name);
        self._switch = Some(cx.spawn_in(window, async move |this, cx| {
            let (root, python) = (profile.root.clone(), profile.python.clone());
            let opened = cx
                .background_executor()
                .spawn(async move { launch.open(&root, python.as_deref()) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.switching = None;
                match opened {
                    Ok(opened) => {
                        this.replace_project(opened, window, cx);
                        this.active_profile = Some(profile.name.clone());
                        this.profiles.last = Some(profile.name.clone());
                        this.save_profiles();
                    }
                    Err(error) => {
                        this.notice = format!("Cannot open {}: {error:#}", profile.name);
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Swap in a newly opened project and its engine; the old engine stops
    /// in the background. The layout (pane size, map view) stays.
    fn replace_project(&mut self, opened: Opened, window: &mut Window, cx: &mut Context<Self>) {
        let Opened {
            session,
            restore,
            mut bridge,
        } = opened;
        // Stop listening to the old engine before it shuts down.
        self._events = bridge
            .take_events()
            .map(|events| Self::pump(events, window, cx));
        let old = std::mem::replace(&mut self.link, Box::new(bridge));
        old.retire();
        self.session = session;
        let (pane, map_view) = (self.state.pane, self.state.map_view);
        self.state = GuiState::new(&self.session);
        self.state.pane = pane;
        self.state.map_view = map_view;
        self.sent.clear();
        self.notice.clear();
        self.tree_scroll = UniformListScrollHandle::new();
        self.log_scroll = UniformListScrollHandle::new();
        self.log_view.hide(cx);
        self.restore(restore, cx);
    }

    /// The one entry point of every click, key and input change.
    pub fn act(&mut self, action: UiAction, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(action, cx);
        self.close_if_requested(window);
    }

    /// Feed one engine event to the session and route its effects.
    pub fn handle_event(&mut self, event: CoreEvent, window: &mut Window, cx: &mut Context<Self>) {
        let output = matches!(
            event,
            CoreEvent::Output { .. } | CoreEvent::OutputPartial { .. }
        );
        // Decided before the new line lands: at the bottom, stay there.
        let follow = output && console_at_bottom(&self.log_scroll);
        let effects = self.session.handle(event, Instant::now());
        self.route(effects, cx);
        self.state.prune_marks(&self.session);
        let lines = Console::new(self.session.run()).len();
        if follow && lines > 0 {
            self.log_scroll
                .scroll_to_item(lines - 1, ScrollStrategy::Bottom);
        }
        self.close_if_requested(window);
        cx.notify();
    }

    /// The window's close button: close at once (after reaping the engine) when
    /// idle; while a run is active ask first and return `false`.
    pub fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.shut_down {
            return true;
        }
        if self.asking_to_close {
            return false;
        }
        self.dispatch(UiAction::CloseWindow, cx);
        if self.state.close_requested {
            self.shutdown_link();
            return true;
        }
        self.asking_to_close = true;
        let answer = window.prompt(
            PromptLevel::Warning,
            "A run is still active",
            Some("Stop it and close the window?"),
            &[STOP_AND_CLOSE, KEEP_RUNNING],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let stop = answer.await.ok() == Some(0);
            this.update_in(cx, |this, window, cx| this.answer_close(stop, window, cx))
                .ok();
        })
        .detach();
        false
    }

    fn answer_close(&mut self, stop: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.asking_to_close = false;
        if !stop {
            self.dispatch(UiAction::DismissCancel, cx);
            return;
        }
        self.dispatch(UiAction::ConfirmCancel, cx);
        self.state.close_requested = true;
        self.close_if_requested(window);
    }

    fn dispatch(&mut self, action: UiAction, cx: &mut Context<Self>) {
        let resync = matches!(action, UiAction::ApplyTags | UiAction::CancelTags);
        for command in vm::map_action(&mut self.state, action, &self.session) {
            self.sent.push(command.clone());
            let effects = self.session.apply(command, Instant::now());
            self.route(effects, cx);
        }
        if resync {
            self.state.sync_filter(&self.session);
            let (search, tags) = (self.state.search.clone(), self.state.tags.clone());
            self.search
                .update(cx, |input, cx| input.set_text(&search, cx));
            self.tags.update(cx, |input, cx| input.set_text(&tags, cx));
        }
        cx.notify();
    }

    fn route(&mut self, effects: Vec<Effect>, cx: &mut Context<Self>) {
        for effect in effects {
            if effect.is_engine() {
                self.link.execute(effect);
                continue;
            }
            if matches!(effect, Effect::RunStarted) {
                self.start_ticker(cx);
            }
            if let Some(text) = vm::route_view(&mut self.state, &effect) {
                self.notice = text;
            }
        }
    }

    fn close_if_requested(&mut self, window: &mut Window) {
        if self.state.close_requested {
            self.shutdown_link();
            window.remove_window();
        }
    }

    /// Reap the engine once (blocks until the run is gone).
    fn shutdown_link(&mut self) {
        if !self.shut_down {
            self.shut_down = true;
            self.link.shutdown();
        }
    }

    /// Repaint the elapsed time while a run is active.
    fn start_ticker(&mut self, cx: &mut Context<Self>) {
        if self.ticking {
            return;
        }
        self.ticking = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let active = this.update(cx, |this, cx| {
                    cx.notify();
                    this.ticking = this.session.run().active();
                    this.ticking
                });
                if !active.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    fn listener(
        &self,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.act(action.clone(), window, cx);
        })
    }

    /// Focus a test from the dashboard, failures or results and show its details.
    fn reveal(
        &self,
        key: String,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.act(UiAction::ClickNode { key: key.clone() }, window, cx);
            this.act(UiAction::SelectTab(Tab::Source), window, cx);
            if let Some(row) = this.session.tree().row_of(&key) {
                this.tree_scroll.scroll_to_item(row, ScrollStrategy::Center);
            }
        })
    }

    /// A toolbar/sheet button that maps to a `UiAction`.
    fn button(
        &self,
        id: &'static str,
        label: &'static str,
        enabled: bool,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .debug_selector(move || id.to_string())
            .label(label)
            .small()
            .disabled(!enabled)
            .on_click(self.listener(action, cx))
    }

    /// An icon-only ghost button with a tooltip.
    fn icon_button(
        &self,
        id: &'static str,
        icon: impl Into<Icon>,
        tooltip: &'static str,
        enabled: bool,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .debug_selector(move || id.to_string())
            .icon(icon)
            .ghost()
            .xsmall()
            .tooltip(tooltip)
            .disabled(!enabled)
            .on_click(self.listener(action, cx))
    }

    // ── Title bar ────────────────────────────────────────────────────────────

    fn render_title_bar(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let root = &self.session.project().root;
        let name = root
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.display().to_string());
        let path = root.display().to_string();
        TitleBar::new()
            .on_close_window(cx.listener(|this, _: &ClickEvent, window, cx| {
                if this.request_close(window, cx) {
                    window.remove_window();
                }
            }))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .size(px(20.))
                            .rounded(px(6.))
                            .bg(p.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.on_accent)
                            .child(Icon::new(IconName::Bot).size_3p5()),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child("RobotRun"),
                    )
                    .child(div().text_color(p.subtle).child("/"))
                    .child(self.render_profile_switch(p, name, path, cx)),
            )
            .child(
                h_flex()
                    .gap_3()
                    .pr_3()
                    .items_center()
                    .child(self.render_status_pill(p))
                    .child(self.render_theme_switch(p, cx)),
            )
    }

    /// The open test suite (its profile name, else its folder) and Python;
    /// a click opens the "Test suites" sheet.
    fn render_profile_switch(
        &self,
        p: &Palette,
        folder: String,
        path: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let python = self
            .current_python()
            .map(|python| profiles::interpreter_label(&python));
        let label = match (&self.switching, &self.active_profile) {
            (Some(opening), _) => format!("Opening {opening}…"),
            (None, Some(profile)) => profile.clone(),
            (None, None) => folder,
        };
        let tooltip = match &python {
            Some(python) => format!("{path}\nPython: {python}\nClick to switch test suites"),
            None => format!("{path}\nClick to switch test suites"),
        };
        h_flex()
            .id("project-name")
            .debug_selector(|| "profile-switch".into())
            .gap_1p5()
            .items_center()
            .h(px(24.))
            .px_2()
            .rounded(px(6.))
            .cursor_pointer()
            .hover(|s| s.bg(p.hover))
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.open_profiles(cx);
            }))
            .when(self.switching.is_some(), |row| {
                row.child(
                    Icon::new(IconName::LoaderCircle)
                        .size_3p5()
                        .text_color(p.accent)
                        .with_animation(
                            "profile-spin",
                            Animation::new(Duration::from_millis(900)).repeat(),
                            |icon, delta| {
                                icon.transform(gpui::Transformation::rotate(gpui::percentage(
                                    delta,
                                )))
                            },
                        ),
                )
            })
            .child(
                div()
                    .text_color(p.text)
                    .font_weight(FontWeight::MEDIUM)
                    .child(label),
            )
            .children(python.map(|python| {
                div()
                    .px_1p5()
                    .rounded(px(4.))
                    .bg(p.sunken)
                    .border_1()
                    .border_color(p.border)
                    .text_xs()
                    .text_color(p.muted)
                    .child(python)
            }))
            .child(
                Icon::new(IconName::ChevronsUpDown)
                    .size_3()
                    .text_color(p.subtle),
            )
    }

    fn render_status_pill(&self, p: &Palette) -> impl IntoElement {
        let role = vm::phase_role(&self.session);
        let color = p.role(role);
        let stats = vm::run_stats(&self.session, Instant::now());
        let active = self.session.run().active();
        h_flex()
            .debug_selector(|| "status-pill".into())
            .gap_1p5()
            .items_center()
            .h(px(22.))
            .px_2p5()
            .rounded_full()
            .bg(p.role_soft(role))
            .text_color(color)
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .child(status_dot(color, 7., active, "pill-dot"))
            .child(vm::phase_text(&self.session))
            .when(active && stats.total > 0, |pill| {
                pill.child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .opacity(0.8)
                        .child(format!("{}/{}", stats.done, stats.total)),
                )
            })
    }

    fn render_theme_switch(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let segment = |id: &'static str,
                       icon: Icon,
                       tooltip: &'static str,
                       preference: ThemePreference,
                       cx: &mut Context<Self>| {
            let selected = self.theme == preference;
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .w(px(26.))
                .h(px(20.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .cursor_pointer()
                .text_color(if selected { p.text } else { p.subtle })
                .when(selected, |s| s.bg(p.raised).shadow_sm())
                .when(!selected, |s| s.hover(|s| s.text_color(p.muted)))
                .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.set_theme(preference, window, cx);
                }))
                .child(icon.size_3p5())
        };
        h_flex()
            .p(px(2.))
            .gap(px(2.))
            .rounded(px(7.))
            .bg(p.sunken)
            .border_1()
            .border_color(p.border)
            .child(segment(
                "theme-system",
                Glyph::Monitor.icon(),
                "Follow the system appearance",
                ThemePreference::System,
                cx,
            ))
            .child(segment(
                "theme-light",
                Icon::new(IconName::Sun),
                "Light",
                ThemePreference::Light,
                cx,
            ))
            .child(segment(
                "theme-dark",
                Icon::new(IconName::Moon),
                "Dark",
                ThemePreference::Dark,
                cx,
            ))
    }

    // ── Toolbar ──────────────────────────────────────────────────────────────

    fn render_toolbar(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.session.run().active();
        let error = self.session.filter_error().map(str::to_owned);
        let editing = self.session.editing_filter();
        let has_failures = self
            .session
            .run()
            .results
            .iter()
            .any(|r| r.status == robotrun_core::execution::results::Status::Fail);
        h_flex()
            .flex_none()
            .gap_2()
            .px_3()
            .py_2()
            .items_center()
            .bg(p.canvas)
            .child(div().w(px(240.)).flex_none().child(self.search.clone()))
            .child(
                div()
                    .w(px(300.))
                    .flex_shrink()
                    .min_w(px(160.))
                    .child(self.tags.clone()),
            )
            .child(
                self.button(
                    "apply",
                    "Apply",
                    vm::apply_enabled(&self.session),
                    UiAction::ApplyTags,
                    cx,
                )
                .when(editing, |b| b.primary())
                .when(!editing, |b| b.outline()),
            )
            .child(
                self.button("cancel-filter", "Cancel", editing, UiAction::CancelTags, cx)
                    .ghost(),
            )
            .children(error.map(|error| {
                let tip = error.clone();
                h_flex()
                    .id("filter-error")
                    .gap_1()
                    .max_w(px(280.))
                    .min_w_0()
                    .px_2()
                    .h(px(24.))
                    .rounded(px(6.))
                    .bg(p.role_soft(Role::Fail))
                    .text_color(p.fail)
                    .text_xs()
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .child(Icon::new(IconName::TriangleAlert).size_3())
                    .child(div().min_w_0().truncate().child(error))
            }))
            .child(div().flex_1())
            .child(
                self.button(
                    "run-selected",
                    "Run selected",
                    !active,
                    UiAction::RunSelected,
                    cx,
                )
                .primary()
                .icon(Glyph::Play)
                .tooltip("Review and run the selected tests (⌘↩)"),
            )
            .child(
                self.button(
                    "run-this",
                    "Run this",
                    !active && self.state.focused.is_some(),
                    UiAction::RunThis,
                    cx,
                )
                .outline()
                .icon(Glyph::PlayCircle)
                .tooltip("Run the focused test or group"),
            )
            .child(
                self.button(
                    "rerun-failed",
                    "Rerun failed",
                    !active,
                    UiAction::RerunFailed,
                    cx,
                )
                .outline()
                .icon(Glyph::Rerun)
                .when(has_failures && !active, |b| b.danger()),
            )
            .child(
                self.button("cancel-run", "Stop", active, UiAction::Cancel, cx)
                    .icon(Glyph::Stop)
                    .when(active, |b| b.danger())
                    .when(!active, |b| b.outline())
                    .tooltip("Stop the active run (⌘.)"),
            )
            .child(
                self.icon_button(
                    "refresh",
                    Glyph::Refresh,
                    "Rediscover the project (⌘R)",
                    !active && !self.session.refreshing(),
                    UiAction::Refresh,
                    cx,
                )
                .small(),
            )
    }

    // ── Explorer ─────────────────────────────────────────────────────────────

    fn render_explorer(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let total = self.session.project().tests.len();
        let matching = self.session.matching().len();
        let selected = self.session.selected().len();
        let rows = self.session.tree().visible().len();
        let list = if rows == 0 {
            empty_state(
                p,
                IconName::Search,
                "No tests match",
                "Adjust the search or tag expression.",
            )
            .into_any_element()
        } else {
            uniform_list(
                "tree",
                rows,
                cx.processor(|this, range: Range<usize>, _window, cx| {
                    let p = Palette::get(cx);
                    range
                        .filter_map(|ix| {
                            vm::tree_row(&this.session, &this.state, ix)
                                .map(|row| this.render_row(&p, ix, row, cx))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(self.tree_scroll.clone())
            .py_1()
            .size_full()
            .into_any_element()
        };
        panel(p)
            .child(
                panel_header(p, Glyph::ListResult.icon(), "Explorer")
                    .child(count_badge(
                        p,
                        if matching == total {
                            format!("{total}")
                        } else {
                            format!("{matching} / {total}")
                        },
                        None,
                    ))
                    .child(div().flex_1())
                    .child(self.icon_button(
                        "select-all",
                        Glyph::ListChecks,
                        "Select every matching test",
                        matching > 0,
                        UiAction::SelectAllMatching,
                        cx,
                    ))
                    .child(self.icon_button(
                        "clear-selection",
                        IconName::Close,
                        "Clear the selection",
                        selected > 0,
                        UiAction::ClearSelection,
                        cx,
                    ))
                    .child(self.icon_button(
                        "expand-all",
                        IconName::ChevronsUpDown,
                        "Expand every group",
                        true,
                        UiAction::ExpandAll,
                        cx,
                    ))
                    .child(self.icon_button(
                        "collapse-all",
                        IconName::Minus,
                        "Collapse every group",
                        true,
                        UiAction::CollapseAll,
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .flex_none()
                    .px_3()
                    .h(px(28.))
                    .gap_1()
                    .text_xs()
                    .text_color(p.muted)
                    .border_b_1()
                    .border_color(p.border)
                    .child(if selected == 0 {
                        "Nothing selected".to_string()
                    } else {
                        format!(
                            "{selected} selected · {} matching",
                            self.session.selected_matching()
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("scope")
                            .debug_selector(|| "scope".into())
                            .px_1p5()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(p.hover).text_color(p.text))
                            .tooltip(|window, cx| {
                                Tooltip::new("What Run selected runs — click to change")
                                    .build(window, cx)
                            })
                            .on_click(self.listener(UiAction::CycleScope, cx))
                            .child(format!("Scope: {}", self.session.scope())),
                    ),
            )
            .child(div().flex_1().min_h_0().child(list))
    }

    fn render_row(
        &self,
        p: &Palette,
        ix: usize,
        row: TreeRow,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let key = row.key.clone();
        let chevron = div()
            .id(("chevron", ix))
            .debug_selector({
                let key = key.clone();
                move || format!("chevron {key}")
            })
            .size(px(16.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .text_color(p.subtle)
            .when(row.expandable, |chevron| {
                chevron
                    .cursor_pointer()
                    .hover(|s| s.bg(p.hover).text_color(p.text))
                    .on_click(self.listener(UiAction::ToggleExpand { key: key.clone() }, cx))
                    .child(
                        Icon::new(if row.expanded {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .size_3p5(),
                    )
            });
        let checked = row.check != Check::Empty;
        let checkbox = div()
            .id(("checkbox", ix))
            .debug_selector({
                let key = key.clone();
                move || format!("checkbox {key}")
            })
            .size(px(15.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .border_1()
            .cursor_pointer()
            .when(checked, |c| c.bg(p.accent).border_color(p.accent))
            .when(!checked, |c| {
                c.border_color(p.border_strong)
                    .bg(p.raised)
                    .hover(|s| s.border_color(p.accent))
            })
            .text_color(p.on_accent)
            .on_click(self.listener(UiAction::ToggleCheckbox { key: key.clone() }, cx))
            .children(match row.check {
                Check::All => Some(Icon::new(IconName::Check).size(px(11.)).into_any_element()),
                Check::Partial => Some(
                    div()
                        .w(px(7.))
                        .h(px(2.))
                        .rounded_full()
                        .bg(p.on_accent)
                        .into_any_element(),
                ),
                Check::Empty => None,
            });
        let group = row.kind != NodeKind::Test;
        let count = group.then(|| {
            self.session
                .tree()
                .nodes()
                .iter()
                .find(|n| n.key == row.key)
                .map(|n| n.tests.len())
                .unwrap_or_default()
        });
        let running = row.role == Role::Running;
        div()
            .id(("row", ix))
            .debug_selector({
                let key = key.clone();
                move || format!("row {key}")
            })
            .flex()
            .items_center()
            .gap_1p5()
            .h(px(ROW_HEIGHT))
            .mx_1p5()
            .pl(px(6. + row.depth as f32 * 14.))
            .pr_2()
            .rounded(px(6.))
            .whitespace_nowrap()
            .cursor_pointer()
            .when(row.focused, |r| r.bg(p.accent_soft))
            .when(!row.focused, |r| r.hover(|s| s.bg(p.hover)))
            .on_click(self.listener(UiAction::ClickNode { key }, cx))
            .child(chevron)
            .child(checkbox)
            .child(status_dot(p.role(row.role), 8., running, ("row-dot", ix)))
            .when(group, |r| {
                r.child(
                    div().flex_none().text_color(p.subtle).child(
                        if row.kind == NodeKind::Directory {
                            Glyph::Folder.icon()
                        } else {
                            Glyph::FileCode.icon()
                        }
                        .size_3p5(),
                    ),
                )
            })
            .when(!row.code.is_empty(), |el| {
                el.child(
                    div()
                        .flex_none()
                        .px_1()
                        .rounded(px(4.))
                        .bg(p.sunken)
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_xs()
                        .text_color(p.muted)
                        .child(row.code),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(p.text)
                    .when(group, |t| t.font_weight(FontWeight::MEDIUM))
                    .child(row.title),
            )
            .children(count.map(|count| {
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(p.subtle)
                    .child(count.to_string())
            }))
    }

    // ── Dashboard ────────────────────────────────────────────────────────────

    fn render_dashboard(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let stats = vm::run_stats(&self.session, now);
        let run = self.session.run();
        let active = run.active();
        let verdict = self.session.viewed_verdict();
        let viewed = self.session.viewed();
        let keys = vm::test_keys(&self.session);
        let tiles = vm::test_tiles(&self.session, &keys);
        let role = vm::phase_role(&self.session);
        let (title, icon): (String, Icon) = match (run.phase, verdict) {
            (RunPhase::Launching, _) => {
                ("Starting Robot Framework…".into(), Glyph::Hourglass.icon())
            }
            (_, Verdict::Running) => ("Running".into(), Glyph::PlayCircle.icon()),
            (_, Verdict::Passed) => ("All tests passed".into(), Icon::new(IconName::CircleCheck)),
            (_, Verdict::Failed) => (
                format!("{} test{} failed", stats.failed, vm::plural(stats.failed)),
                Icon::new(IconName::CircleX),
            ),
            (_, Verdict::Cancelled) => ("Run cancelled".into(), Glyph::Stop.icon()),
            (_, Verdict::ExecutionError) => {
                ("Execution error".into(), Icon::new(IconName::TriangleAlert))
            }
            (_, Verdict::Idle) => ("Ready".into(), Glyph::Gauge.icon()),
        };
        let subtitle: AnyElement = if let Some((name, suite)) = vm::now_running(&self.session) {
            h_flex()
                .gap_1p5()
                .min_w_0()
                .child(div().text_color(p.subtle).child("Now running"))
                .child(
                    div()
                        .text_color(p.text)
                        .font_weight(FontWeight::MEDIUM)
                        .truncate()
                        .child(name),
                )
                .child(
                    div()
                        .text_color(p.subtle)
                        .truncate()
                        .child(format!("· {suite}")),
                )
                .into_any_element()
        } else if active {
            div()
                .text_color(p.muted)
                .child("Waiting for the first test…")
                .into_any_element()
        } else if verdict == Verdict::Idle {
            div()
                .text_color(p.muted)
                .child("Select tests in the explorer, then press Run selected.")
                .into_any_element()
        } else {
            let exit_code = match viewed {
                Some(entry) => entry.meta.as_ref().and_then(|meta| meta.exit_code),
                None => run.exit_code,
            };
            let exit = exit_code
                .map(|code| format!(" · exit {code}"))
                .unwrap_or_default();
            div()
                .text_color(p.muted)
                .child(format!(
                    "Finished in {}{exit}",
                    vm::duration_text(stats.elapsed)
                ))
                .into_any_element()
        };
        let artifacts = vm::artifacts(&self.session);
        let header = h_flex()
            .gap_3()
            .items_center()
            .child(
                div()
                    .size(px(40.))
                    .flex_none()
                    .rounded(px(10.))
                    .bg(p.role_soft(role))
                    .text_color(p.role(role))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon.size_5()),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .debug_selector(|| "dashboard-title".into())
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(title),
                    )
                    .child(div().text_sm().child(subtitle)),
            )
            .children(artifacts.map(|artifacts| {
                h_flex()
                    .gap_1()
                    .flex_none()
                    .when(self.log_view_available(), |row| {
                        row.child(
                            self.button(
                                "view-log",
                                "View log",
                                true,
                                UiAction::SelectTab(Tab::Log),
                                cx,
                            )
                            .primary()
                            .icon(IconName::Eye),
                        )
                    })
                    .child(open_button("open-log", "Log", &artifacts.log, cx))
                    .child(open_button("open-report", "Report", &artifacts.report, cx))
                    .child({
                        let dir = artifacts.dir.clone();
                        Button::new("reveal-artifacts")
                            .icon(Glyph::Folder)
                            .ghost()
                            .small()
                            .tooltip(SharedString::from(format!(
                                "Show {} in the file manager",
                                artifacts.dir.display()
                            )))
                            .on_click(move |_, _, cx| cx.reveal_path(&dir))
                    })
            }));
        let muted_if_zero = |value: usize, color: Hsla| if value == 0 { p.subtle } else { color };
        let time_caption = match stats.eta {
            Some(eta) => format!("≈ {} left", vm::duration_text(eta)),
            None if active => "estimating…".into(),
            None => "last run".into(),
        };
        let kpis = h_flex()
            .gap_3()
            .child(stat_card(
                p,
                "Passed",
                stats.passed.to_string(),
                muted_if_zero(stats.passed, p.pass),
                Some(p.pass),
                stats
                    .pass_rate
                    .map(|rate| format!("{:.0}% pass rate", rate * 100.))
                    .unwrap_or_else(|| "—".into()),
            ))
            .child(stat_card(
                p,
                "Failed",
                stats.failed.to_string(),
                muted_if_zero(stats.failed, p.fail),
                Some(p.fail),
                if stats.failed == 0 {
                    "none so far".into()
                } else {
                    "see Failures →".into()
                },
            ))
            .child(stat_card(
                p,
                "Skipped",
                stats.skipped.to_string(),
                muted_if_zero(stats.skipped, p.skip),
                Some(p.skip),
                String::new(),
            ))
            .child(stat_card(
                p,
                "Remaining",
                stats.remaining.to_string(),
                if stats.remaining == 0 {
                    p.subtle
                } else {
                    p.text
                },
                None,
                format!("of {} planned", stats.total),
            ))
            .child(stat_card(
                p,
                "Duration",
                if stats.total == 0 && !active {
                    "—".into()
                } else {
                    vm::duration_text(stats.elapsed)
                },
                p.text,
                Some(p.accent),
                time_caption,
            ));
        let progress = v_flex()
            .gap_1p5()
            .child(progress_bar(p, &stats, active))
            .child(
                h_flex()
                    .text_xs()
                    .text_color(p.muted)
                    .child(format!(
                        "{} of {} test{} finished",
                        stats.done,
                        stats.total,
                        vm::plural(stats.total)
                    ))
                    .child(div().flex_1())
                    .child(format!("{:.0}%", stats.fraction() * 100.)),
            );
        let older = vm::viewing_older(&self.session).map(|entry| {
            let merged = entry.merged_from().len();
            let ago = vm::entry_started(entry)
                .map(|at| format!(" · {}", vm::ago(at, std::time::SystemTime::now())))
                .unwrap_or_default();
            h_flex()
                .debug_selector(|| "viewing-older".into())
                .gap_2()
                .px_3()
                .py_2()
                .rounded(px(8.))
                .bg(p.accent_soft)
                .text_sm()
                .text_color(p.text)
                .child(Glyph::History.icon().size_4().text_color(p.accent))
                .child(div().flex_1().min_w_0().truncate().child(if merged > 0 {
                    format!(
                        "Viewing a merge of {merged} runs from {}{ago}",
                        vm::run_time_label(&entry.id)
                    )
                } else {
                    format!(
                        "Viewing the run from {}{ago}",
                        vm::run_time_label(&entry.id)
                    )
                }))
                .child(
                    self.button("show-latest", "Show latest", true, UiAction::ShowLatest, cx)
                        .outline(),
                )
        });
        let body = v_flex()
            .id("dashboard")
            .debug_selector(|| "dashboard".into())
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .gap_4()
            .children(older)
            .child(header)
            .child(kpis)
            .child(progress)
            .child(self.render_test_map(p, vm::tile_groups(&self.session, tiles), cx));
        panel(p).child(body)
    }

    fn render_test_map(
        &self,
        p: &Palette,
        groups: Vec<vm::TileGroup>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let legend = |label: &'static str, color: Hsla| {
            h_flex()
                .gap_1()
                .items_center()
                .child(div().size(px(8.)).rounded(px(2.)).bg(color))
                .child(label)
        };
        let header = h_flex()
            .gap_2()
            .items_center()
            .text_xs()
            .text_color(p.muted)
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .text_color(p.text)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(Glyph::Grid.icon().size_3p5().text_color(p.subtle))
                    .child("Test map"),
            )
            .child(self.render_map_switch(cx))
            .child(div().flex_1())
            .child(legend("passed", p.pass))
            .child(legend("failed", p.fail))
            .child(legend("skipped", p.skip))
            .child(legend("running", p.accent))
            .child(legend("pending", p.role_soft(Role::Idle)));
        let total: usize = groups.iter().map(|group| group.tiles.len()).sum();
        // Small plans get big, glanceable tiles; large ones stay compact.
        let (tile_size, tile_gap) = match total {
            0..=60 => (22., 5.),
            61..=300 => (16., 4.),
            _ => (12., 3.),
        };
        let grid: AnyElement = if groups.is_empty() {
            div()
                .py_6()
                .flex()
                .justify_center()
                .text_sm()
                .text_color(p.subtle)
                .child(match self.state.map_view {
                    vm::MapView::Families => "Each test of the run appears here, grouped by suite file, and lights up as it finishes.",
                    vm::MapView::Whole => "Each test of the run appears here, in execution order, and lights up as it finishes.",
                })
                .into_any_element()
        } else if self.state.map_view == vm::MapView::Whole {
            // The whole run as one grid; tile ids match the grouped view.
            div()
                .flex()
                .flex_wrap()
                .gap(px(tile_gap))
                .children(
                    groups
                        .into_iter()
                        .flat_map(|group| group.tiles)
                        .take(MAX_TILES)
                        .enumerate()
                        .map(|(ix, tile)| self.render_tile(p, ix, tile, tile_size, cx)),
                )
                .when(total > MAX_TILES, |grid| {
                    grid.child(
                        div()
                            .text_xs()
                            .text_color(p.subtle)
                            .child(format!("+{} more", total - MAX_TILES)),
                    )
                })
                .into_any_element()
        } else {
            // One row per suite file: its name, progress and verdict on the
            // left, its tests as tiles on the right. `ix` stays global so
            // every tile keeps a stable id across groups.
            let mut ix = 0;
            let mut rows = Vec::with_capacity(groups.len());
            for (group_ix, group) in groups.into_iter().enumerate() {
                if ix >= MAX_TILES {
                    break;
                }
                let size = group.tiles.len();
                let counts = {
                    let mut parts = vec![format!("{}/{}", group.done(), size)];
                    if group.failed > 0 {
                        parts.push(format!("{} failed", group.failed));
                    }
                    if group.skipped > 0 {
                        parts.push(format!("{} skipped", group.skipped));
                    }
                    parts.join(" · ")
                };
                let root = &self.session.project().root;
                let path = SharedString::from(
                    group
                        .path
                        .strip_prefix(root)
                        .unwrap_or(&group.path)
                        .display()
                        .to_string(),
                );
                let label = v_flex()
                    .id(("suite-group", group_ix))
                    .debug_selector(move || format!("suite group {group_ix}"))
                    .flex_none()
                    .w(px(220.))
                    .gap_1()
                    .tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx))
                    .child(
                        h_flex()
                            .gap_1p5()
                            .min_w_0()
                            .child(status_dot(
                                p.role(group.role),
                                7.,
                                group.role == Role::Running,
                                ("group-dot", group_ix),
                            ))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.text)
                                    .child(group.name.clone()),
                            ),
                    )
                    .child(
                        div()
                            .pl(px(13.))
                            .text_xs()
                            .text_color(if group.failed > 0 { p.fail } else { p.muted })
                            .child(counts),
                    )
                    .child(div().ml(px(13.)).child(group_bar(p, &group)));
                let tiles = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .gap(px(tile_gap))
                    .children(group.tiles.into_iter().filter_map(|tile| {
                        let tile_ix = ix;
                        ix += 1;
                        (tile_ix < MAX_TILES)
                            .then(|| self.render_tile(p, tile_ix, tile, tile_size, cx))
                    }));
                rows.push(
                    h_flex()
                        .items_start()
                        .gap_3()
                        .py_1p5()
                        .when(group_ix > 0, |row| row.border_t_1().border_color(p.border))
                        .child(label)
                        .child(tiles),
                );
            }
            v_flex()
                .children(rows)
                .when(total > MAX_TILES, |grid| {
                    grid.child(
                        div()
                            .text_xs()
                            .text_color(p.subtle)
                            .child(format!("+{} more", total - MAX_TILES)),
                    )
                })
                .into_any_element()
        };
        v_flex()
            .gap_2p5()
            .p_3()
            .rounded(px(10.))
            .bg(p.sunken)
            .border_1()
            .border_color(p.border)
            .child(header)
            .child(grid)
    }

    /// "By family | Whole suite": how the test map lays out its tiles.
    fn render_map_switch(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let option =
            |id: &'static str, label: &'static str, view: vm::MapView, cx: &mut Context<Self>| {
                let selected = self.state.map_view == view;
                Button::new(id)
                    .debug_selector(move || id.to_string())
                    .label(label)
                    .xsmall()
                    .when(selected, |b| b.primary())
                    .when(!selected, |b| b.ghost())
                    .on_click(self.listener(UiAction::SetMapView(view), cx))
            };
        h_flex()
            .ml_2()
            .gap_0p5()
            .child(option(
                "map-families",
                "By family",
                vm::MapView::Families,
                cx,
            ))
            .child(option("map-whole", "Whole suite", vm::MapView::Whole, cx))
    }

    fn render_tile(
        &self,
        p: &Palette,
        ix: usize,
        tile: vm::Tile,
        tile_size: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let color = match tile.role {
            Role::Idle => p.role_soft(Role::Idle),
            role => p.role(role),
        };
        let name = tile.name.clone();
        let base = div()
            .id(("tile", ix))
            .debug_selector(move || format!("tile {ix}"))
            .size(px(tile_size))
            .rounded(px(tile_size / 4.))
            .bg(color)
            .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
            .when_some(tile.key, |t, key| {
                t.cursor_pointer()
                    .hover(|s| s.border_1().border_color(p.text))
                    .on_click(self.reveal(key, cx))
            });
        if tile.role == Role::Running {
            base.with_animation(
                ("tile-pulse", ix),
                Animation::new(Duration::from_millis(1100))
                    .repeat()
                    .with_easing(pulsating_between(0.35, 1.)),
                |tile, delta| tile.opacity(delta),
            )
            .into_any_element()
        } else {
            base.into_any_element()
        }
    }

    // ── Details / Console / Results ──────────────────────────────────────────

    fn render_tabs(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.state.tab;
        let lines = self.session.run().logs.len();
        let results = vm::shown_results(&self.session).len();
        let runs = self.session.history().len();
        let log_tab = self.log_view_available();
        let weak = cx.entity().downgrade();
        let tabs = TabBar::new("pane-tabs")
            .underline()
            .small()
            .px_2()
            .selected_index(match tab {
                Tab::Source => 0,
                Tab::Output => 1,
                Tab::Results => 2,
                Tab::History => 3,
                Tab::Log => 4,
            })
            .on_click(move |index, window, cx| {
                let tab = match index {
                    0 => Tab::Source,
                    1 => Tab::Output,
                    2 => Tab::Results,
                    3 => Tab::History,
                    _ => Tab::Log,
                };
                weak.update(cx, |this, cx| {
                    this.act(UiAction::SelectTab(tab), window, cx)
                })
                .ok();
            })
            .child(
                TabItem::new()
                    .label("Details")
                    .prefix(Glyph::FileCode.icon().size_3p5().ml_2()),
            )
            .child(
                TabItem::new()
                    .label("Console")
                    .prefix(Glyph::Terminal.icon().size_3p5().ml_2())
                    .when(lines > 0, |t| {
                        t.suffix(count_badge(p, lines.to_string(), None).mr_2())
                    }),
            )
            .child(
                TabItem::new()
                    .label("Results")
                    .prefix(Glyph::ListResult.icon().size_3p5().ml_2())
                    .when(results > 0, |t| {
                        t.suffix(count_badge(p, results.to_string(), None).mr_2())
                    }),
            )
            .child(
                TabItem::new()
                    .label("History")
                    .prefix(Glyph::History.icon().size_3p5().ml_2())
                    .when(runs > 0, |t| {
                        t.suffix(count_badge(p, runs.to_string(), None).mr_2())
                    }),
            )
            .when(log_tab, |bar| {
                bar.child(
                    TabItem::new()
                        .label("Log")
                        .prefix(Icon::new(IconName::Globe).size_3p5().ml_2()),
                )
            })
            .suffix(self.render_pane_size(cx));
        let body = match tab {
            Tab::Source => self.render_details(p, cx).into_any_element(),
            Tab::Output => self.render_console(p, cx).into_any_element(),
            Tab::Results => self.render_results(p, cx).into_any_element(),
            Tab::History => self.render_history(p, cx).into_any_element(),
            Tab::Log => self.render_log(p, cx).into_any_element(),
        };
        panel(p)
            .child(tabs)
            .child(div().flex_1().min_h_0().child(body))
    }

    /// The pane's size buttons, at the right of its tab bar.
    fn render_pane_size(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = self.state.pane;
        let tall = pane == PaneSize::Tall;
        let full = pane == PaneSize::Full;
        h_flex()
            .gap_0p5()
            .pr_2()
            .child(
                self.icon_button(
                    "pane-tall",
                    if tall {
                        IconName::PanelBottom
                    } else {
                        IconName::PanelBottomOpen
                    },
                    if tall {
                        "Show the dashboard again"
                    } else {
                        "Fold the dashboard away (⌘⇧↩ cycles sizes)"
                    },
                    true,
                    UiAction::TogglePane(PaneSize::Tall),
                    cx,
                )
                .when(tall, |b| b.selected(true)),
            )
            .child(
                self.icon_button(
                    "pane-full",
                    if full {
                        IconName::Minimize
                    } else {
                        IconName::Maximize
                    },
                    if full {
                        "Restore the layout"
                    } else {
                        "Fill the window (⌘⇧↩ cycles sizes)"
                    },
                    true,
                    UiAction::TogglePane(PaneSize::Full),
                    cx,
                )
                .when(full, |b| b.selected(true)),
            )
    }

    fn render_history(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = vm::history_rows(&self.session, &self.state, std::time::SystemTime::now());
        let marked = self.state.marked_runs.len();
        let active = self.session.run().active();
        let toolbar = h_flex()
            .flex_none()
            .gap_1p5()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(p.border)
            .text_xs()
            .child(
                div()
                    .text_color(if marked > 0 { p.text } else { p.subtle })
                    .child(if marked > 0 {
                        format!("{marked} run{} checked", vm::plural(marked))
                    } else {
                        "Check runs to merge or delete them".into()
                    }),
            )
            .child(div().flex_1())
            .child(
                self.button(
                    "merge-runs",
                    "Merge",
                    marked >= 2 && !active,
                    UiAction::MergeMarked,
                    cx,
                )
                .primary()
                .icon(Glyph::Merge)
                .tooltip("Combine the checked runs with rebot --merge; later runs replace earlier results"),
            )
            .child(
                self.button(
                    "delete-runs",
                    "Delete",
                    marked > 0,
                    UiAction::DeleteMarked,
                    cx,
                )
                .outline()
                .icon(IconName::Delete),
            )
            .when(marked > 0, |bar| {
                bar.child(self.icon_button(
                    "clear-run-marks",
                    IconName::Close,
                    "Uncheck every run",
                    true,
                    UiAction::ClearRunMarks,
                    cx,
                ))
            })
            .child(div().w(px(1.)).h(px(16.)).bg(p.border))
            .child(self.icon_button(
                "reset-results",
                IconName::Undo2,
                "Clear the shown results",
                !active && !self.session.results_reset(),
                UiAction::ResetResults,
                cx,
            ))
            .child(self.icon_button(
                "refresh-history",
                Glyph::Refresh,
                "Read the history directory again",
                true,
                UiAction::RefreshHistory,
                cx,
            ));
        let list: AnyElement = if rows.is_empty() {
            empty_state(
                p,
                Glyph::History,
                "No runs yet",
                "Every run is kept here with its log and report, ready to view again or merge.",
            )
            .into_any_element()
        } else {
            v_flex()
                .id("history")
                .debug_selector(|| "history".into())
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_2()
                .gap_1()
                .children({
                    let mut items = Vec::with_capacity(rows.len());
                    for (ix, row) in rows.into_iter().enumerate() {
                        items.push(
                            self.render_history_row(p, ix, row, active, cx)
                                .into_any_element(),
                        );
                    }
                    items
                })
                .into_any_element()
        };
        v_flex().size_full().child(toolbar).child(list)
    }

    fn render_history_row(
        &self,
        p: &Palette,
        ix: usize,
        row: vm::HistoryRow,
        active: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let badge = vm::verdict_badge(row.verdict);
        let role = badge.map_or(Role::Idle, |(_, role)| role);
        let id = row.id.clone();
        let checkbox = {
            let id = row.id.clone();
            div()
                .id(("run-mark", ix))
                .debug_selector(move || format!("run mark {ix}"))
                .size(px(16.))
                .flex_none()
                .rounded(px(4.))
                .border_1()
                .border_color(if row.marked {
                    p.accent
                } else {
                    p.border_strong
                })
                .when(row.marked, |c| c.bg(p.accent))
                .flex()
                .items_center()
                .justify_center()
                .text_color(p.on_accent)
                .cursor_pointer()
                .when(row.marked, |c| c.child(Icon::new(IconName::Check).size_3()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.act(UiAction::ToggleRunMark(id.clone()), window, cx);
                }))
        };
        let pin = {
            let id = row.id.clone();
            Button::new(("run-pin", ix))
                .icon(Glyph::Pin)
                .ghost()
                .xsmall()
                .when(row.pinned, |b| b.text_color(p.accent))
                .when(!row.pinned, |b| b.text_color(p.subtle))
                .tooltip(if row.pinned {
                    "Pinned: kept however many runs follow"
                } else {
                    "Pin: keep this run when older runs are pruned"
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.act(UiAction::TogglePin(id.clone()), window, cx);
                }))
        };
        let open_log = row.log.clone().map(|log| {
            let url = format!("file://{}", log.display());
            Button::new(("run-log", ix))
                .icon(IconName::ExternalLink)
                .ghost()
                .xsmall()
                .text_color(p.subtle)
                .tooltip("Open log.html in the browser")
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.open_url(&url);
                })
        });
        let counts = row.counts.map(|c| counts_chips(p, c));
        let title = if row.about.is_empty() {
            "Run".to_string()
        } else {
            row.about.clone()
        };
        h_flex()
            .id(("run", ix))
            .debug_selector(move || format!("run {ix}"))
            .gap_2p5()
            .px_2p5()
            .py_2()
            .rounded(px(8.))
            .border_1()
            .border_color(if row.viewed {
                p.accent
            } else {
                gpui::transparent_black()
            })
            .when(row.viewed, |r| r.bg(p.accent_soft))
            .when(!row.viewed, |r| r.hover(|s| s.bg(p.hover)))
            .when(row.broken.is_none() && !active, |r| {
                r.cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(UiAction::ViewRun(id.clone()), window, cx);
                    }))
            })
            .child(checkbox)
            .child(
                div()
                    .size(px(28.))
                    .flex_none()
                    .rounded(px(7.))
                    .bg(p.role_soft(role))
                    .text_color(if role == Role::Idle {
                        p.muted
                    } else {
                        p.role(role)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if row.merged > 0 {
                        Glyph::Merge.icon().size_3p5()
                    } else {
                        match role {
                            Role::Pass => Icon::new(IconName::CircleCheck).size_3p5(),
                            Role::Fail => Icon::new(IconName::CircleX).size_3p5(),
                            Role::Skip => Glyph::Stop.icon().size_3p5(),
                            _ => Glyph::Clock.icon().size_3p5(),
                        }
                    }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.text)
                                    .child(title),
                            )
                            .children(badge.map(|(word, role)| {
                                count_badge(p, word, Some(role)).font_weight(FontWeight::BOLD)
                            }))
                            .when(row.viewed, |r| r.child(count_badge(p, "SHOWN", None))),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .text_xs()
                            .text_color(p.subtle)
                            .child(row.when.clone())
                            .when(!row.ago.is_empty(), |r| r.child(format!("· {}", row.ago)))
                            .children(row.elapsed.clone().map(|e| format!("· {e}")))
                            .children(row.environment.clone().map(|e| format!("· {e}"))),
                    )
                    .children(
                        row.broken
                            .clone()
                            .map(|why| div().text_xs().text_color(p.fail).truncate().child(why)),
                    ),
            )
            .children(counts)
            .child(pin)
            .children(open_log)
    }

    fn render_delete(&self, p: &Palette, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (ids, losing) = vm::delete_prompt(&self.session)?;
        let count = ids.len();
        let sheet = sheet(p, "delete-sheet")
            .w(px(500.))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .size(px(28.))
                            .rounded(px(8.))
                            .bg(p.role_soft(Role::Fail))
                            .text_color(p.fail)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(IconName::Delete).size_4()),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("Delete {count} run{}?", vm::plural(count))),
                    ),
            )
            .child(div().text_color(p.muted).child(
                "Their directories, with output.xml, log and report, are removed from disk.",
            ))
            .child(
                v_flex().gap_0p5().text_sm().children(
                    ids.iter()
                        .take(8)
                        .map(|id| div().text_color(p.text).child(vm::run_time_label(id))),
                ),
            )
            .when(count > 8, |s| {
                s.child(
                    div()
                        .text_xs()
                        .text_color(p.subtle)
                        .child(format!("and {} more", count - 8)),
                )
            })
            .when(!losing.is_empty(), |s| {
                s.child(
                    h_flex()
                        .gap_2()
                        .p_3()
                        .rounded(px(8.))
                        .bg(p.role_soft(Role::Skip))
                        .text_color(p.skip)
                        .text_sm()
                        .child(Icon::new(IconName::TriangleAlert).size_4())
                        .child(format!(
                            "{} merged run{} lose{} a source",
                            losing.len(),
                            vm::plural(losing.len()),
                            if losing.len() == 1 { "s" } else { "" }
                        )),
                )
            })
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .child(
                        self.button("delete-keep", "Keep", true, UiAction::DismissDelete, cx)
                            .ghost(),
                    )
                    .child(
                        self.button(
                            "delete-confirm",
                            "Delete",
                            true,
                            UiAction::ConfirmDelete,
                            cx,
                        )
                        .danger()
                        .icon(IconName::Delete),
                    ),
            );
        Some(overlay(cx.theme().overlay, sheet))
    }

    /// Whether the Log tab can show log.html inside the window.
    fn log_view_available(&self) -> bool {
        log_view::SUPPORTED && vm::artifacts(&self.session).is_some_and(|a| a.log.exists())
    }

    /// The page the Log tab should show, when there is one.
    fn log_target(&self) -> Option<std::path::PathBuf> {
        let artifacts = vm::artifacts(&self.session)?;
        let path = match self.log_page {
            Page::Log => artifacts.log,
            Page::Report => artifacts.report,
        };
        path.exists().then_some(path)
    }

    fn render_log(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let target = self.log_target();
        let page_button =
            |id: &'static str, label: &'static str, page: Page, cx: &mut Context<Self>| {
                Button::new(id)
                    .debug_selector(move || id.to_string())
                    .label(label)
                    .xsmall()
                    .when(self.log_page == page, |b| b.primary())
                    .when(self.log_page != page, |b| b.ghost())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.log_page = page;
                        cx.notify();
                    }))
            };
        let toolbar = h_flex()
            .flex_none()
            .gap_1()
            .px_3()
            .py_1p5()
            .border_b_1()
            .border_color(p.border)
            .child(page_button("log-page-log", "Log", Page::Log, cx))
            .child(page_button("log-page-report", "Report", Page::Report, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px_2()
                    .truncate()
                    .text_xs()
                    .text_color(p.subtle)
                    .children(target.as_ref().map(|path| path.display().to_string())),
            )
            .child(
                Button::new("log-reload")
                    .icon(Glyph::Refresh)
                    .ghost()
                    .xsmall()
                    .tooltip("Reload the page")
                    .on_click(cx.listener(|this, _, _, cx| this.log_view.reload(cx))),
            )
            .children(target.as_ref().map(|path| {
                let url = log_view::file_url(path);
                Button::new("log-browser")
                    .icon(IconName::ExternalLink)
                    .ghost()
                    .xsmall()
                    .tooltip("Open in the browser")
                    .on_click(move |_, _, cx| cx.open_url(&url))
            }));
        let body: AnyElement = match (self.log_view.error(), self.log_view.element()) {
            (Some(error), _) => empty_state(
                p,
                IconName::TriangleAlert,
                "Cannot show the page here",
                "The system webview is not available; use Open in the browser.",
            )
            .child(div().text_xs().text_color(p.subtle).child(error.to_owned()))
            .into_any_element(),
            (None, Some(element)) if target.is_some() => element,
            _ => empty_state(
                p,
                Glyph::FileCode,
                "No log yet",
                "Robot writes log.html when a run finishes; it opens here.",
            )
            .into_any_element(),
        };
        v_flex()
            .debug_selector(|| "log-view".into())
            .size_full()
            .child(toolbar)
            .child(div().flex_1().min_h_0().px_1().pb_2().child(body))
    }

    fn render_details(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let body = div().id("source").size_full().overflow_y_scroll().p_4();
        let Some(node) = vm::focused_node(&self.session, &self.state) else {
            return body.child(empty_state(
                p,
                IconName::Inbox,
                "Nothing focused",
                "Click a test or suite in the explorer to see its details.",
            ));
        };
        let Some(index) = vm::focused_test(&self.session, &self.state) else {
            return body.child(self.render_group_details(p, node));
        };
        let project = self.session.project();
        let test = &project.tests[index];
        let role = vm::status_role(
            self.session.status_of(index),
            self.session.running_test() == Some(index),
        );
        let message = self
            .session
            .run()
            .result_by_id
            .get(&test.id)
            .map(|&i| self.session.run().results[i].message.clone())
            .filter(|m| !m.is_empty());
        let mono = cx.theme().mono_font_family.clone();
        let meta = [
            ("Setup", test.setup.clone()),
            ("Teardown", test.teardown.clone()),
            ("Timeout", test.timeout.clone()),
            ("Template", test.template.clone()),
        ];
        let first = test.start_line;
        body.child(
            v_flex()
                .gap_3()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_lg()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .child(test.name.clone()),
                        )
                        .child(role_badge(p, role)),
                )
                .child(
                    h_flex()
                        .gap_1p5()
                        .text_sm()
                        .text_color(p.muted)
                        .child(Glyph::FileCode.icon().size_3p5())
                        .child(format!(
                            "{} · {}:{}",
                            test.suite_name,
                            project.relative(&test.path).display(),
                            test.start_line
                        )),
                )
                .when(!test.tags.is_empty(), |d| {
                    d.child(
                        h_flex()
                            .flex_wrap()
                            .gap_1p5()
                            .children(test.tags.iter().map(|tag| {
                                h_flex()
                                    .gap_1()
                                    .px_2()
                                    .h(px(20.))
                                    .rounded_full()
                                    .bg(p.accent_soft)
                                    .text_color(p.accent)
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(Glyph::Tag.icon().size_3())
                                    .child(tag.clone())
                            })),
                    )
                })
                .children(message.map(|message| {
                    v_flex()
                        .gap_1()
                        .p_3()
                        .rounded(px(8.))
                        .bg(p.role_soft(Role::Fail))
                        .border_1()
                        .border_color(p.fail.opacity(0.35))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.fail)
                                .child("FAILURE MESSAGE"),
                        )
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.text)
                                .child(message),
                        )
                }))
                .when(!test.documentation.is_empty(), |d| {
                    d.child(div().text_color(p.text).child(test.documentation.clone()))
                })
                .when(meta.iter().any(|(_, v)| v.is_some()), |d| {
                    d.child(v_flex().gap_1().children(meta.into_iter().filter_map(
                        |(label, value)| {
                            Some(
                                h_flex()
                                    .gap_2()
                                    .text_sm()
                                    .child(div().w(px(80.)).text_color(p.subtle).child(label))
                                    .child(div().text_color(p.text).child(value?)),
                            )
                        },
                    )))
                })
                .child(
                    div()
                        .p_3()
                        .rounded(px(8.))
                        .bg(p.sunken)
                        .border_1()
                        .border_color(p.border)
                        .font_family(mono)
                        .text_xs()
                        .children(test.source.lines().enumerate().map(|(i, line)| {
                            h_flex()
                                .gap_3()
                                .whitespace_nowrap()
                                .child(
                                    div()
                                        .w(px(32.))
                                        .flex_none()
                                        .text_right()
                                        .text_color(p.subtle)
                                        .child(format!("{}", first + i)),
                                )
                                .child(div().text_color(p.text).child(line.to_string()))
                        })),
                ),
        )
    }

    fn render_group_details(&self, p: &Palette, node: &Node) -> impl IntoElement {
        let running = self.session.running_test();
        let mut counts = [0usize; 5];
        for &test in &node.tests {
            let index = match vm::status_role(self.session.status_of(test), running == Some(test)) {
                Role::Pass => 0,
                Role::Fail => 1,
                Role::Skip => 2,
                Role::Running => 3,
                Role::Idle => 4,
            };
            counts[index] += 1;
        }
        let tests = node.tests.len();
        let selected = self.session.selected_in(node);
        let kind = match node.kind {
            NodeKind::Directory => "Directory",
            NodeKind::Suite => "Suite",
            NodeKind::Test => "Test",
        };
        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .gap_0p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.subtle)
                            .child(kind.to_uppercase()),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(node.label.clone()),
                    ),
            )
            .child(div().text_color(p.muted).child(format!(
                "{tests} test{} · {selected} selected",
                vm::plural(tests)
            )))
            .child(
                h_flex()
                    .h(px(8.))
                    .w_full()
                    .rounded_full()
                    .overflow_hidden()
                    .bg(p.role_soft(Role::Idle))
                    .children(
                        [
                            (counts[0], p.pass),
                            (counts[1], p.fail),
                            (counts[2], p.skip),
                            (counts[3], p.accent),
                        ]
                        .into_iter()
                        .filter(|(n, _)| *n > 0)
                        .map(|(n, color)| {
                            div()
                                .h_full()
                                .w(relative(n as f32 / tests.max(1) as f32))
                                .bg(color)
                        }),
                    ),
            )
            .child(
                h_flex().gap_4().text_sm().children(
                    [
                        ("passed", counts[0], p.pass),
                        ("failed", counts[1], p.fail),
                        ("skipped", counts[2], p.skip),
                        ("running", counts[3], p.accent),
                        ("not run", counts[4], p.subtle),
                    ]
                    .into_iter()
                    .map(|(label, n, color)| {
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(div().size(px(8.)).rounded_full().bg(color))
                            .child(
                                div()
                                    .text_color(p.text)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(n.to_string()),
                            )
                            .child(div().text_color(p.muted).child(label))
                    }),
                ),
            )
    }

    fn render_console(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let run = self.session.run();
        let lines = Console::new(run).len();
        let mono = cx.theme().mono_font_family.clone();
        if lines == 0 {
            let (title, hint) = if run.active() {
                (
                    "Waiting for Robot Framework…",
                    "Output streams here as soon as Robot prints its first line.",
                )
            } else {
                (
                    "No output yet",
                    "Robot Framework's console streams here while a run is active.",
                )
            };
            return div()
                .size_full()
                .bg(p.sunken)
                .child(empty_state(p, Glyph::Terminal, title, hint))
                .into_any_element();
        }
        let following = console_at_bottom(&self.log_scroll);
        let list = uniform_list(
            "output",
            lines,
            cx.processor(|this, range: Range<usize>, _window, cx| {
                let p = Palette::get(cx);
                let run = this.session.run();
                let active = run.active();
                let console = Console::new(run);
                range
                    .filter_map(|ix| Some((ix, console.row(ix)?)))
                    .map(|(ix, row)| console_row(&p, ix, row, active))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.log_scroll.clone())
        .pt_2()
        // Room under the last line for the floating buttons.
        .pb(px(44.))
        .font_family(mono)
        .text_xs()
        .size_full();
        let copy = Button::new("copy-console")
            .icon(IconName::Copy)
            .ghost()
            .small()
            .tooltip("Copy the console")
            .on_click(cx.listener(|this, _, _, cx| {
                let text = Console::new(this.session.run()).text();
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                this.notice = "Console copied to the clipboard".into();
                cx.notify();
            }));
        let latest = (!following).then(|| {
            Button::new("console-latest")
                .label("Latest")
                .icon(IconName::ArrowDown)
                .primary()
                .small()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.log_scroll
                        .scroll_to_item(lines.saturating_sub(1), ScrollStrategy::Bottom);
                    cx.notify();
                }))
        });
        div()
            .id("console")
            .debug_selector(|| "console".into())
            .relative()
            .size_full()
            .bg(p.sunken)
            // Scrolling decides whether the tail is followed; redraw for the button.
            .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
            .child(list)
            .child(
                h_flex()
                    .absolute()
                    .bottom_3()
                    .right_4()
                    .gap_1p5()
                    .children(latest.map(|button| div().shadow_md().rounded(px(7.)).child(button)))
                    .child(
                        div()
                            .rounded(px(7.))
                            .bg(p.raised)
                            .border_1()
                            .border_color(p.border)
                            .child(copy),
                    ),
            )
            .into_any_element()
    }

    fn render_results(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = vm::result_rows(&self.session);
        let error = self.session.run().result_error.clone();
        let keys = vm::test_keys(&self.session);
        let mono = cx.theme().mono_font_family.clone();
        div()
            .id("results")
            .size_full()
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_1()
            .children(error.map(|error| {
                h_flex()
                    .gap_2()
                    .p_3()
                    .rounded(px(8.))
                    .bg(p.role_soft(Role::Fail))
                    .text_color(p.fail)
                    .child(Icon::new(IconName::TriangleAlert).size_4())
                    .child(error)
            }))
            .when(rows.is_empty(), |list| {
                list.child(empty_state(
                    p,
                    Glyph::ListResult,
                    "No results yet",
                    "Final statuses from output.xml appear here when a run finishes.",
                ))
            })
            .children(rows.into_iter().enumerate().map(|(index, row)| {
                let key = self
                    .session
                    .result_test_id(index)
                    .and_then(|id| self.session.project().tests.iter().position(|t| t.id == id))
                    .and_then(|test| keys.get(&test).cloned());
                v_flex()
                    .id(("result", index))
                    .gap_1()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .hover(|s| s.bg(p.hover))
                    .when_some(key, |r, key| {
                        r.cursor_pointer().on_click(self.reveal(key, cx))
                    })
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(role_badge(p, row.role))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(p.text)
                                    .child(row.name),
                            ),
                    )
                    .when(!row.message.is_empty(), |el| {
                        el.child(
                            div()
                                .pl(px(54.))
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.muted)
                                .line_clamp(3)
                                .child(row.message),
                        )
                    })
            }))
    }

    // ── Failures feed ────────────────────────────────────────────────────────

    fn render_failures(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let keys = vm::test_keys(&self.session);
        let failures = vm::failures(&self.session, &keys);
        let run = self.session.run();
        let ran = run.active() || run.last_plan.is_some() || !run.results.is_empty();
        let mono = cx.theme().mono_font_family.clone();
        let body: AnyElement = if failures.is_empty() {
            if ran {
                empty_state(
                    p,
                    IconName::CircleCheck,
                    "No failures",
                    if run.active() {
                        "So far, so good."
                    } else {
                        "Every finished test passed or was skipped."
                    },
                )
                .text_color(p.pass)
                .into_any_element()
            } else {
                empty_state(
                    p,
                    IconName::CircleX,
                    "Failures land here",
                    "Keep this window open on a second monitor and failing tests appear as they happen.",
                )
                .into_any_element()
            }
        } else {
            v_flex()
                .gap_2()
                .children(failures.into_iter().enumerate().map(|(ix, failure)| {
                    h_flex()
                        .id(("failure", ix))
                        .debug_selector(move || format!("failure {ix}"))
                        .relative()
                        .items_start()
                        .p_2p5()
                        .pl(px(16.))
                        .rounded(px(8.))
                        .bg(p.raised)
                        .border_1()
                        .border_color(p.border)
                        .hover(|s| s.border_color(p.fail.opacity(0.6)))
                        .when_some(failure.key, |f, key| {
                            f.cursor_pointer().on_click(self.reveal(key, cx))
                        })
                        .child(
                            div()
                                .absolute()
                                .left(px(6.))
                                .top(px(8.))
                                .bottom(px(8.))
                                .w(px(3.))
                                .rounded_full()
                                .bg(p.fail),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .truncate()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.text)
                                        .child(failure.name),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .text_color(p.muted)
                                        .child(failure.suite),
                                )
                                .when(!failure.message.is_empty(), |f| {
                                    f.child(
                                        div()
                                            .mt_1()
                                            .font_family(mono.clone())
                                            .text_xs()
                                            .text_color(p.fail)
                                            .line_clamp(4)
                                            .child(failure.message),
                                    )
                                }),
                        )
                }))
                .into_any_element()
        };
        let count = vm::failures(&self.session, &keys).len();
        panel(p)
            .child(
                panel_header(p, Icon::new(IconName::CircleX), "Failures")
                    .child(count_badge(
                        p,
                        count.to_string(),
                        (count > 0).then_some(Role::Fail),
                    ))
                    .child(div().flex_1())
                    .child(self.icon_button(
                        "rerun-failed-panel",
                        Glyph::Rerun,
                        "Rerun the failed tests",
                        !run.active() && count > 0,
                        UiAction::RerunFailed,
                        cx,
                    )),
            )
            .child(
                div()
                    .id("failures")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_2()
                    .child(body),
            )
    }

    // ── Status bar and sheets ────────────────────────────────────────────────

    fn render_status(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let project = self.session.project();
        let warnings = project.warnings.clone();
        let role = vm::phase_role(&self.session);
        let mono = cx.theme().mono_font_family.clone();
        h_flex()
            .flex_none()
            .h(px(26.))
            .gap_3()
            .px_3()
            .items_center()
            .bg(p.canvas)
            .border_t_1()
            .border_color(p.border)
            .text_xs()
            .text_color(p.muted)
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .text_color(p.role(role))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(div().size(px(6.)).rounded_full().bg(p.role(role)))
                    .child(vm::phase_text(&self.session)),
            )
            .child(
                div()
                    .font_family(mono)
                    .child(vm::progress_text(&self.session, Instant::now())),
            )
            .child(
                div()
                    .debug_selector(|| "notice".into())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(p.text)
                    .child(self.notice.clone()),
            )
            .when(!warnings.is_empty(), |bar| {
                let count = warnings.len();
                let text = warnings.join("\n");
                bar.child(
                    h_flex()
                        .id("warnings")
                        .gap_1()
                        .items_center()
                        .text_color(p.skip)
                        .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
                        .child(Icon::new(IconName::TriangleAlert).size_3())
                        .child(format!("{count} warning{}", vm::plural(count))),
                )
            })
            .child(format!(
                "{} tests · {} suites",
                project.tests.len(),
                project.suites.len()
            ))
    }

    fn render_review(&self, p: &Palette, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let view = vm::review_view(self.session.review()?);
        let can_run = view.command.is_some();
        let mono = cx.theme().mono_font_family.clone();
        let sheet = sheet(p, "review-sheet")
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .size(px(28.))
                            .rounded(px(8.))
                            .bg(p.accent_soft)
                            .text_color(p.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Glyph::Play.icon().size_4()),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(view.title),
                    ),
            )
            .child(
                h_flex().gap_2().children(
                    view.lines
                        .into_iter()
                        .map(|line| count_badge(p, line, None)),
                ),
            )
            .when(!view.sources.is_empty(), |sheet| {
                sheet.child(
                    v_flex()
                        .debug_selector(|| "merge-sources".into())
                        .gap_1()
                        .children(view.sources.iter().enumerate().map(|(at, id)| {
                            let entry = self.session.history_entry(id);
                            let counts = entry.and_then(vm::entry_counts);
                            h_flex()
                                .gap_2()
                                .text_sm()
                                .child(
                                    div()
                                        .w(px(18.))
                                        .text_color(p.subtle)
                                        .child(format!("{}", at + 1)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .text_color(p.text)
                                        .child(vm::run_time_label(id)),
                                )
                                .children(counts.map(|c| counts_chips(p, c)))
                        })),
                )
            })
            .children(view.command.map(|command| {
                div()
                    .debug_selector(|| "review-command".into())
                    .p_3()
                    .bg(p.sunken)
                    .border_1()
                    .border_color(p.border)
                    .rounded(px(8.))
                    .font_family(mono)
                    .text_xs()
                    .text_color(p.text)
                    .child(command)
            }))
            .children(view.blocked.map(|why| {
                h_flex()
                    .gap_2()
                    .p_3()
                    .rounded(px(8.))
                    .bg(p.role_soft(Role::Fail))
                    .text_color(p.fail)
                    .child(Icon::new(IconName::TriangleAlert).size_4())
                    .child(why)
            }))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .child(
                        self.button("review-close", "Close", true, UiAction::CloseReview, cx)
                            .ghost(),
                    )
                    .child(
                        self.button("review-run", "Run", can_run, UiAction::ConfirmRun, cx)
                            .primary()
                            .icon(Glyph::Play),
                    ),
            );
        Some(overlay(cx.theme().overlay, sheet))
    }

    fn render_cancel(&self, p: &Palette, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !GuiState::cancel_visible(&self.session) {
            return None;
        }
        let sheet = sheet(p, "cancel-sheet")
            .w(px(460.))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .size(px(28.))
                            .rounded(px(8.))
                            .bg(p.role_soft(Role::Fail))
                            .text_color(p.fail)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Glyph::Stop.icon().size_4()),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Stop the active run?"),
                    ),
            )
            .child(
                div()
                    .text_color(p.muted)
                    .child("Robot Framework is stopped and its results are read."),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .child(
                        self.button(
                            "cancel-keep",
                            "Keep running",
                            true,
                            UiAction::DismissCancel,
                            cx,
                        )
                        .ghost(),
                    )
                    .child(
                        self.button("cancel-stop", "Stop run", true, UiAction::ConfirmCancel, cx)
                            .danger()
                            .icon(Glyph::Stop),
                    ),
            );
        Some(overlay(cx.theme().overlay, sheet))
    }
}

// ── Test suites sheet ─────────────────────────────────────────────────────────

impl RobotRunApp {
    fn render_profiles(
        &self,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let body = match self.profile_sheet.as_ref()? {
            ProfileSheet::List => self.render_profile_list(p, cx).into_any_element(),
            ProfileSheet::Edit(draft) => self
                .render_profile_editor(p, draft, window, cx)
                .into_any_element(),
        };
        Some(overlay(cx.theme().overlay, body).into_any_element())
    }

    fn sheet_title(p: &Palette, icon: impl Into<Icon>, title: String, hint: &'static str) -> Div {
        h_flex()
            .gap_2p5()
            .items_center()
            .child(
                div()
                    .size(px(30.))
                    .flex_none()
                    .rounded(px(8.))
                    .bg(p.accent_soft)
                    .text_color(p.accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon.into().size_4()),
            )
            .child(
                v_flex()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(div().text_xs().text_color(p.muted).child(hint)),
            )
    }

    fn render_profile_list(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let blocked = self.switch_blocked();
        let root = &self.session.project().root;
        let saved_here = self.profiles.for_root(root).is_some();
        let mut rows = Vec::with_capacity(self.profiles.profiles.len());
        for (ix, profile) in self.profiles.profiles.iter().enumerate() {
            let active = self.active_profile.as_deref() == Some(profile.name.as_str());
            let problem = profile.problem();
            let python = match &profile.python {
                Some(python) => format!(
                    "{} · {}",
                    profiles::interpreter_label(python),
                    python.display()
                ),
                None => "Auto-detect ([environments])".into(),
            };
            let open = {
                let profile = profile.clone();
                cx.listener(move |this, _: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.switch_to(profile.clone(), window, cx);
                })
            };
            let edit = {
                let name = profile.name.clone();
                cx.listener(move |this, _: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.edit_profile(&name, window, cx);
                })
            };
            let delete = {
                let name = profile.name.clone();
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.delete_profile(&name, cx);
                })
            };
            rows.push(
                h_flex()
                    .id(("profile", ix))
                    .debug_selector(move || format!("profile {ix}"))
                    .gap_3()
                    .items_center()
                    .px_3()
                    .py_2p5()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if active { p.accent } else { p.border })
                    .when(active, |row| row.bg(p.accent_soft))
                    .child(status_dot(
                        if active { p.accent } else { p.idle },
                        8.,
                        false,
                        ("profile-dot", ix),
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(profile.name.clone()),
                                    )
                                    .when(active, |row| {
                                        row.child(count_badge(p, "OPEN", Some(Role::Running)))
                                    }),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(Glyph::Folder.icon().size_3().text_color(p.subtle))
                                    .child(
                                        div().truncate().child(profile.root.display().to_string()),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(
                                        Icon::new(IconName::SquareTerminal)
                                            .size_3()
                                            .text_color(p.subtle),
                                    )
                                    .child(div().truncate().child(python)),
                            )
                            .children(
                                problem.clone().map(|problem| {
                                    div().text_xs().text_color(p.fail).child(problem)
                                }),
                            ),
                    )
                    .child(
                        Button::new(("profile-open", ix))
                            .debug_selector(move || format!("profile-open {ix}"))
                            .label(if active { "Reopen" } else { "Open" })
                            .small()
                            .when(!active, |b| b.primary())
                            .when(active, |b| b.ghost())
                            .disabled(blocked.is_some() || problem.is_some())
                            .when_some(blocked, |b, why| b.tooltip(why))
                            .on_click(open),
                    )
                    .child(
                        Button::new(("profile-edit", ix))
                            .debug_selector(move || format!("profile-edit {ix}"))
                            .icon(IconName::Settings2)
                            .ghost()
                            .xsmall()
                            .tooltip("Edit the folder, Python or name")
                            .on_click(edit),
                    )
                    .child(
                        Button::new(("profile-delete", ix))
                            .icon(IconName::Delete)
                            .ghost()
                            .xsmall()
                            .tooltip("Forget this test suite (its files stay)")
                            .on_click(delete),
                    ),
            );
        }
        let list: AnyElement = if rows.is_empty() {
            empty_state(
                p,
                Glyph::Folder,
                "No saved test suites",
                "Save the open project, or add another suite folder with its Python environment.",
            )
            .into_any_element()
        } else {
            div()
                .id("profile-list")
                .max_h(px(420.))
                .overflow_y_scroll()
                .child(v_flex().gap_2().children(rows))
                .into_any_element()
        };
        sheet(p, "profiles-sheet")
            .w(px(680.))
            .child(Self::sheet_title(
                p,
                Glyph::Folder,
                "Test suites".into(),
                "Each suite opens with its own Python environment; switching keeps this window.",
            ))
            .child(list)
            .child(
                h_flex()
                    .gap_2()
                    .pt_1()
                    .when(!saved_here && self.launch.is_some(), |row| {
                        row.child(
                            Button::new("profile-save-current")
                                .debug_selector(|| "profile-save-current".into())
                                .label("Save the open project")
                                .icon(Icon::new(IconName::Star))
                                .small()
                                .ghost()
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.new_profile(true, window, cx);
                                })),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("profiles-close")
                            .debug_selector(|| "profiles-close".into())
                            .label("Close")
                            .small()
                            .ghost()
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.close_profiles(cx);
                            })),
                    )
                    .child(
                        Button::new("profile-new")
                            .debug_selector(|| "profile-new".into())
                            .label("New test suite")
                            .icon(IconName::Plus)
                            .small()
                            .primary()
                            .disabled(self.launch.is_none())
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.new_profile(false, window, cx);
                            })),
                    ),
            )
    }

    fn render_profile_editor(
        &self,
        p: &Palette,
        draft: &ProfileDraft,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let field = |label: &'static str, hint: &'static str| {
            v_flex().gap_1p5().child(
                h_flex()
                    .gap_2()
                    .items_baseline()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label),
                    )
                    .child(div().text_xs().text_color(p.subtle).child(hint)),
            )
        };
        let well = || {
            h_flex()
                .gap_2()
                .items_center()
                .px_3()
                .py_2()
                .rounded(px(8.))
                .bg(p.sunken)
                .border_1()
                .border_color(p.border)
        };
        // Python choices: auto-detect, the environments found for the folder,
        // and a custom pick that is not among them.
        let choice = |id: (&'static str, usize),
                      selected: bool,
                      title: String,
                      detail: String,
                      python: Option<PathBuf>,
                      cx: &mut Context<Self>| {
            h_flex()
                .id(id)
                .gap_2p5()
                .items_center()
                .px_3()
                .py_1p5()
                .rounded(px(7.))
                .cursor_pointer()
                .border_1()
                .border_color(if selected { p.accent } else { p.border })
                .when(selected, |row| row.bg(p.accent_soft))
                .hover(|s| s.bg(p.hover))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.pick_python(python.clone(), cx);
                }))
                .child(
                    div()
                        .size(px(14.))
                        .flex_none()
                        .rounded_full()
                        .border_1()
                        .border_color(if selected { p.accent } else { p.border_strong })
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(selected, |dot| {
                            dot.child(div().size(px(6.)).rounded_full().bg(p.accent))
                        }),
                )
                .child(
                    v_flex()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::MEDIUM).child(title))
                        .child(div().text_xs().text_color(p.muted).truncate().child(detail)),
                )
        };
        let mut choices = vec![
            choice(
                ("python-choice", 0),
                draft.python.is_none(),
                "Auto-detect".into(),
                "The project's .venv or the [environments] default, as from the command line"
                    .into(),
                None,
                cx,
            )
            .into_any_element(),
        ];
        // A hand-picked interpreter discovery did not find comes right after
        // auto-detect, so the current choice is always in view.
        let found = |python: &PathBuf| draft.environments.iter().any(|e| &e.interpreter == python);
        if let Some(python) = draft.python.as_ref().filter(|python| !found(python)) {
            choices.push(
                choice(
                    ("python-choice", usize::MAX),
                    true,
                    format!("{} · chosen", profiles::interpreter_label(python)),
                    python.display().to_string(),
                    Some(python.clone()),
                    cx,
                )
                .into_any_element(),
            );
        }
        for (ix, env) in draft.environments.iter().enumerate() {
            choices.push(
                choice(
                    ("python-choice", ix + 1),
                    draft.python.as_ref() == Some(&env.interpreter),
                    format!("{} · {}", env.name, source_label(env.source)),
                    env.interpreter.display().to_string(),
                    Some(env.interpreter.clone()),
                    cx,
                )
                .into_any_element(),
            );
        }
        let title = match &draft.editing {
            Some(name) => format!("Edit {name}"),
            None => "New test suite".into(),
        };
        let can_open = self.switch_blocked().is_none();
        sheet(p, "profile-editor")
            .w(px(680.))
            .child(Self::sheet_title(
                p,
                Glyph::Folder,
                title,
                "A suite folder and the Python environment that runs it.",
            ))
            .child(field("Name", "shown in the title bar").child(self.profile_name.clone()))
            .child(
                field(
                    "Suite folder",
                    "a folder of .robot files, or one suite file",
                )
                .child(
                    well()
                        .child(Glyph::Folder.icon().size_4().text_color(p.subtle))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(if draft.root.is_some() {
                                    p.text
                                } else {
                                    p.subtle
                                })
                                .child(
                                    draft
                                        .root
                                        .as_ref()
                                        .map(|root| root.display().to_string())
                                        .unwrap_or_else(|| "No folder chosen".into()),
                                ),
                        )
                        .child(
                            Button::new("profile-choose-root")
                                .debug_selector(|| "profile-choose-root".into())
                                .label("Choose…")
                                .icon(IconName::FolderOpen)
                                .small()
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.choose_root(cx);
                                })),
                        ),
                ),
            )
            .child(
                field("Python environment", "runs `python -m robot`").child(
                    v_flex()
                        .gap_1p5()
                        .child(
                            div()
                                .id("python-choices")
                                .max_h(px(230.))
                                .overflow_y_scroll()
                                .child(v_flex().gap_1p5().children(choices)),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .text_xs()
                                .text_color(p.subtle)
                                .child(
                                    Button::new("profile-choose-python")
                                        .debug_selector(|| "profile-choose-python".into())
                                        .label("Other venv or Python…")
                                        .icon(IconName::FolderOpen)
                                        .xsmall()
                                        .ghost()
                                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                            this.choose_python(cx);
                                        })),
                                )
                                .child(match (draft.scanning, draft.root.is_some()) {
                                    (true, _) => "Looking for environments…",
                                    (false, false) => "Choose the folder to list its environments",
                                    (false, true) if draft.environments.is_empty() => {
                                        "No environments found for this folder"
                                    }
                                    _ => "",
                                }),
                        ),
                ),
            )
            .children(draft.error.clone().map(|error| {
                h_flex()
                    .gap_2()
                    .items_center()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .bg(p.role_soft(Role::Fail))
                    .text_color(p.fail)
                    .child(Icon::new(IconName::TriangleAlert).size_4())
                    .child(error)
            }))
            .child(
                h_flex()
                    .gap_2()
                    .pt_1()
                    .child(
                        Button::new("profile-back")
                            .debug_selector(|| "profile-back".into())
                            .label("Back")
                            .icon(IconName::ArrowLeft)
                            .small()
                            .ghost()
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this._scan = None;
                                this.profile_sheet = Some(ProfileSheet::List);
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("profile-save")
                            .debug_selector(|| "profile-save".into())
                            .label("Save")
                            .small()
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.save_profile(false, window, cx);
                            })),
                    )
                    .child(
                        Button::new("profile-save-open")
                            .debug_selector(|| "profile-save-open".into())
                            .label("Save and open")
                            .icon(Glyph::Play)
                            .small()
                            .primary()
                            .disabled(!can_open)
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.save_profile(true, window, cx);
                            })),
                    ),
            )
    }
}

/// How an environment was found, for the Python choices.
fn source_label(source: environments::EnvSource) -> &'static str {
    use environments::EnvSource as S;
    match source {
        S::Project => "in the project",
        S::Active => "active shell",
        S::Virtualenvwrapper => "virtualenvwrapper",
        S::Pyenv => "pyenv",
        S::Poetry => "Poetry",
        S::Pipenv => "Pipenv",
        S::Conda => "conda",
        S::Hatch => "Hatch",
        S::Configured => "search path",
    }
}

impl Render for RobotRunApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::get(cx);
        // The webview floats above gpui's drawing: only with its tab in front
        // and no sheet over the window.
        let sheet_open = self.profile_sheet.is_some()
            || self.session.review().is_some()
            || GuiState::cancel_visible(&self.session)
            || self.session.pending_delete().is_some();
        if self.state.tab == Tab::Log && !self.log_view_available() {
            self.state.tab = Tab::Results;
        }
        match self.log_target() {
            Some(path) if self.state.tab == Tab::Log && !sheet_open => {
                // Every run directory sits in the history directory: serve
                // from there, so log.html links to report.html (and back).
                let run_dir = path.parent().unwrap_or(&path);
                let root = run_dir.parent().unwrap_or(run_dir).to_path_buf();
                self.log_view.show(&path, &root, window, cx);
            }
            _ => self.log_view.hide(cx),
        }
        let gutter = |child: AnyElement| div().size_full().p(px(3.)).child(child);
        let tabs = gutter(self.render_tabs(&p, cx).into_any_element());
        // Tall folds the dashboard away, Full also the side columns, so a
        // log.html can take the room it needs; Split keeps the divider.
        let columns: AnyElement = match self.state.pane {
            PaneSize::Full => tabs.into_any_element(),
            pane => {
                let center: AnyElement = if pane == PaneSize::Tall {
                    tabs.into_any_element()
                } else {
                    v_resizable("center")
                        .child(
                            resizable_panel()
                                .size(px(470.))
                                .size_range(px(120.)..px(1400.))
                                .child(gutter(self.render_dashboard(&p, cx).into_any_element())),
                        )
                        .child(
                            resizable_panel()
                                .size_range(px(120.)..px(4000.))
                                .child(tabs),
                        )
                        .into_any_element()
                };
                h_resizable("columns")
                    .child(
                        resizable_panel()
                            .size(px(380.))
                            .size_range(px(260.)..px(720.))
                            .child(gutter(self.render_explorer(&p, cx).into_any_element())),
                    )
                    .child(resizable_panel().child(center))
                    .child(
                        resizable_panel()
                            .size(px(320.))
                            .size_range(px(220.)..px(640.))
                            .child(gutter(self.render_failures(&p, cx).into_any_element())),
                    )
                    .into_any_element()
            }
        };
        div()
            .key_context("RobotRun")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &CloseWindow, window, cx| {
                if this.request_close(window, cx) {
                    window.remove_window();
                }
            }))
            .on_action(cx.listener(|this, _: &RunSelected, window, cx| {
                if !this.session.run().active() {
                    this.act(UiAction::RunSelected, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &StopRun, window, cx| {
                if this.session.run().active() {
                    this.act(UiAction::Cancel, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CyclePane, window, cx| {
                // Split → Tall → Full → Split.
                let next = match this.state.pane {
                    PaneSize::Split => PaneSize::Tall,
                    PaneSize::Tall => PaneSize::Full,
                    PaneSize::Full => PaneSize::Full,
                };
                this.act(UiAction::TogglePane(next), window, cx);
            }))
            .on_action(cx.listener(|this, _: &RefreshProject, window, cx| {
                if !this.session.run().active() && !this.session.refreshing() {
                    this.act(UiAction::Refresh, window, cx);
                }
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.canvas)
            .text_color(p.text)
            .font_family(cx.theme().font_family.clone())
            .text_sm()
            .child(self.render_title_bar(&p, cx))
            .child(self.render_toolbar(&p, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(px(5.))
                    .pb(px(5.))
                    .child(columns),
            )
            .child(self.render_status(&p, cx))
            .children(self.render_review(&p, cx))
            .children(self.render_cancel(&p, cx))
            .children(self.render_delete(&p, cx))
            .children(self.render_profiles(&p, window, cx))
    }
}

impl Focusable for RobotRunApp {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

// ── Small building blocks ─────────────────────────────────────────────────────

/// A rounded panel on the canvas.
fn panel(p: &Palette) -> Div {
    v_flex()
        .size_full()
        .overflow_hidden()
        .rounded(px(10.))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
}

fn panel_header(p: &Palette, icon: Icon, title: &'static str) -> Div {
    h_flex()
        .flex_none()
        .h(px(40.))
        .px_3()
        .gap_2()
        .items_center()
        .border_b_1()
        .border_color(p.border)
        .child(icon.size_4().text_color(p.subtle))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(title),
        )
}

fn count_badge(p: &Palette, text: impl Into<SharedString>, role: Option<Role>) -> Div {
    let (bg, fg) = match role {
        Some(role) => (p.role_soft(role), p.role(role)),
        None => (p.sunken, p.muted),
    };
    div()
        .flex_none()
        .px_1p5()
        .h(px(18.))
        .flex()
        .items_center()
        .rounded(px(5.))
        .bg(bg)
        .text_color(fg)
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

/// "PASS" / "FAIL" / … as a coloured pill.
fn role_badge(p: &Palette, role: Role) -> impl IntoElement {
    let word = role_word(role);
    div()
        .flex_none()
        .min_w(px(46.))
        .h(px(20.))
        .px_1p5()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .bg(p.role_soft(role))
        .text_color(if role == Role::Idle {
            p.muted
        } else {
            p.role(role)
        })
        .text_xs()
        .font_weight(FontWeight::BOLD)
        .child(word)
}

/// A status dot; a running one pulses.
fn status_dot(color: Hsla, size: f32, pulse: bool, id: impl Into<gpui::ElementId>) -> AnyElement {
    let dot = div().size(px(size)).flex_none().rounded_full().bg(color);
    if pulse {
        dot.with_animation(
            id,
            Animation::new(Duration::from_millis(1100))
                .repeat()
                .with_easing(pulsating_between(0.3, 1.)),
            |dot, delta| dot.opacity(delta),
        )
        .into_any_element()
    } else {
        dot.into_any_element()
    }
}

fn stat_card(
    p: &Palette,
    label: &'static str,
    value: String,
    value_colour: Hsla,
    marker: Option<Hsla>,
    caption: String,
) -> impl IntoElement {
    v_flex()
        .flex_1()
        .min_w(px(96.))
        .gap_1()
        .p_3()
        .rounded(px(10.))
        .bg(p.raised)
        .border_1()
        .border_color(p.border)
        .child(
            h_flex()
                .gap_1p5()
                .items_center()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.muted)
                .children(marker.map(|m| div().size(px(6.)).rounded_full().bg(m)))
                .child(label),
        )
        .child(
            div()
                .text_2xl()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(value_colour)
                .child(value),
        )
        .child(
            div()
                .h(px(16.))
                .text_xs()
                .text_color(p.subtle)
                .truncate()
                .child(caption),
        )
}

/// Pass, fail and skip segments over the plan; the rest of the track is pending.
fn progress_bar(p: &Palette, stats: &vm::RunStats, active: bool) -> impl IntoElement {
    let total = stats.total.max(1) as f32;
    let segment = |count: usize, color: Hsla| {
        (count > 0).then(|| div().h_full().w(relative(count as f32 / total)).bg(color))
    };
    h_flex()
        .debug_selector(|| "progress-bar".into())
        .h(px(10.))
        .w_full()
        .rounded_full()
        .overflow_hidden()
        .bg(p.role_soft(Role::Idle))
        .children(segment(stats.passed, p.pass))
        .children(segment(stats.failed, p.fail))
        .children(segment(stats.skipped, p.skip))
        .when(active && stats.remaining > 0, |bar| {
            bar.child(
                div().h_full().w(px(24.)).bg(p.accent).with_animation(
                    "progress-pulse",
                    Animation::new(Duration::from_millis(1100))
                        .repeat()
                        .with_easing(pulsating_between(0.25, 0.9)),
                    |edge, delta| edge.opacity(delta),
                ),
            )
        })
}

fn empty_state(p: &Palette, icon: impl Into<Icon>, title: &'static str, hint: &'static str) -> Div {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_2()
        .p_6()
        .text_color(p.subtle)
        .child(
            div()
                .size(px(44.))
                .rounded(px(12.))
                .bg(p.sunken)
                .border_1()
                .border_color(p.border)
                .flex()
                .items_center()
                .justify_center()
                .child(icon.into().size_5()),
        )
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(title),
        )
        .child(
            div()
                .max_w(px(280.))
                .text_center()
                .text_xs()
                .text_color(p.muted)
                .child(hint),
        )
}

fn open_button(
    id: &'static str,
    label: &'static str,
    path: &Path,
    _cx: &mut Context<RobotRunApp>,
) -> Button {
    let url = format!("file://{}", path.display());
    Button::new(id)
        .label(label)
        .icon(IconName::ExternalLink)
        .outline()
        .small()
        .disabled(!path.exists())
        .tooltip(SharedString::from(format!("Open {}", path.display())))
        .on_click(move |_, _, cx| cx.open_url(&url))
}

/// Whether the console shows its last line (or has nothing to scroll):
/// new output then keeps the tail in view, like a terminal.
fn console_at_bottom(handle: &UniformListScrollHandle) -> bool {
    let state = handle.0.borrow();
    let max = state.base_handle.max_offset().height;
    max <= px(1.) || -state.base_handle.offset().y >= max - px(24.)
}

const CONSOLE_ROW: f32 = 22.;

/// One console line, drawn by what it reports.
fn console_row(p: &Palette, ix: usize, row: ConsoleRow<'_>, active: bool) -> AnyElement {
    let line = h_flex()
        .id(ix)
        .w_full()
        .h(px(CONSOLE_ROW))
        .px_3()
        .gap_2()
        .whitespace_nowrap()
        .overflow_hidden();
    let text = |s: &str| {
        div()
            .flex_shrink()
            .min_w_0()
            .truncate()
            .child(SharedString::from(s.to_owned()))
    };
    match row {
        ConsoleRow::Rule { heavy } => line
            .child(
                div()
                    .flex_1()
                    .h(px(1.))
                    .bg(if heavy { p.border_strong } else { p.border }),
            )
            .into_any_element(),
        ConsoleRow::Suite { name, doc } => line
            .text_color(p.text)
            .child(Glyph::Folder.icon().size_3p5().text_color(p.accent))
            .child(text(name).font_weight(FontWeight::SEMIBOLD))
            .when(!doc.is_empty(), |l| l.child(text(doc).text_color(p.subtle)))
            .into_any_element(),
        ConsoleRow::Status {
            name,
            doc,
            role,
            suite,
        } => line
            .pl_6()
            .text_color(if suite { p.muted } else { p.text })
            .when(suite, |l| {
                l.child(div().flex_none().text_color(p.subtle).child("Suite"))
            })
            .when(!suite, |l| l.child(status_dot(p.role(role), 6., false, ix)))
            .child(text(name))
            .when(!doc.is_empty(), |l| l.child(text(doc).text_color(p.subtle)))
            .child(div().flex_1())
            .child(if suite {
                count_badge(p, role_word(role), None)
                    .text_color(p.role(role))
                    .into_any_element()
            } else {
                role_badge(p, role).into_any_element()
            })
            .into_any_element(),
        ConsoleRow::Statistics(stats) => {
            let chip = |count: usize, word: &'static str, role: Role| {
                count_badge(p, format!("{count} {word}"), (count > 0).then_some(role))
            };
            line.pl_6()
                .text_color(p.muted)
                .child(format!("{} test{}", stats.tests, vm::plural(stats.tests)))
                .child(chip(stats.passed, "passed", Role::Pass))
                .child(chip(stats.failed, "failed", Role::Fail))
                .when(stats.skipped > 0, |l| {
                    l.child(chip(stats.skipped, "skipped", Role::Skip))
                })
                .into_any_element()
        }
        ConsoleRow::Artifact { label, path } => {
            let url = format!("file://{path}");
            line.child(
                div()
                    .flex_none()
                    .w(px(56.))
                    .text_color(p.subtle)
                    .child(label.to_owned()),
            )
            .child(
                div()
                    .id(("artifact", ix))
                    .flex_shrink()
                    .min_w_0()
                    .truncate()
                    .text_color(p.accent)
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .tooltip({
                        let path = SharedString::from(format!("Open {path}"));
                        move |window, cx| Tooltip::new(path.clone()).build(window, cx)
                    })
                    .on_click(move |_, _, cx| cx.open_url(&url))
                    .child(path.to_owned()),
            )
            .into_any_element()
        }
        ConsoleRow::Running { name, markers } => line
            .pl_6()
            .bg(p.accent_soft)
            .child(status_dot(p.accent, 7., active, ("running-line", ix)))
            .child(
                text(name)
                    .text_color(p.accent)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap(px(3.))
                    .children(markers.bytes().map(|b| {
                        div().size(px(6.)).rounded_full().bg(if b == b'F' {
                            p.fail
                        } else {
                            p.pass
                        })
                    })),
            )
            .child(div().flex_1())
            .when(active, |l| l.child(role_badge(p, Role::Running)))
            .into_any_element(),
        ConsoleRow::Message {
            text: message,
            role,
        } => line
            .pl(px(38.))
            .text_color(p.role(role))
            .child(text(message))
            .into_any_element(),
        ConsoleRow::Stderr(message) => line
            .text_color(p.fail)
            .bg(p.role_soft(Role::Fail))
            .child(Icon::new(IconName::TriangleAlert).size_3().flex_none())
            .child(text(message))
            .into_any_element(),
        ConsoleRow::Text(message) => line
            .text_color(p.text)
            .child(text(message))
            .into_any_element(),
    }
}

/// A suite file's share of passed, failed and skipped tests as one thin bar.
fn group_bar(p: &Palette, group: &vm::TileGroup) -> impl IntoElement {
    let total = group.tiles.len().max(1) as f32;
    let segment = |count: usize, color: Hsla| {
        (count > 0).then(|| div().h_full().w(relative(count as f32 / total)).bg(color))
    };
    h_flex()
        .w(px(160.))
        .h(px(3.))
        .rounded_full()
        .overflow_hidden()
        .bg(p.role_soft(Role::Idle))
        .children(segment(group.passed, p.pass))
        .children(segment(group.failed, p.fail))
        .children(segment(group.skipped, p.skip))
}

/// A run's passed / failed / skipped counts as chips; zeros stay quiet.
fn counts_chips(p: &Palette, counts: robotrun_core::history::Counts) -> impl IntoElement {
    h_flex()
        .flex_none()
        .gap_1()
        .child(count_badge(
            p,
            format!("{} passed", counts.passed),
            (counts.passed > 0).then_some(Role::Pass),
        ))
        .when(counts.failed > 0, |r| {
            r.child(count_badge(
                p,
                format!("{} failed", counts.failed),
                Some(Role::Fail),
            ))
        })
        .when(counts.skipped > 0, |r| {
            r.child(count_badge(
                p,
                format!("{} skipped", counts.skipped),
                Some(Role::Skip),
            ))
        })
}

fn role_word(role: Role) -> &'static str {
    match role {
        Role::Pass => "PASS",
        Role::Fail => "FAIL",
        Role::Skip => "SKIP",
        Role::Running => "RUN",
        Role::Idle => "NOT RUN",
    }
}

fn sheet(p: &Palette, id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .w(px(620.))
        .p_5()
        .flex()
        .flex_col()
        .gap_3()
        .bg(p.raised)
        .text_color(p.text)
        .rounded(px(12.))
        .border_1()
        .border_color(p.border)
        .shadow_xl()
}

/// A modal layer that blocks clicks to the window behind it.
fn overlay(scrim: Hsla, sheet: impl IntoElement) -> impl IntoElement {
    div()
        .id("overlay")
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(scrim)
        .occlude()
        .child(sheet)
}

/// Kept for callers that colour by role without a palette (tests, tools).
pub fn role_color(role: Role, cx: &App) -> Hsla {
    Palette::get(cx).role(role)
}
