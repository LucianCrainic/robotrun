//! Unit-test fixtures. Product state is reached only through commands and
//! engine events, the way the event loop reaches it.
use crate::app::{App, Opener};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend, buffer::Buffer};
use robotrun_core::{
    config::Config,
    discovery::discover,
    execution::{
        ExecutionPlan, Scope,
        results::{RunResults, Status, TestResult},
    },
    model::{Project, Suite, Test},
    protocol::{Command, CoreEvent, Effect, FilterField},
    session::Session,
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tempfile::TempDir;

/// Tests `id{i}` of `Project.Suite` in `sub/suite.robot` below `root`.
pub fn small_project(root: &Path, names: &[&str]) -> Project {
    let path = root.join("sub/suite.robot");
    Project {
        root: root.to_owned(),
        tests: (names.iter().enumerate())
            .map(|(i, name)| Test {
                id: format!("id{i}"),
                name: (*name).into(),
                suite_name: "Project.Suite".into(),
                path: path.clone(),
                ..Test::default()
            })
            .collect(),
        suites: vec![Suite {
            name: "Suite".into(),
            long_name: "Project.Suite".into(),
            path,
            tests: (0..names.len()).collect(),
        }],
        ..Project::default()
    }
}
pub const NAMES: [&str; 3] = ["Test 0", "Test 1", "Test 2"];
/// A temporary, existing root, so plans resolve a real working directory.
pub fn root() -> (TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    (directory, root)
}
/// An app that records instead of opening files and shows paths without `~`.
pub fn app_for(project: Project) -> App {
    let mut app = App::new(Session::new(project, Config::default(), true));
    app.opener = Opener::Record(vec![]);
    app.home = None;
    app
}
/// Rows: sub/, Suite, Test 0, Test 1, Test 2.
pub fn small() -> (TempDir, App) {
    let (directory, root) = root();
    (directory, app_for(small_project(&root, &NAMES)))
}
/// Rows: T01, three tests, T02, two tests.
pub fn families() -> App {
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
    app_for(project)
}
pub fn write_files(root: &Path, files: &[(&str, &str)]) {
    for (relative, text) in files {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}
/// A discovered on-disk project.
pub fn disk(files: &[(&str, &str)]) -> (TempDir, App) {
    let directory = tempfile::tempdir().unwrap();
    write_files(directory.path(), files);
    let project = discover(directory.path(), true).unwrap();
    (directory, app_for(project))
}
pub const THREE: &str =
    "*** Test Cases ***\nOne\n    No Operation\nTwo\n    No Operation\nThree\n    No Operation\n";
pub fn demo_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../robotrun-core/tests/fixtures/demo")
}
pub fn demo() -> App {
    app_for(discover(&demo_path(), true).unwrap())
}

// ---- input ----

pub fn press(app: &mut App, code: KeyCode) -> Vec<Effect> {
    app.key(KeyEvent::new(code, KeyModifiers::NONE), Instant::now())
}
pub fn ctrl(app: &mut App, c: char) -> Vec<Effect> {
    app.key(
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL),
        Instant::now(),
    )
}
pub fn typing(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}
/// Freeze the app's clock past the delete confirmation's pause, so the next
/// key answers it.
pub fn after_pause(app: &mut App) {
    app.clock.instant = Some(app.clock.now() + crate::app::DELETE_PAUSE);
}
pub fn command(app: &mut App, command: Command) -> Vec<Effect> {
    app.apply(vec![command], Instant::now())
}
pub fn event(app: &mut App, event: CoreEvent) -> Vec<Effect> {
    app.handle(event, Instant::now())
}

// ---- lookups ----

/// The key of any node (visible or not) with this label.
pub fn key_of(app: &App, label: &str) -> String {
    let nodes = app.session.tree().nodes();
    let node = nodes.iter().find(|n| n.label == label);
    node.unwrap_or_else(|| panic!("no node {label}"))
        .key
        .clone()
}
pub fn row(app: &App, label: &str) -> Option<usize> {
    let nodes = app.session.tree().nodes();
    let node = nodes.iter().find(|n| n.label == label)?;
    app.session.tree().row_of(&node.key)
}
pub fn id_of(app: &App, name: &str) -> String {
    let tests = &app.session.project().tests;
    tests.iter().find(|t| t.name == name).unwrap().id.clone()
}
pub fn names(app: &App, ids: &[String]) -> Vec<String> {
    let tests = &app.session.project().tests;
    let mut names: Vec<_> = ids
        .iter()
        .map(|id| tests.iter().find(|t| &t.id == id).unwrap().name.clone())
        .collect();
    names.sort();
    names
}
pub fn preview(app: &App) -> &ExecutionPlan {
    let review = app.session.review().expect("an open review");
    review.plan.as_ref().expect("a runnable review")
}
pub fn preview_names(app: &App) -> Vec<String> {
    names(app, &preview(app).test_ids)
}
pub fn started(effects: Vec<Effect>) -> ExecutionPlan {
    effects
        .into_iter()
        .find_map(|effect| match effect {
            Effect::Start(plan) => Some(*plan),
            _ => None,
        })
        .expect("a started run")
}

// ---- runs ----

/// Review every test of the node with `label` and start it.
pub fn start(app: &mut App, label: &str) -> ExecutionPlan {
    let key = key_of(app, label);
    let commands = vec![Command::ReviewNode { key }, Command::ConfirmRun];
    started(app.apply(commands, Instant::now()))
}
pub fn result(long_name: &str, status: Status) -> TestResult {
    TestResult {
        name: long_name.rsplit('.').next().unwrap().into(),
        long_name: long_name.into(),
        source: None,
        line: None,
        status,
        message: String::new(),
        start: None,
        elapsed: None,
    }
}
pub fn results(tests: Vec<TestResult>) -> Result<RunResults, String> {
    Ok(RunResults {
        tests,
        ..Default::default()
    })
}
pub fn finish(app: &mut App, results: Result<RunResults, String>) -> Vec<Effect> {
    event(
        app,
        CoreEvent::Finished {
            code: Some(0),
            cancelled: false,
            elapsed: Duration::ZERO,
            results,
        },
    )
}
pub fn console(app: &mut App, stderr: bool, lines: &[&str]) -> Vec<Effect> {
    let mut effects = vec![];
    for line in lines {
        let line = (*line).to_owned();
        effects.extend(event(app, CoreEvent::Output { stderr, line }));
    }
    effects
}
pub const SUITE_HEADER: [&str; 3] = [
    "========================================",
    "Project.Suite :: docs",
    "========================================",
];

// ---- screens ----

pub fn draw(app: &mut App, width: u16, height: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| crate::ui::render(frame, app))
        .unwrap();
    terminal.backend().buffer().clone()
}
pub fn rows(buffer: &Buffer) -> Vec<String> {
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect()
        })
        .collect()
}
pub fn screen(app: &mut App, width: u16, height: u16) -> String {
    rows(&draw(app, width, height)).join("\n")
}
/// The footer row at `width` columns, trimmed.
pub fn footer_row(app: &mut App, width: u16) -> String {
    let row = rows(&draw(app, width, 24)).pop().unwrap_or_default();
    row.trim().to_owned()
}

// ---- session state ----

pub fn set_scope(app: &mut App, scope: Scope) {
    for _ in 0..4 {
        if app.session.scope() == scope {
            return;
        }
        command(app, Command::CycleScope { forward: true });
    }
    panic!("scope {scope:?} not reachable");
}
pub fn set_field(app: &mut App, field: FilterField, value: &str) {
    let value = value.to_owned();
    command(app, Command::SetFilterField { field, value });
}
pub fn select(app: &mut App, id: &str) {
    if !app.session.selected().contains(id) {
        let key = id.to_owned();
        command(app, Command::ToggleSelection { key });
    }
}
/// Final results for the named tests, installed without a run and without
/// the status flashes they trigger.
pub fn statuses(app: &mut App, tests: &[(&str, Status)]) {
    let project = app.session.project();
    let tests = (tests.iter())
        .map(|(name, status)| {
            let test = project.tests.iter().find(|t| t.name == *name).unwrap();
            result(&format!("{}.{}", test.suite_name, test.name), *status)
        })
        .collect();
    finish(app, results(tests));
    app.flashes.clear();
    app.finished_at = None;
}

/// `count` runs of the project in progress, as discovery finds them at
/// startup: the newest is being adopted, the others are listed.
pub fn live_runs(app: &mut App, count: usize) {
    use robotrun_core::execution::live::{LiveRun, LiveState, Manifest};
    let runs = (0..count)
        .map(|n| {
            let id = format!("run-20261221-10000{n}-0001");
            LiveRun {
                dir: app.session.project().root.join(".robotrun").join(&id),
                manifest: Some(Box::new(Manifest {
                    id: id.clone(),
                    label: format!("Selected tests · run {n}"),
                    started_unix_ms: 1_797_000_000_000 - n as u64 * 60_000,
                    ..Manifest::default()
                })),
                id,
                state: LiveState::Running,
            }
        })
        .collect();
    app.handle(
        robotrun_core::protocol::CoreEvent::LiveRuns(Ok(runs)),
        Instant::now(),
    );
}
