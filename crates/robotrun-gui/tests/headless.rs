//! Headless GPUI tests (gpui `test-support`, no display) of the root view on
//! examples/demo with a recording `EngineLink`. Clicks are simulated on the
//! rendered elements (located with `debug_selector`), typing goes through the
//! platform input handler, and engine events through the real drain task.
// Explicit imports: `use gpui::*` would shadow `#[test]` (ADR 0001 §9).
use gpui::{Entity, Focusable, Modifiers, TestAppContext, VisualTestContext};
use robotrun_core::{
    config::{Config, ConfigOverrides},
    dirs::Dirs,
    discovery,
    engine::ShutdownReport,
    execution::results::{RunResults, Status, TestResult},
    protocol::{Command, CoreEvent, Effect, FilterField},
    session::Session,
    tree::{Node, NodeKind},
};
use robotrun_gui::{
    app::{self, KEEP_RUNNING, ProfileSetup, RobotRunApp, STOP_AND_CLOSE},
    bridge::EngineLink,
    input,
    profiles::{Profile, Profiles},
    project::Launch,
    theme::{Palette, ThemePreference},
    view_model::{self as vm, GuiState, Tab},
};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};
use tokio::sync::mpsc::{Sender, channel};

/// What the view asked of the engine.
#[derive(Clone, Default)]
struct Recorder {
    effects: Rc<RefCell<Vec<Effect>>>,
    shutdowns: Rc<Cell<usize>>,
}
struct RecordingLink(Recorder);
impl EngineLink for RecordingLink {
    fn execute(&self, effect: Effect) {
        self.0.effects.borrow_mut().push(effect);
    }
    fn shutdown(&mut self) -> ShutdownReport {
        self.0.shutdowns.set(self.0.shutdowns.get() + 1);
        ShutdownReport::default()
    }
}
impl Recorder {
    fn starts(&self) -> usize {
        self.effects
            .borrow()
            .iter()
            .filter(|e| matches!(e, Effect::Start(_)))
            .count()
    }
    fn cancels(&self) -> usize {
        self.effects
            .borrow()
            .iter()
            .filter(|e| matches!(e, Effect::Cancel))
            .count()
    }
}

struct Harness {
    view: Entity<RobotRunApp>,
    cx: &'static mut VisualTestContext,
    engine: Recorder,
    events: Sender<CoreEvent>,
    _artifacts: tempfile::TempDir,
}

fn demo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo")
}

fn open(cx: &mut TestAppContext) -> Harness {
    let artifacts = tempfile::tempdir().unwrap();
    let config = Config {
        output_dir: artifacts.path().join("results"),
        ..Config::default()
    };
    let session = Session::new(discovery::discover(&demo(), true).unwrap(), config, true);
    let engine = Recorder::default();
    let link = Box::new(RecordingLink(engine.clone()));
    let (events, receiver) = channel(256);
    cx.update(|cx| {
        app::init(cx);
        input::bind_keys(cx);
        app::bind_keys(cx);
    });
    let window =
        cx.add_window(|window, cx| RobotRunApp::new(session, link, Some(receiver), window, cx));
    let view = window.root(cx).unwrap();
    let vcx = VisualTestContext::from_window(*window, cx).into_mut();
    vcx.run_until_parked();
    Harness {
        view,
        cx: vcx,
        engine,
        events,
        _artifacts: artifacts,
    }
}

impl Harness {
    fn read<R>(&mut self, f: impl FnOnce(&RobotRunApp) -> R) -> R {
        self.view.read_with(self.cx, |app, _| f(app))
    }
    fn sent(&mut self) -> Vec<Command> {
        self.read(|app| app.sent().to_vec())
    }
    /// Click the centre of the element rendered with `debug_selector(selector)`.
    fn click(&mut self, selector: &str) {
        let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
        let bounds = self
            .cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not rendered"));
        self.cx.simulate_click(bounds.center(), Modifiers::none());
    }
    fn rendered(&mut self, selector: &str) -> bool {
        let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
        // Draw the latest state first.
        self.cx.update(|window, _| window.refresh());
        self.cx.debug_bounds(selector).is_some()
    }
    fn suite(&mut self, prefix: &str) -> Node {
        self.read(|app| {
            app.session()
                .tree()
                .nodes()
                .iter()
                .find(|n| n.kind == NodeKind::Suite && n.label.starts_with(prefix))
                .unwrap()
                .clone()
        })
    }
    fn send(&mut self, event: CoreEvent) {
        self.events.try_send(event).unwrap();
        self.cx.run_until_parked();
    }
    /// Select suite T01 and confirm its run through the rendered buttons.
    fn start_run(&mut self) -> Node {
        let suite = self.suite("T01");
        self.click(&format!("checkbox {}", suite.key));
        self.click("run-selected");
        self.click("review-run");
        assert_eq!(self.engine.starts(), 1);
        suite
    }
}

#[gpui::test]
fn the_tree_renders_exactly_core_visible_rows(cx: &mut TestAppContext) {
    let mut h = open(cx);
    let (rows, keys) = h.read(|app| {
        let session = app.session();
        let keys: Vec<String> = session
            .tree()
            .visible()
            .iter()
            .map(|&i| session.tree().nodes()[i].key.clone())
            .collect();
        (vm::tree_rows(session, app.state()), keys)
    });
    assert!(!keys.is_empty());
    assert_eq!(
        rows.iter().map(|r| &r.key).collect::<Vec<_>>(),
        keys.iter().collect::<Vec<_>>()
    );
    for key in &keys {
        assert!(
            h.rendered(&format!("row {key}")),
            "row {key} is not rendered"
        );
    }
    // Collapsing through the chevron hides the children, as core says.
    let suite = h.suite("T01");
    h.click(&format!("chevron {}", suite.key));
    assert_eq!(
        h.sent(),
        [Command::ToggleExpanded {
            key: suite.key.clone()
        }]
    );
    let rows = h.read(|app| vm::tree_rows(app.session(), app.state()));
    assert_eq!(rows.len(), keys.len() - suite.tests.len());
    assert!(rows.iter().any(|r| r.key == suite.key && !r.expanded));
    // gpui 0.2.2 never clears `debug_bounds`, so absence cannot be asserted on
    // the rendered frame; the view model above is what the list renders.
}

#[gpui::test]
fn clicking_a_checkbox_sends_toggle_selection(cx: &mut TestAppContext) {
    let mut h = open(cx);
    let suite = h.suite("T02");
    h.click(&format!("checkbox {}", suite.key));
    assert_eq!(
        h.sent(),
        [Command::ToggleSelection {
            key: suite.key.clone()
        }]
    );
    assert_eq!(
        h.read(|app| app.session().selected().len()),
        suite.tests.len()
    );
    // Clicking the row focuses it without a command; Run this test reviews it.
    h.click(&format!("row {}", suite.key));
    assert_eq!(
        h.read(|app| app.state().focused.clone()),
        Some(suite.key.clone())
    );
    h.click("run-this");
    assert_eq!(
        h.sent().last(),
        Some(&Command::ReviewNode {
            key: suite.key.clone()
        })
    );
    assert!(h.rendered("review-sheet"));
}

#[gpui::test]
fn typing_a_search_filters_live(cx: &mut TestAppContext) {
    let mut h = open(cx);
    let all = h.read(|app| app.session().matching().len());
    let search = h.read(|app| app.search_input().clone());
    h.cx.update(|window, cx| window.focus(&search.focus_handle(cx)));
    h.cx.simulate_input("T01");
    assert!(h.sent().contains(&Command::SetFilterField {
        field: FilterField::Search,
        value: "T01".into()
    }));
    let matching = h.read(|app| app.session().matching().len());
    assert!(matching > 0 && matching < all, "{matching} of {all}");
}

#[gpui::test]
fn an_invalid_tag_expression_disables_apply_and_cancel_restores(cx: &mut TestAppContext) {
    let mut h = open(cx);
    let tags = h.read(|app| app.tags_input().clone());
    h.cx.update(|window, cx| window.focus(&tags.focus_handle(cx)));
    h.cx.run_until_parked();
    h.cx.simulate_input("NOT");
    let sent = h.sent();
    assert_eq!(sent.first(), Some(&Command::BeginFilterEdit));
    assert_eq!(
        sent.last(),
        Some(&Command::SetFilterField {
            field: FilterField::Expression,
            value: "NOT".into()
        })
    );
    assert!(h.read(|app| app.session().filter_error().is_some()));
    assert!(!h.read(|app| vm::apply_enabled(app.session())));
    // The disabled Apply button sends nothing.
    let before = h.sent().len();
    h.click("apply");
    assert_eq!(h.sent().len(), before);
    // Cancel restores the applied filter and the box text.
    h.click("cancel-filter");
    assert_eq!(h.sent().last(), Some(&Command::CancelFilterEdit));
    assert!(h.read(|app| app.session().filter_error().is_none()));
    assert_eq!(
        tags.read_with(h.cx, |input, _| input.text().to_string()),
        ""
    );
    assert!(!h.read(|app| app.session().editing_filter()));
}

#[gpui::test]
fn run_selected_shows_the_plan_and_confirm_starts_it(cx: &mut TestAppContext) {
    let mut h = open(cx);
    let suite = h.suite("T01");
    h.click(&format!("checkbox {}", suite.key));
    h.click("run-selected");
    assert_eq!(h.sent().last(), Some(&Command::ReviewSelection));
    assert!(h.rendered("review-sheet") && h.rendered("review-command"));
    let (command, shown) = h.read(|app| {
        let review = app.session().review().unwrap();
        let plan = review.plan.as_ref().unwrap();
        (plan.command_display(), vm::review_view(review).command)
    });
    assert_eq!(shown, Some(command.clone()));
    assert_eq!(h.engine.starts(), 0, "nothing starts before confirmation");
    h.click("review-run");
    assert_eq!(h.sent().last(), Some(&Command::ConfirmRun));
    let effects = h.engine.effects.borrow();
    let [Effect::Start(plan)] = effects.as_slice() else {
        panic!("expected one Start, got {effects:?}");
    };
    assert_eq!(plan.command_display(), command);
    assert_eq!(plan.test_ids.len(), suite.tests.len());
    drop(effects);
    assert!(
        h.read(|app| app.session().review().is_none()),
        "the sheet closed"
    );
    assert!(h.read(|app| app.session().run().active()));
    assert_eq!(h.read(|app| app.state().tab), Tab::Output);
}

#[gpui::test]
fn cancel_during_a_run_asks_then_routes_cancel(cx: &mut TestAppContext) {
    let mut h = open(cx);
    h.start_run();
    // Engine events arrive through the real drain task.
    h.send(CoreEvent::Launched);
    h.send(CoreEvent::Output {
        stderr: false,
        line: "Running T01".into(),
    });
    assert_eq!(
        h.read(|app| app.session().run().logs.back().cloned()),
        Some((false, "Running T01".into()))
    );
    h.click("cancel-run");
    assert_eq!(h.sent().last(), Some(&Command::RequestCancel));
    assert!(h.rendered("cancel-sheet"));
    assert_eq!(
        h.engine.cancels(),
        0,
        "nothing is cancelled before confirmation"
    );
    h.click("cancel-keep");
    assert!(!h.read(|app| GuiState::cancel_visible(app.session())));
    assert_eq!(h.sent().last(), Some(&Command::DismissCancel));
    assert_eq!(h.engine.cancels(), 0);
    h.click("cancel-run");
    h.click("cancel-stop");
    assert_eq!(h.sent().last(), Some(&Command::ConfirmCancel));
    assert_eq!(h.engine.cancels(), 1);
    h.send(CoreEvent::Finished {
        code: Some(253),
        cancelled: true,
        elapsed: Duration::from_millis(300),
        results: Ok(RunResults::default()),
    });
    assert!(!h.read(|app| app.session().run().active()));
    assert_eq!(h.read(|app| app.state().tab), Tab::Results);
    assert_eq!(h.read(|app| app.notice().to_string()), "Run cancelled");
    assert_eq!(h.engine.shutdowns.get(), 0);
}

#[gpui::test]
fn closing_an_idle_window_reaps_the_engine(cx: &mut TestAppContext) {
    let mut h = open(cx);
    assert!(h.cx.simulate_close());
    assert_eq!(h.sent(), [Command::Quit]);
    assert_eq!(h.engine.shutdowns.get(), 1);
    assert!(!h.cx.has_pending_prompt());
}

#[gpui::test]
fn closing_during_a_run_asks_first(cx: &mut TestAppContext) {
    let mut h = open(cx);
    h.start_run();
    h.send(CoreEvent::Launched);
    assert!(!h.cx.simulate_close(), "the window stays open while asking");
    assert!(h.cx.has_pending_prompt());
    assert_eq!(h.engine.shutdowns.get(), 0);
    h.cx.simulate_prompt_answer(KEEP_RUNNING);
    h.cx.run_until_parked();
    assert_eq!(h.sent().last(), Some(&Command::DismissCancel));
    assert!(h.read(|app| app.session().cancel_prompt().is_none()));
    assert_eq!((h.engine.shutdowns.get(), h.engine.cancels()), (0, 0));
    assert_eq!(h.cx.windows().len(), 1);

    assert!(!h.cx.simulate_close());
    h.cx.simulate_prompt_answer(STOP_AND_CLOSE);
    h.cx.run_until_parked();
    assert_eq!(h.engine.cancels(), 1, "the run is cancelled");
    assert_eq!(h.engine.shutdowns.get(), 1, "then the engine is reaped");
    assert!(h.cx.windows().is_empty(), "and the window closes");
}

#[gpui::test]
fn the_theme_switch_recolours_the_window(cx: &mut TestAppContext) {
    let mut h = open(cx);
    assert_eq!(
        h.read(|app| app.theme_preference()),
        ThemePreference::System
    );
    h.click("theme-dark");
    assert_eq!(h.read(|app| app.theme_preference()), ThemePreference::Dark);
    let (palette, kit_dark) = h.cx.update(|_, cx| {
        (
            Palette::get(cx),
            gpui_component::Theme::global(cx).is_dark(),
        )
    });
    assert!(palette.dark && kit_dark, "our palette and the kit agree");
    h.click("theme-light");
    let palette = h.cx.update(|_, cx| Palette::get(cx));
    assert!(!palette.dark);
    assert_eq!(h.read(|app| app.theme_preference()), ThemePreference::Light);
    // The theme is view state: no command reaches the session.
    assert!(h.sent().is_empty());
}

#[gpui::test]
fn a_failure_card_reveals_its_test(cx: &mut TestAppContext) {
    let mut h = open(cx);
    let suite = h.start_run();
    h.send(CoreEvent::Launched);
    let results = h.read(|app| {
        let project = app.session().project();
        suite
            .tests
            .iter()
            .enumerate()
            .map(|(i, &t)| {
                let test = &project.tests[t];
                TestResult {
                    name: test.name.clone(),
                    long_name: format!("{}.{}", test.suite_name, test.name),
                    source: Some(test.path.clone()),
                    line: Some(test.start_line),
                    status: if i == 1 { Status::Fail } else { Status::Pass },
                    message: if i == 1 { "boom".into() } else { String::new() },
                    start: None,
                    elapsed: None,
                }
            })
            .collect()
    });
    h.send(CoreEvent::Finished {
        code: Some(1),
        cancelled: false,
        elapsed: Duration::from_millis(900),
        results: Ok(RunResults {
            tests: results,
            ..Default::default()
        }),
    });
    assert!(h.rendered("dashboard") && h.rendered("progress-bar"));
    assert!(h.rendered("tile 0"), "the test map shows the plan");
    assert_eq!(h.read(|app| app.state().tab), Tab::Results);
    assert!(h.rendered("failure 0"));
    h.click("failure 0");
    let failed = h.read(|app| {
        let session = app.session();
        let test = suite.tests[1];
        session
            .tree()
            .nodes()
            .iter()
            .find(|n| n.kind == NodeKind::Test && n.tests == [test])
            .unwrap()
            .key
            .clone()
    });
    assert_eq!(h.read(|app| app.state().focused.clone()), Some(failed));
    assert_eq!(h.read(|app| app.state().tab), Tab::Source);
    assert!(
        h.sent()
            .iter()
            .all(|c| !matches!(c, Command::ReviewNode { .. }))
    );

    // The test map: by family (one row per suite file) or as one grid.
    // (gpui keeps debug bounds of earlier frames, so only presence is checked.)
    assert!(h.rendered("suite group 0"));
    h.click("map-whole");
    assert_eq!(h.read(|app| app.state().map_view), vm::MapView::Whole);
    assert!(h.rendered("tile 0"));
    h.click("map-families");
    assert_eq!(h.read(|app| app.state().map_view), vm::MapView::Families);

    // The pane folds the dashboard away, then the side columns, and back.
    h.click("pane-tall");
    assert_eq!(h.read(|app| app.state().pane), vm::PaneSize::Tall);
    h.click("pane-full");
    assert_eq!(h.read(|app| app.state().pane), vm::PaneSize::Full);
    h.click("pane-full");
    assert_eq!(h.read(|app| app.state().pane), vm::PaneSize::Split);
    assert!(h.rendered("dashboard") && h.rendered("failure 0"));
}

/// A second project on disk: one suite file with one test.
fn other_project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("login.robot"),
        "*** Test Cases ***\nUser Can Log In\n    No Operation\n",
    )
    .unwrap();
    dir
}

#[gpui::test]
fn switching_profiles_opens_another_suite_on_a_fresh_engine(cx: &mut TestAppContext) {
    let mut h = open(cx);
    let home = tempfile::tempdir().unwrap();
    let other = other_project();
    let profiles_path = home.path().join("config/robotrun/gui-profiles.toml");
    let profiles = Profiles {
        last: None,
        profiles: vec![Profile {
            name: "Login".into(),
            root: other.path().to_path_buf(),
            python: None,
        }],
    };
    let launch = Launch {
        dirs: Dirs {
            home: home.path().to_path_buf(),
            config_home: home.path().join("config"),
            state_home: home.path().join("state"),
        },
        config: None,
        respect_gitignore: true,
        overrides: ConfigOverrides {
            output_dir: Some(home.path().join("results")),
            ..Default::default()
        },
    };
    let path = profiles_path.clone();
    h.view.update_in(h.cx, |app, window, cx| {
        app.set_profiles(
            ProfileSetup {
                launch,
                path: Some(path),
                profiles,
                active: None,
                warning: None,
            },
            window,
            cx,
        );
    });
    h.click("profile-switch");
    assert!(h.read(|app| app.profiles_open()));
    assert!(h.rendered("profiles-sheet") && h.rendered("profile 0"));
    h.click("profile-open 0");
    h.cx.run_until_parked();
    assert!(!h.read(|app| app.profiles_open()));
    let opened = h.read(|app| {
        let tests = &app.session().project().tests;
        (
            tests.len(),
            tests[0].name.clone(),
            app.active_profile().map(str::to_owned),
        )
    });
    assert_eq!(opened, (1, "User Can Log In".into(), Some("Login".into())));
    // The demo's engine was shut down; the new project is remembered.
    assert_eq!(h.engine.shutdowns.get(), 1);
    let (saved, _) = Profiles::load(&profiles_path);
    assert_eq!(saved.last.as_deref(), Some("Login"));
    assert!(h.rendered("profile-switch"));
}
