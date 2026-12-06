//! Parity: the TUI (`robotrun::app::App`) and the GUI (`view_model::map_action`)
//! drive `robotrun-core` identically. Both start from a `Session` on
//! examples/demo and play one scenario — filter by tag, select two tests,
//! review and run them, see one fail, rerun the failure — with simulated engine
//! events instead of a real engine. Each front-end sends its commands to its own
//! session; the engine effects it hands its loop are recorded, not executed.
//!
//! Normalisation rule for comparing command sequences: consecutive
//! `SetFilterField` commands on the same field collapse into the last one. The
//! TUI types one character at a time (one command per key); the GUI sends the
//! whole text at once. Nothing else is rewritten.
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use robotrun::app::App;
use robotrun_core::{
    config::Config,
    discovery,
    execution::{
        ExecutionPlan, Scope,
        results::{RunResults, Status, TestResult},
    },
    model::Project,
    protocol::{Command, CoreEvent, Effect, FilterField},
    session::{CancelPrompt, RunPhase, Session},
    tree::NodeKind,
};
use robotrun_gui::view_model::{GuiState, UiAction, map_action, route_view};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

/// Matches five demo tests across all three suites.
const EXPRESSION: &str = "smoke OR unstable";
/// Fails in the first run, passes in the rerun.
const FLAKY: &str = "T01-TC02 Invalid Password";
const STEADY: &str = "T02-TC01 Required Fields Are Enforced";

/// Collapse consecutive `SetFilterField` commands on the same field into the last value.
fn normalise(commands: &[Command]) -> Vec<Command> {
    let mut out: Vec<Command> = Vec::with_capacity(commands.len());
    for command in commands {
        if let (
            Some(Command::SetFilterField { field, value }),
            Command::SetFilterField {
                field: next,
                value: latest,
            },
        ) = (out.last_mut(), command)
            && field == next
        {
            value.clone_from(latest);
            continue;
        }
        out.push(command.clone());
    }
    out
}

#[test]
fn normalise_collapses_only_consecutive_edits_of_one_field() {
    let set = |field, value: &str| Command::SetFilterField {
        field,
        value: value.into(),
    };
    let commands = [
        Command::BeginFilterEdit,
        set(FilterField::Expression, "s"),
        set(FilterField::Expression, "sm"),
        set(FilterField::Expression, "smoke"),
        set(FilterField::Search, "l"),
        set(FilterField::Search, "lo"),
        set(FilterField::Expression, "x"),
        Command::ApplyFilterEdit,
        set(FilterField::Expression, "y"),
        Command::ClearSelection,
    ];
    assert_eq!(
        normalise(&commands),
        [
            Command::BeginFilterEdit,
            set(FilterField::Expression, "smoke"),
            set(FilterField::Search, "lo"),
            set(FilterField::Expression, "x"),
            Command::ApplyFilterEdit,
            set(FilterField::Expression, "y"),
            Command::ClearSelection,
        ]
    );
    assert!(normalise(&[]).is_empty());
}

// ---- what the front-ends hand their event loop ----

/// An `ExecutionPlan` minus its timestamped output directory.
#[derive(Debug, PartialEq, Eq)]
struct PlanView {
    root: PathBuf,
    program: String,
    /// With the output directory replaced by `<output>`.
    args: Vec<String>,
    cwd: PathBuf,
    test_ids: Vec<String>,
    scope: Scope,
    selected_suites: Vec<String>,
    filter_expression: String,
    expected_tests: Vec<(String, PathBuf)>,
    source_stamps: Vec<(PathBuf, Option<SystemTime>, u64)>,
    /// The argument file's content (its path lives in the output directory).
    selection_file: Option<String>,
}
impl PlanView {
    fn of(plan: &ExecutionPlan) -> Self {
        let output = plan.output_dir.to_string_lossy();
        Self {
            root: plan.root.clone(),
            program: plan.program.clone(),
            args: (plan.args.iter())
                .map(|arg| arg.replace(output.as_ref(), "<output>"))
                .collect(),
            cwd: plan.cwd.clone(),
            test_ids: plan.test_ids.clone(),
            scope: plan.scope,
            selected_suites: plan.selected_suites.clone(),
            filter_expression: plan.filter_expression.clone(),
            expected_tests: plan.expected_tests.clone(),
            source_stamps: plan.source_stamps.clone(),
            selection_file: plan.selection_file.as_ref().map(|(_, text)| text.clone()),
        }
    }
}

/// An engine effect, or the `Exit` directive, as the event loop receives it.
#[derive(Debug, PartialEq, Eq)]
enum Routed {
    Start(Box<PlanView>),
    Cancel,
    Refresh {
        root: PathBuf,
        respect_gitignore: bool,
    },
    Exit,
}
impl Routed {
    fn of(effect: &Effect) -> Option<Self> {
        Some(match effect {
            Effect::Start(plan) => Self::Start(Box::new(PlanView::of(plan))),
            Effect::Cancel => Self::Cancel,
            Effect::Refresh {
                root,
                respect_gitignore,
            } => Self::Refresh {
                root: root.clone(),
                respect_gitignore: *respect_gitignore,
            },
            Effect::Exit => Self::Exit,
            _ => return None,
        })
    }
}

// ---- the two front-ends ----

fn demo_session() -> Session {
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo");
    let project = discovery::discover(&demo, true).expect("the demo is discoverable");
    Session::new(project, Config::default(), true)
}

/// The TUI as its event loop drives it: keys through `map_key` + `apply`,
/// events through `handle`; both return only engine effects and `Exit`.
struct Tui {
    app: App,
    commands: Vec<Command>,
    routed: Vec<Routed>,
}
impl Tui {
    fn press(&mut self, key: KeyEvent, now: Instant) {
        let commands = self.app.map_key(key);
        self.commands.extend(commands.iter().cloned());
        let effects = self.app.apply(commands, now);
        self.route(effects);
    }
    fn handle(&mut self, event: CoreEvent, now: Instant) {
        let effects = self.app.handle(event, now);
        self.route(effects);
    }
    fn route(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            let routed = Routed::of(&effect);
            self.routed.push(
                routed.unwrap_or_else(|| {
                    panic!("App handed its loop a front-end effect: {effect:?}")
                }),
            );
        }
    }
}

/// The GUI as `robotrun_gui::app::RobotRunApp` drives it, minus gpui:
/// `map_action` → `Session::apply`, `Session::handle` for events; engine
/// effects go to the engine link, everything else through `route_view`.
struct Gui {
    session: Session,
    state: GuiState,
    commands: Vec<Command>,
    routed: Vec<Routed>,
}
impl Gui {
    fn act(&mut self, action: UiAction, now: Instant) {
        let resync = matches!(action, UiAction::ApplyTags | UiAction::CancelTags);
        for command in map_action(&mut self.state, action, &self.session) {
            self.commands.push(command.clone());
            let effects = self.session.apply(command, now);
            self.route(effects);
        }
        if resync {
            self.state.sync_filter(&self.session);
        }
    }
    fn handle(&mut self, event: CoreEvent, now: Instant) {
        let effects = self.session.handle(event, now);
        self.route(effects);
    }
    fn route(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            if effect.is_engine() {
                self.routed.extend(Routed::of(&effect));
                continue;
            }
            route_view(&mut self.state, &effect);
            // The GUI closes the window on `Exit`; the TUI's loop returns.
            if matches!(effect, Effect::Exit) {
                self.routed.push(Routed::Exit);
            }
        }
    }
}

/// Both front-ends, fed in lockstep with the same clock. Every step checks
/// parity on its own, so a divergence names the step where it starts.
struct Parity {
    tui: Tui,
    gui: Gui,
    now: Instant,
}
impl Parity {
    fn new() -> Self {
        let gui_session = demo_session();
        Self {
            tui: Tui {
                app: App::new(demo_session()),
                commands: vec![],
                routed: vec![],
            },
            gui: Gui {
                state: GuiState::new(&gui_session),
                session: gui_session,
                commands: vec![],
                routed: vec![],
            },
            now: Instant::now(),
        }
    }
    fn tick(&mut self) -> Instant {
        self.now += Duration::from_millis(250);
        self.now
    }
    fn step(&mut self, name: &str, keys: Vec<KeyEvent>, actions: Vec<UiAction>) {
        let marks = self.marks();
        let now = self.tick();
        for key in keys {
            self.tui.press(key, now);
        }
        for action in actions {
            self.gui.act(action, now);
        }
        self.check(name, marks);
    }
    /// Feed the same simulated engine events to both, each built from its own session.
    fn events(&mut self, name: &str, make: impl Fn(&Project) -> Vec<CoreEvent>) {
        let marks = self.marks();
        let now = self.tick();
        for event in make(self.tui.app.session.project()) {
            self.tui.handle(event, now);
        }
        for event in make(self.gui.session.project()) {
            self.gui.handle(event, now);
        }
        self.check(name, marks);
    }
    fn marks(&self) -> [usize; 4] {
        [
            self.tui.commands.len(),
            self.gui.commands.len(),
            self.tui.routed.len(),
            self.gui.routed.len(),
        ]
    }
    fn check(&self, name: &str, [tc, gc, tr, gr]: [usize; 4]) {
        let (tui, gui) = (&self.tui.commands[tc..], &self.gui.commands[gc..]);
        assert_eq!(
            normalise(tui),
            normalise(gui),
            "step {name:?}: the front-ends sent different commands\n  TUI: {tui:?}\n  GUI: {gui:?}"
        );
        assert_eq!(
            self.tui.routed[tr..],
            self.gui.routed[gr..],
            "step {name:?}: the front-ends handed their loops different engine effects"
        );
        assert_eq!(
            observe(&self.tui.app.session),
            observe(&self.gui.session),
            "step {name:?}: the sessions diverged"
        );
    }
}

// ---- scenario helpers ----

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}
fn chars(text: &str) -> impl Iterator<Item = KeyEvent> + '_ {
    text.chars().map(|c| key(KeyCode::Char(c)))
}
/// The tree key of the test named `name`.
fn test_key(session: &Session, name: &str) -> String {
    let index = test_index(session.project(), name);
    let nodes = session.tree().nodes();
    let node = nodes
        .iter()
        .find(|node| node.kind == NodeKind::Test && node.tests == [index]);
    node.unwrap_or_else(|| panic!("no tree node for {name}"))
        .key
        .clone()
}
fn test_index(project: &Project, name: &str) -> usize {
    let found = project.tests.iter().position(|test| test.name == name);
    found.unwrap_or_else(|| panic!("no demo test {name}"))
}
/// `j`/`k` presses that bring the TUI cursor onto the row of `key`.
fn cursor_to(app: &App, key_of_row: &str) -> Vec<KeyEvent> {
    let row = app
        .session
        .tree()
        .row_of(key_of_row)
        .expect("a visible row");
    let (code, count) = if row >= app.cursor {
        ('j', row - app.cursor)
    } else {
        ('k', app.cursor - row)
    };
    vec![key(KeyCode::Char(code)); count]
}

/// One simulated run: `Launched`, Robot's verbose console for each test, then
/// `Finished` with results that associate with the tests by name, source and line.
fn run(project: &Project, outcomes: &[(&str, Status)]) -> Vec<CoreEvent> {
    let rule = |c: char| c.to_string().repeat(78);
    let mut events = vec![CoreEvent::Launched];
    let mut results = vec![];
    for &(name, status) in outcomes {
        let test = &project.tests[test_index(project, name)];
        let word = match status {
            Status::Pass => "PASS",
            Status::Fail => "FAIL",
            Status::Skip => "SKIP",
        };
        let lines = [
            rule('='),
            format!("{} :: demo suite", test.suite_name),
            rule('='),
            format!("{:<70}| {word} |", test.name),
            rule('-'),
            format!("{:<70}| {word} |", test.suite_name),
            rule('='),
        ];
        events.extend(lines.into_iter().map(|line| CoreEvent::Output {
            stderr: false,
            line,
        }));
        results.push(TestResult {
            name: test.name.clone(),
            long_name: format!("{}.{}", test.suite_name, test.name),
            source: Some(test.path.clone()),
            line: Some(test.start_line),
            status,
            message: match status {
                Status::Fail => "Expected 'denied' but was 'granted'".into(),
                _ => String::new(),
            },
            start: None,
            elapsed: None,
        });
    }
    let failed = outcomes.iter().any(|(_, status)| *status == Status::Fail);
    events.push(CoreEvent::Finished {
        code: Some(i32::from(failed)),
        cancelled: false,
        elapsed: Duration::from_millis(1_500),
        results: Ok(RunResults {
            tests: results,
            ..Default::default()
        }),
    });
    events
}

// ---- what a front-end can observe of a session ----

#[derive(Debug, PartialEq, Eq)]
struct ResultView {
    name: String,
    long_name: String,
    source: Option<PathBuf>,
    line: Option<usize>,
    status: Status,
    message: String,
    /// `Session::result_test_id`.
    test_id: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct Observed {
    selected: BTreeSet<String>,
    /// search, suite, directory, expression
    filter: [String; 4],
    filter_error: Option<String>,
    editing_filter: bool,
    matching: Vec<usize>,
    scope: Scope,
    visible: Vec<String>,
    expanded: BTreeSet<String>,
    review_open: bool,
    cancel_prompt: Option<CancelPrompt>,
    refreshing: bool,
    phase: RunPhase,
    active: bool,
    started: Option<Instant>,
    elapsed: Duration,
    exit_code: Option<i32>,
    cancelled: bool,
    quit_after_cancel: bool,
    logs: Vec<(bool, String)>,
    results: Vec<ResultView>,
    result_by_id: BTreeMap<String, usize>,
    result_error: Option<String>,
    last_plan: Option<PlanView>,
    live: BTreeMap<String, Status>,
    planned: BTreeSet<String>,
    /// `status_of` for every project test.
    statuses: Vec<Option<Status>>,
    running_test: Option<usize>,
    progress: (usize, usize, usize, usize),
}

fn observe(session: &Session) -> Observed {
    let filter = session.filter();
    let tree = session.tree();
    let run = session.run();
    Observed {
        selected: session.selected().iter().cloned().collect(),
        filter: [
            filter.search.clone(),
            filter.suite.clone(),
            filter.directory.clone(),
            filter.expression.clone(),
        ],
        filter_error: session.filter_error().map(str::to_owned),
        editing_filter: session.editing_filter(),
        matching: session.matching().to_vec(),
        scope: session.scope(),
        visible: (tree.visible().iter())
            .map(|&node| tree.nodes()[node].key.clone())
            .collect(),
        expanded: tree.expanded().iter().cloned().collect(),
        review_open: session.review().is_some(),
        cancel_prompt: session.cancel_prompt(),
        refreshing: session.refreshing(),
        phase: run.phase,
        active: run.active(),
        started: run.started,
        elapsed: run.elapsed,
        exit_code: run.exit_code,
        cancelled: run.cancelled,
        quit_after_cancel: run.quit_after_cancel,
        logs: run.logs.iter().cloned().collect(),
        results: (run.results.iter().enumerate())
            .map(|(index, result)| ResultView {
                name: result.name.clone(),
                long_name: result.long_name.clone(),
                source: result.source.clone(),
                line: result.line,
                status: result.status,
                message: result.message.clone(),
                test_id: session.result_test_id(index).map(str::to_owned),
            })
            .collect(),
        result_by_id: (run.result_by_id.iter())
            .map(|(id, &index)| (id.clone(), index))
            .collect(),
        result_error: run.result_error.clone(),
        last_plan: run.last_plan.as_ref().map(PlanView::of),
        live: (run.live.iter())
            .map(|(id, &status)| (id.clone(), status))
            .collect(),
        planned: run.planned.iter().cloned().collect(),
        statuses: (0..session.project().tests.len())
            .map(|test| session.status_of(test))
            .collect(),
        running_test: session.running_test(),
        progress: session.progress(),
    }
}

// ---- the scenario ----

#[test]
fn tui_and_gui_drive_the_core_identically() {
    let mut parity = Parity::new();
    let session = &parity.gui.session;
    let (flaky, steady) = (test_key(session, FLAKY), test_key(session, STEADY));
    let project = session.project();
    let id = |name| project.tests[test_index(project, name)].id.clone();
    let (flaky_id, steady_id) = (id(FLAKY), id(STEADY));

    // Filter popup, expression field, type, close the field, apply.
    let mut keys = vec![key(KeyCode::Char('f')), key(KeyCode::Char('e'))];
    keys.extend(chars(EXPRESSION));
    keys.extend([key(KeyCode::Enter), key(KeyCode::Enter)]);
    parity.step(
        "apply the tag filter",
        keys,
        vec![
            UiAction::FocusTags,
            UiAction::EditTags(EXPRESSION.into()),
            UiAction::ApplyTags,
        ],
    );
    let session = &parity.gui.session;
    let matching: BTreeSet<&str> = (session.matching().iter())
        .map(|&test| session.project().tests[test].name.as_str())
        .collect();
    assert_eq!(
        matching,
        BTreeSet::from([
            "T01-TC01 Valid Login",
            "T01-TC02 Invalid Password",
            "T01-TC04 Session Expired",
            "T02-TC01 Required Fields Are Enforced",
            "T03-TC01 System Initialization",
        ])
    );
    assert_eq!(parity.gui.state.tags, EXPRESSION);

    for (name, key_of_row) in [
        ("select the flaky test", &flaky),
        ("select the steady test", &steady),
    ] {
        let mut keys = cursor_to(&parity.tui.app, key_of_row);
        keys.push(key(KeyCode::Char(' ')));
        let action = UiAction::ToggleCheckbox {
            key: key_of_row.clone(),
        };
        parity.step(name, keys, vec![action]);
    }

    parity.step(
        "review and run the selection",
        vec![key(KeyCode::Char('r')), key(KeyCode::Enter)],
        vec![UiAction::RunSelected, UiAction::ConfirmRun],
    );
    parity.events("first run: one failure", |project| {
        let mut events = run(project, &[(FLAKY, Status::Fail), (STEADY, Status::Pass)]);
        // Check the console marked live statuses before the results land.
        events.pop();
        events
    });
    assert_eq!(
        parity.gui.session.run().live.get(&flaky_id),
        Some(&Status::Fail)
    );
    parity.events("first run: results", |project| {
        let mut events = run(project, &[(FLAKY, Status::Fail), (STEADY, Status::Pass)]);
        events.split_off(events.len() - 1)
    });

    parity.step(
        "rerun the failure",
        vec![key(KeyCode::Char('F')), key(KeyCode::Enter)],
        vec![UiAction::RerunFailed, UiAction::ConfirmRun],
    );
    parity.events("second run: passes", |project| {
        run(project, &[(FLAKY, Status::Pass)])
    });

    // (a) The same commands, after normalisation.
    let set = |value: &str| Command::SetFilterField {
        field: FilterField::Expression,
        value: value.into(),
    };
    let expected = [
        Command::BeginFilterEdit,
        set(EXPRESSION),
        Command::ApplyFilterEdit,
        Command::ToggleSelection { key: flaky.clone() },
        Command::ToggleSelection {
            key: steady.clone(),
        },
        Command::ReviewSelection,
        Command::ConfirmRun,
        Command::ReviewFailed,
        Command::ConfirmRun,
    ];
    assert_eq!(normalise(&parity.tui.commands), expected);
    assert_eq!(normalise(&parity.gui.commands), expected);
    // The TUI typed the expression key by key; the GUI sent it whole.
    assert_eq!(
        parity.tui.commands.len(),
        expected.len() - 1 + EXPRESSION.len()
    );
    assert_eq!(parity.gui.commands.len(), expected.len());

    // (b) The same engine effects: two starts and nothing else.
    assert_eq!(parity.tui.routed, parity.gui.routed);
    let starts: Vec<_> = (parity.gui.routed.iter())
        .map(|routed| match routed {
            Routed::Start(plan) => (BTreeSet::from_iter(plan.test_ids.clone()), plan.scope),
            other => panic!("unexpected engine effect {other:?}"),
        })
        .collect();
    // An applied filter makes a selection review default to "selected matching".
    assert_eq!(
        starts,
        [
            (
                BTreeSet::from([flaky_id.clone(), steady_id.clone()]),
                Scope::SelectedMatching
            ),
            (BTreeSet::from([flaky_id.clone()]), Scope::Selected),
        ]
    );
    assert!(!parity.gui.state.close_requested);

    // (c) The same observable session, and it is the one the scenario implies.
    let (tui, gui) = (
        observe(&parity.tui.app.session),
        observe(&parity.gui.session),
    );
    assert_eq!(tui, gui);
    assert_eq!(gui.selected, BTreeSet::from([flaky_id.clone(), steady_id]));
    assert_eq!(gui.filter[3], EXPRESSION);
    assert_eq!(gui.matching.len(), 5);
    assert!(!gui.review_open && gui.cancel_prompt.is_none());
    assert!(!gui.active && gui.phase == RunPhase::Idle);
    assert_eq!(gui.results.len(), 1);
    assert_eq!(gui.result_by_id, BTreeMap::from([(flaky_id, 0)]));
    let flaky_index = test_index(parity.gui.session.project(), FLAKY);
    assert_eq!(gui.statuses[flaky_index], Some(Status::Pass));
    assert_eq!(gui.exit_code, Some(0));
}
