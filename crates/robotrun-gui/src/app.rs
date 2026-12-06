//! The root GPUI view. Every interaction runs
//! `UiAction → map_action → session.apply → effects`; engine effects go to the
//! `EngineLink`, the rest update view state. Engine events are drained on the
//! foreground executor and fed to `session.handle` (ADR 0001 D3, §7).
use crate::{
    bridge::EngineLink,
    input::{InputEvent, TextInput},
    view_model::{self as vm, Check, GuiState, Role, Tab, TreeRow, UiAction},
};
use gpui::{
    App, ClickEvent, Context, Div, Entity, FocusHandle, Focusable, FontWeight, KeyBinding,
    PromptLevel, Rgba, ScrollStrategy, SharedString, Stateful, Subscription, Task,
    UniformListScrollHandle, Window, actions, div, prelude::*, px, rgb, rgba, uniform_list,
};
use robotrun_core::{
    protocol::{Command, CoreEvent, Effect},
    session::Session,
    tree::NodeKind,
};
use std::{
    ops::Range,
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Receiver;

actions!(robotrun, [CloseWindow]);

/// Answers of the "close while running" prompt.
pub const STOP_AND_CLOSE: &str = "Stop and close";
pub const KEEP_RUNNING: &str = "Keep running";

const MONO: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else {
    "monospace"
};

/// Window-level key bindings (text-input bindings live in `input`).
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-q", CloseWindow, None),
        KeyBinding::new("ctrl-w", CloseWindow, None),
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
        let search = cx.new(|cx| TextInput::new("Search tests", &state.search, cx));
        let tags = cx.new(|cx| TextInput::new("Tags, e.g. smoke AND NOT slow", &state.tags, cx));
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

    fn button(
        &self,
        id: &'static str,
        label: &'static str,
        enabled: bool,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let button = div()
            .id(id)
            .debug_selector(move || id.to_string())
            .px_3()
            .py_1()
            .rounded_sm()
            .border_1()
            .border_color(rgb(0xbdbdbd))
            .child(label);
        if enabled {
            button
                .bg(rgb(0xffffff))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(0xeeeeee)))
                .on_click(self.listener(action, cx))
        } else {
            button.bg(rgb(0xf5f5f5)).text_color(rgb(0xbdbdbd))
        }
    }

    fn render_row(&self, ix: usize, row: TreeRow, cx: &mut Context<Self>) -> Stateful<Div> {
        let key = row.key.clone();
        let chevron = div()
            .id(("chevron", ix))
            .debug_selector({
                let key = key.clone();
                move || format!("chevron {key}")
            })
            .w(px(14.))
            .text_color(rgb(0x757575))
            .child(match (row.expandable, row.expanded) {
                (false, _) => "",
                (true, true) => "▾",
                (true, false) => "▸",
            });
        let chevron = if row.expandable {
            chevron
                .cursor_pointer()
                .on_click(self.listener(UiAction::ToggleExpand { key: key.clone() }, cx))
        } else {
            chevron
        };
        let checkbox = div()
            .id(("checkbox", ix))
            .debug_selector({
                let key = key.clone();
                move || format!("checkbox {key}")
            })
            .size(px(13.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .border_1()
            .border_color(rgb(0x757575))
            .cursor_pointer()
            .on_click(self.listener(UiAction::ToggleCheckbox { key: key.clone() }, cx))
            .children(match row.check {
                Check::All => Some(div().size(px(7.)).bg(rgb(0x1565c0))),
                Check::Partial => Some(div().w(px(7.)).h(px(2.)).bg(rgb(0x1565c0))),
                Check::Empty => None,
            });
        let weight = if row.kind == NodeKind::Test {
            FontWeight::NORMAL
        } else {
            FontWeight::MEDIUM
        };
        div()
            .id(("row", ix))
            .debug_selector({
                let key = key.clone();
                move || format!("row {key}")
            })
            .flex()
            .items_center()
            .gap_1()
            .h(px(24.))
            .pl(px(6. + row.depth as f32 * 16.))
            .pr_2()
            .whitespace_nowrap()
            .cursor_pointer()
            .when(row.focused, |row| row.bg(rgb(0xdbe9f8)))
            .on_click(self.listener(UiAction::ClickNode { key }, cx))
            .child(chevron)
            .child(checkbox)
            .child(
                div()
                    .size(px(8.))
                    .flex_none()
                    .rounded_full()
                    .bg(role_color(row.role)),
            )
            .when(!row.code.is_empty(), |el| {
                el.child(
                    div()
                        .font_family(MONO)
                        .text_xs()
                        .text_color(rgb(0x616161))
                        .child(row.code),
                )
            })
            .child(div().font_weight(weight).child(row.title))
    }

    fn render_tree(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.session.tree().visible().len();
        uniform_list(
            "tree",
            rows,
            cx.processor(|this, range: Range<usize>, _window, cx| {
                range
                    .filter_map(|ix| {
                        vm::tree_row(&this.session, &this.state, ix)
                            .map(|row| this.render_row(ix, row, cx))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.tree_scroll.clone())
        .size_full()
    }

    fn render_header(&self) -> impl IntoElement {
        let warnings = self.session.project().warnings.len();
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(0xe0e0e0))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(vm::header_text(&self.session)),
            )
            .when(warnings > 0, |header| {
                header.child(
                    div()
                        .text_color(rgb(0xb26a00))
                        .child(self.session.project().warnings.join(" · ")),
                )
            })
    }

    fn render_filters(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let error = self.session.filter_error().map(str::to_owned);
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(0xe0e0e0))
            .child("Search")
            .child(div().w(px(220.)).child(self.search.clone()))
            .child("Tags")
            .child(div().w(px(300.)).child(self.tags.clone()))
            .child(self.button(
                "apply",
                "Apply",
                vm::apply_enabled(&self.session),
                UiAction::ApplyTags,
                cx,
            ))
            .child(self.button(
                "cancel-filter",
                "Cancel",
                self.session.editing_filter(),
                UiAction::CancelTags,
                cx,
            ))
            .children(error.map(|error| div().text_color(rgb(0xc62828)).child(error)))
    }

    fn render_actions(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.session.run().active();
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(0xe0e0e0))
            .child(self.button(
                "run-selected",
                "Run selected",
                !active,
                UiAction::RunSelected,
                cx,
            ))
            .child(self.button(
                "run-this",
                "Run this test",
                !active && self.state.focused.is_some(),
                UiAction::RunThis,
                cx,
            ))
            .child(self.button(
                "rerun-failed",
                "Rerun failed",
                !active,
                UiAction::RerunFailed,
                cx,
            ))
            .child(self.button("cancel-run", "Cancel", active, UiAction::Cancel, cx))
            .child(self.button(
                "refresh",
                "Refresh",
                !active && !self.session.refreshing(),
                UiAction::Refresh,
                cx,
            ))
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut tab = |id: &'static str, label: &'static str, tab: Tab| {
            let selected = self.state.tab == tab;
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .px_3()
                .py_1()
                .cursor_pointer()
                .border_b_2()
                .border_color(if selected {
                    rgb(0x1565c0)
                } else {
                    rgba(0x00000000)
                })
                .when(selected, |tab| tab.font_weight(FontWeight::SEMIBOLD))
                .on_click(self.listener(UiAction::SelectTab(tab), cx))
                .child(label)
        };
        div()
            .flex()
            .border_b_1()
            .border_color(rgb(0xe0e0e0))
            .child(tab("tab-source", "Source", Tab::Source))
            .child(tab("tab-output", "Output", Tab::Output))
            .child(tab("tab-results", "Results", Tab::Results))
    }

    fn render_source(&self) -> impl IntoElement {
        let body = div().id("source").size_full().overflow_y_scroll().p_3();
        let Some(node) = vm::focused_node(&self.session, &self.state) else {
            return body.child(muted("Select a test or suite in the tree."));
        };
        let Some(test) = vm::focused_test(&self.session, &self.state) else {
            let tests = node.tests.len();
            return body
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(node.label.clone()),
                )
                .child(muted(format!(
                    "{tests} test{}",
                    if tests == 1 { "" } else { "s" }
                )));
        };
        let project = self.session.project();
        let test = &project.tests[test];
        let location = format!(
            "{} · {}:{}",
            test.suite_name,
            project.relative(&test.path).display(),
            test.start_line
        );
        let first = test.start_line;
        body.flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(test.name.clone()),
            )
            .child(muted(location))
            .when(!test.tags.is_empty(), |body| {
                body.child(muted(format!("Tags: {}", test.tags.join(", "))))
            })
            .when(!test.documentation.is_empty(), |body| {
                body.child(div().child(test.documentation.clone()))
            })
            .child(
                div()
                    .mt_2()
                    .p_2()
                    .bg(rgb(0xf7f7f7))
                    .font_family(MONO)
                    .text_xs()
                    .children(test.source.lines().enumerate().map(|(i, line)| {
                        div()
                            .flex()
                            .gap_3()
                            .whitespace_nowrap()
                            .child(
                                div()
                                    .w(px(36.))
                                    .text_color(rgb(0x9e9e9e))
                                    .child(format!("{}", first + i)),
                            )
                            .child(line.to_string())
                    })),
            )
    }

    fn render_output(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let lines = self.session.run().logs.len();
        if lines == 0 {
            return div()
                .p_3()
                .child(muted("No output yet."))
                .into_any_element();
        }
        uniform_list(
            "output",
            lines,
            cx.processor(|this, range: Range<usize>, _window, _cx| {
                let logs = &this.session.run().logs;
                range
                    .filter_map(|ix| logs.get(ix))
                    .map(|(stderr, line)| {
                        div()
                            .px_3()
                            .whitespace_nowrap()
                            .when(*stderr, |line| line.text_color(rgb(0xc62828)))
                            .child(SharedString::from(line.clone()))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.log_scroll.clone())
        .font_family(MONO)
        .text_xs()
        .size_full()
        .into_any_element()
    }

    fn render_results(&self) -> impl IntoElement {
        let rows = vm::result_rows(&self.session);
        let error = self.session.run().result_error.clone();
        div()
            .id("results")
            .size_full()
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_1()
            .children(error.map(|error| div().text_color(rgb(0xc62828)).child(error)))
            .when(rows.is_empty(), |list| list.child(muted("No results yet.")))
            .children(rows.into_iter().map(|row| {
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().size(px(8.)).rounded_full().bg(role_color(row.role)))
                            .child(
                                div()
                                    .text_color(role_color(row.role))
                                    .child(role_word(row.role)),
                            )
                            .child(row.name),
                    )
                    .when(!row.message.is_empty(), |el| {
                        el.child(
                            div()
                                .pl_4()
                                .text_xs()
                                .text_color(rgb(0x616161))
                                .child(row.message),
                        )
                    })
            }))
    }

    fn render_status(&self) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_1()
            .bg(rgb(0xf5f5f5))
            .border_t_1()
            .border_color(rgb(0xe0e0e0))
            .text_sm()
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(vm::phase_text(&self.session)),
            )
            .child(
                div()
                    .font_family(MONO)
                    .child(vm::progress_text(&self.session, Instant::now())),
            )
            .child(div().text_color(rgb(0x424242)).child(self.notice.clone()))
    }

    fn render_review(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let view = vm::review_view(self.session.review()?);
        let can_run = view.command.is_some();
        let sheet = sheet("review-sheet")
            .child(div().font_weight(FontWeight::SEMIBOLD).child(view.title))
            .children(view.lines.into_iter().map(|line| div().child(line)))
            .children(view.command.map(|command| {
                div()
                    .debug_selector(|| "review-command".into())
                    .p_2()
                    .bg(rgb(0xf5f5f5))
                    .rounded_sm()
                    .font_family(MONO)
                    .text_xs()
                    .child(command)
            }))
            .children(
                view.blocked
                    .map(|why| div().text_color(rgb(0xc62828)).child(why)),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(self.button("review-close", "Close", true, UiAction::CloseReview, cx))
                    .child(self.button("review-run", "Run", can_run, UiAction::ConfirmRun, cx)),
            );
        Some(overlay(sheet))
    }

    fn render_cancel(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !GuiState::cancel_visible(&self.session) {
            return None;
        }
        let sheet = sheet("cancel-sheet")
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Stop the active run?"),
            )
            .child(muted(
                "Robot Framework is stopped and its results are read.",
            ))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(self.button(
                        "cancel-keep",
                        "Keep running",
                        true,
                        UiAction::DismissCancel,
                        cx,
                    ))
                    .child(self.button(
                        "cancel-stop",
                        "Stop run",
                        true,
                        UiAction::ConfirmCancel,
                        cx,
                    )),
            );
        Some(overlay(sheet))
    }
}

impl Render for RobotRunApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = match self.state.tab {
            Tab::Source => self.render_source().into_any_element(),
            Tab::Output => self.render_output(cx).into_any_element(),
            Tab::Results => self.render_results().into_any_element(),
        };
        div()
            .key_context("RobotRun")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &CloseWindow, window, cx| {
                if this.request_close(window, cx) {
                    window.remove_window();
                }
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0xffffff))
            .text_color(rgb(0x212121))
            .text_sm()
            .child(self.render_header())
            .child(self.render_filters(cx))
            .child(self.render_actions(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .w(px(440.))
                            .flex_none()
                            .h_full()
                            .border_r_1()
                            .border_color(rgb(0xe0e0e0))
                            .child(self.render_tree(cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.render_tabs(cx))
                            .child(div().flex_1().min_h_0().child(pane)),
                    ),
            )
            .child(self.render_status())
            .children(self.render_review(cx))
            .children(self.render_cancel(cx))
    }
}

impl Focusable for RobotRunApp {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Colour of a status role.
pub fn role_color(role: Role) -> Rgba {
    match role {
        Role::Pass => rgb(0x2e7d32),
        Role::Fail => rgb(0xc62828),
        Role::Skip => rgb(0xb26a00),
        Role::Running => rgb(0x1565c0),
        Role::Idle => rgb(0xbdbdbd),
    }
}

fn role_word(role: Role) -> &'static str {
    match role {
        Role::Pass => "PASS",
        Role::Fail => "FAIL",
        Role::Skip => "SKIP",
        Role::Running => "RUN",
        Role::Idle => "—",
    }
}

fn muted(text: impl Into<SharedString>) -> Div {
    div().text_color(rgb(0x757575)).child(text.into())
}

fn sheet(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .w(px(600.))
        .p_4()
        .flex()
        .flex_col()
        .gap_2()
        .bg(rgb(0xffffff))
        .rounded_md()
        .border_1()
        .border_color(rgb(0xbdbdbd))
        .shadow_lg()
}

/// A modal layer that blocks clicks to the window behind it.
fn overlay(sheet: impl IntoElement) -> impl IntoElement {
    div()
        .id("overlay")
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00000040))
        .occlude()
        .child(sheet)
}
