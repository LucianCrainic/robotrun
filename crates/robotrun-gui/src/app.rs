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
    input::{InputEvent, TextInput},
    theme::{self, Palette, ThemePreference},
    view_model::{self as vm, Check, GuiState, Role, Tab, TreeRow, UiAction},
};
use gpui::{
    Animation, AnimationExt, AnyElement, App, ClickEvent, Context, Div, Entity, FocusHandle,
    Focusable, FontWeight, Hsla, KeyBinding, PromptLevel, ScrollStrategy, SharedString, Stateful,
    Subscription, Task, UniformListScrollHandle, Window, actions, div, prelude::*,
    pulsating_between, px, relative, uniform_list,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Sizable, TitleBar,
    button::{Button, ButtonVariants},
    h_flex,
    resizable::{h_resizable, resizable_panel, v_resizable},
    tab::{Tab as TabItem, TabBar},
    tooltip::Tooltip,
    v_flex,
};
use robotrun_core::{
    config::Accent,
    protocol::{Command, CoreEvent, Effect},
    session::{RunPhase, Session, Verdict},
    tree::{Node, NodeKind},
};
use std::{
    ops::Range,
    path::Path,
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Receiver;

actions!(
    robotrun,
    [CloseWindow, RunSelected, StopRun, RefreshProject]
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
    ]);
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
    shut_down: bool,
    asking_to_close: bool,
    ticking: bool,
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
                    let accent = this.session.config().accent;
                    theme::apply(this.theme, accent, Some(window), cx);
                    cx.notify();
                }
            }),
        ];
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| this.request_close(window, cx))
                .unwrap_or(true)
        });
        let events = events.map(|mut events| {
            cx.spawn_in(window, async move |this, cx| {
                while let Some(event) = events.recv().await {
                    let handled =
                        this.update_in(cx, |this, window, cx| this.handle_event(event, window, cx));
                    if handled.is_err() {
                        break;
                    }
                }
            })
        });
        let theme_preference = ThemePreference::System;
        theme::apply(theme_preference, session.config().accent, Some(window), cx);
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
            theme: theme_preference,
            shut_down: false,
            asking_to_close: false,
            ticking: false,
            _events: events,
            _subscriptions: subscriptions,
        }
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
        theme::apply(preference, self.session.config().accent, Some(window), cx);
        cx.notify();
    }

    /// The one entry point of every click, key and input change.
    pub fn act(&mut self, action: UiAction, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(action, cx);
        self.close_if_requested(window);
    }

    /// Feed one engine event to the session and route its effects.
    pub fn handle_event(&mut self, event: CoreEvent, window: &mut Window, cx: &mut Context<Self>) {
        let output = matches!(event, CoreEvent::Output { .. });
        let effects = self.session.handle(event, Instant::now());
        self.route(effects, cx);
        let lines = self.session.run().logs.len();
        if output && lines > 0 {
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
                    .child(
                        div()
                            .id("project-name")
                            .text_color(p.muted)
                            .font_weight(FontWeight::MEDIUM)
                            .tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx))
                            .child(name),
                    ),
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
        let verdict = run.verdict();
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
            let exit = run
                .exit_code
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
        let body = v_flex()
            .id("dashboard")
            .debug_selector(|| "dashboard".into())
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .gap_4()
            .child(header)
            .child(kpis)
            .child(progress)
            .child(self.render_test_map(p, tiles, cx));
        panel(p).child(body)
    }

    fn render_test_map(
        &self,
        p: &Palette,
        tiles: Vec<vm::Tile>,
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
            .child(div().flex_1())
            .child(legend("passed", p.pass))
            .child(legend("failed", p.fail))
            .child(legend("skipped", p.skip))
            .child(legend("running", p.accent))
            .child(legend("pending", p.role_soft(Role::Idle)));
        let total = tiles.len();
        // Small plans get big, glanceable tiles; large ones stay compact.
        let (tile_size, tile_gap) = match total {
            0..=60 => (22., 5.),
            61..=300 => (16., 4.),
            _ => (12., 3.),
        };
        let grid: AnyElement = if tiles.is_empty() {
            div()
                .py_6()
                .flex()
                .justify_center()
                .text_sm()
                .text_color(p.subtle)
                .child("Each test of the run appears here and lights up as it finishes.")
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_wrap()
                .gap(px(tile_gap))
                .children(
                    tiles
                        .into_iter()
                        .take(MAX_TILES)
                        .enumerate()
                        .map(|(ix, tile)| {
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
                                .tooltip(move |window, cx| {
                                    Tooltip::new(name.clone()).build(window, cx)
                                })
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
                        }),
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

    // ── Details / Console / Results ──────────────────────────────────────────

    fn render_tabs(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.state.tab;
        let lines = self.session.run().logs.len();
        let results = self.session.run().results.len();
        let weak = cx.entity().downgrade();
        let tabs = TabBar::new("pane-tabs")
            .underline()
            .small()
            .px_2()
            .selected_index(match tab {
                Tab::Source => 0,
                Tab::Output => 1,
                Tab::Results => 2,
            })
            .on_click(move |index, window, cx| {
                let tab = match index {
                    0 => Tab::Source,
                    1 => Tab::Output,
                    _ => Tab::Results,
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
            );
        let body = match tab {
            Tab::Source => self.render_details(p, cx).into_any_element(),
            Tab::Output => self.render_console(p, cx).into_any_element(),
            Tab::Results => self.render_results(p, cx).into_any_element(),
        };
        panel(p)
            .child(tabs)
            .child(div().flex_1().min_h_0().child(body))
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
        let lines = self.session.run().logs.len();
        let mono = cx.theme().mono_font_family.clone();
        let inner = if lines == 0 {
            empty_state(
                p,
                Glyph::Terminal,
                "No output yet",
                "Robot Framework's console streams here while a run is active.",
            )
            .into_any_element()
        } else {
            uniform_list(
                "output",
                lines,
                cx.processor(|this, range: Range<usize>, _window, cx| {
                    let p = Palette::get(cx);
                    let logs = &this.session.run().logs;
                    range
                        .filter_map(|ix| logs.get(ix))
                        .map(|(stderr, line)| {
                            div()
                                .px_3()
                                .whitespace_nowrap()
                                .text_color(console_colour(&p, *stderr, line))
                                .child(SharedString::from(line.clone()))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(self.log_scroll.clone())
            .py_2()
            .font_family(mono)
            .text_xs()
            .size_full()
            .into_any_element()
        };
        div().size_full().bg(p.sunken).child(inner)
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

impl Render for RobotRunApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::get(cx);
        let gutter = |child: AnyElement| div().size_full().p(px(3.)).child(child);
        let columns = h_resizable("columns")
            .child(
                resizable_panel()
                    .size(px(380.))
                    .size_range(px(260.)..px(720.))
                    .child(gutter(self.render_explorer(&p, cx).into_any_element())),
            )
            .child(
                resizable_panel().child(
                    v_resizable("center")
                        .child(
                            resizable_panel()
                                .size(px(470.))
                                .size_range(px(180.)..px(900.))
                                .child(gutter(self.render_dashboard(&p, cx).into_any_element())),
                        )
                        .child(
                            resizable_panel()
                                .size_range(px(160.)..px(2000.))
                                .child(gutter(self.render_tabs(&p, cx).into_any_element())),
                        ),
                ),
            )
            .child(
                resizable_panel()
                    .size(px(320.))
                    .size_range(px(220.)..px(640.))
                    .child(gutter(self.render_failures(&p, cx).into_any_element())),
            );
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
    let word = match role {
        Role::Pass => "PASS",
        Role::Fail => "FAIL",
        Role::Skip => "SKIP",
        Role::Running => "RUN",
        Role::Idle => "NOT RUN",
    };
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

/// Colour Robot's console by what each line reports.
fn console_colour(p: &Palette, stderr: bool, line: &str) -> Hsla {
    if stderr || line.contains("| FAIL |") {
        p.fail
    } else if line.contains("| PASS |") {
        p.pass
    } else if line.contains("| SKIP |") {
        p.skip
    } else if line.starts_with("===") || line.starts_with("---") {
        p.subtle
    } else {
        p.text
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
