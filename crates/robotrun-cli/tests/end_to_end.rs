//! The TUI front-end against a real Engine and Robot Framework: keys in,
//! effects to the engine, events back, screens drawn on a TestBackend.
//! Enabled with ROBOTRUN_TEST_PYTHON (a Robot Framework 7 Python).
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{Terminal, backend::TestBackend, buffer::Buffer};
use robotrun::{app::App, ui};
use robotrun_core::{
    config::Config,
    discovery,
    engine::Engine,
    execution::ExecutionPlan,
    protocol::{CoreEvent, Effect},
    session::Session,
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Receiver;

fn python() -> Option<String> {
    let python = std::env::var("ROBOTRUN_TEST_PYTHON").ok();
    if python.is_none() {
        eprintln!("skipped: set ROBOTRUN_TEST_PYTHON to a Robot Framework 7 Python");
    }
    python
}
fn demo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../robotrun-core/tests/fixtures/demo")
}
fn app(root: &Path, python: String, output: &Path) -> App {
    let config = Config {
        python: Some(python),
        output_dir: output.to_owned(),
        ..Config::default()
    };
    let project = discovery::discover(root, true).unwrap();
    App::new(Session::new(project, config, true))
}

/// The event loop, headless: keys go through the keymap, engine effects to
/// the engine, events back into the app.
struct Harness {
    app: App,
    engine: Engine,
    events: Receiver<CoreEvent>,
    started: Vec<ExecutionPlan>,
}
impl Harness {
    fn route(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            if let Effect::Start(plan) = &effect {
                self.started.push((**plan).clone());
            }
            assert!(effect.is_engine(), "unexpected {effect:?}");
            self.engine.execute(effect);
        }
    }
    fn press(&mut self, code: KeyCode) {
        let effects = self.app.key(KeyEvent::from(code), Instant::now());
        self.route(effects);
    }
    fn typing(&mut self, text: &str) {
        for c in text.chars() {
            self.press(KeyCode::Char(c));
        }
    }
    /// Feed engine events until `done`.
    async fn until(&mut self, done: impl Fn(&App) -> bool) {
        while !done(&self.app) {
            let event = tokio::time::timeout(Duration::from_secs(120), self.events.recv())
                .await
                .expect("engine went quiet")
                .expect("engine stopped");
            let effects = self.app.handle(event, Instant::now());
            self.route(effects);
        }
    }
    fn draw(&mut self, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| ui::render(frame, &mut self.app))
            .unwrap();
        terminal.backend().buffer().clone()
    }
}
fn rows(buffer: &Buffer) -> Vec<String> {
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect()
        })
        .collect()
}
/// The first text row inside the box whose title row contains `title`.
fn boxed_top(buffer: &Buffer, title: &str) -> String {
    let rows = rows(buffer);
    let top = rows.iter().position(|row| row.contains(title)).unwrap();
    let cells: Vec<&str> = (0..buffer.area.width)
        .map(|x| buffer[(x, top as u16)].symbol())
        .collect();
    let left = cells.iter().position(|c| *c == "╭").unwrap() as u16;
    let right = cells.iter().rposition(|c| *c == "╮").unwrap() as u16;
    // The first row inside the border is padding.
    let y = top as u16 + 2;
    (left + 1..right).map(|x| buffer[(x, y)].symbol()).collect()
}
fn artifacts(plan: &ExecutionPlan) {
    for file in ["output.xml", "log.html", "report.html"] {
        let path = plan.output_dir.join(file);
        assert!(path.is_file(), "{} is missing", path.display());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn filter_select_review_run_and_rerun_failures_through_the_keymap() {
    let Some(python) = python() else { return };
    let output = tempfile::tempdir().unwrap();
    let (engine, events) = Engine::spawn();
    let app = app(&demo(), python, &output.path().join("results"));
    let mut h = Harness {
        app,
        engine,
        events,
        started: vec![],
    };
    let total = h.app.session.project().tests.len();

    // A tag filter in the popup, applied.
    h.press(KeyCode::Char('f'));
    h.press(KeyCode::Char('e'));
    h.typing("smoke OR regression");
    h.press(KeyCode::Enter);
    h.press(KeyCode::Enter);
    assert!(!h.app.session.editing_filter(), "{}", h.app.notice);
    let matching = h.app.session.matching().len();
    assert!(0 < matching && matching < total, "{matching} of {total}");
    for &test in h.app.session.matching() {
        let tags = &h.app.session.project().tests[test].tags;
        assert!(tags.iter().any(|t| t == "smoke" || t == "regression"));
    }

    // Select what matches and review it.
    h.press(KeyCode::Char('a'));
    assert_eq!(h.app.session.selected().len(), matching);
    h.press(KeyCode::Char('r'));
    let review = h.app.session.review().expect("an open review");
    let command = h
        .app
        .display_text(&review.plan.as_ref().unwrap().command_display());
    // The dialog scrolls; read it one line at a time from the top.
    let mut dialog = String::new();
    for _ in 0..80 {
        let screen = h.draw(120, 35);
        dialog.push_str(&boxed_top(&screen, "Review run"));
        h.press(KeyCode::Down);
    }
    let dialog: String = dialog.split_whitespace().collect();
    let command: String = command.split_whitespace().collect();
    assert!(dialog.contains(&command), "{command}\nnot in\n{dialog}");
    h.app.dialog_scroll = 0;

    // Run it to completion.
    h.press(KeyCode::Enter);
    assert_eq!(h.started.len(), 1);
    h.until(|app| !app.session.run().active()).await;
    let run = h.app.session.run();
    assert_eq!(run.result_error, None, "{}", h.app.notice);
    assert_eq!(run.results.len(), matching);
    let (pass, fail, skip, _) = h.app.session.progress();
    assert_eq!(pass + fail + skip, matching);
    assert!(fail > 0, "the demo has failing smoke or regression tests");
    let header = rows(&h.draw(120, 35)).remove(0);
    // Spacing between the glyphs and counts is styling; compare without it.
    let compact: String = header.split_whitespace().collect();
    let counts = format!("✓{pass}✗{fail}↷{skip}");
    assert!(compact.contains(&counts), "{header}");
    artifacts(&h.started[0]);

    // Rerun the failures: a target review, a fresh output directory.
    h.press(KeyCode::Char('F'));
    let target = h.app.session.review().unwrap().target.as_ref().unwrap();
    let plural = if fail == 1 { "" } else { "s" };
    assert_eq!(target.label, format!("{fail} failed test{plural}"));
    assert_eq!(target.ids.len(), fail);
    h.press(KeyCode::Enter);
    assert_eq!(h.started.len(), 2);
    h.until(|app| !app.session.run().active()).await;
    let (first, second) = (&h.started[0], &h.started[1]);
    assert_ne!(first.output_dir, second.output_dir);
    assert_eq!(second.test_ids.len(), fail);
    assert_eq!(h.app.session.run().results.len(), fail);
    artifacts(second);
    assert_eq!(h.app.session.selected().len(), matching, "selection kept");
    let report = h.engine.shutdown().await;
    assert!(!report.had_run, "{report:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_a_running_test_stops_robot_and_reports_it() {
    let Some(python) = python() else { return };
    // The demo plus one test long enough to cancel.
    let project = tempfile::tempdir().unwrap();
    // Sources only: a local run may have left an ignored `.robotrun/` behind.
    for entry in std::fs::read_dir(demo()).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            std::fs::copy(&path, project.path().join(path.file_name().unwrap())).unwrap();
        }
    }
    std::fs::write(
        project.path().join("T99_Slow.robot"),
        "*** Test Cases ***\nT99-TC01 Slow\n    Sleep    60s\n",
    )
    .unwrap();
    let output = tempfile::tempdir().unwrap();
    let (engine, events) = Engine::spawn();
    let app = app(project.path(), python, &output.path().join("results"));
    let mut h = Harness {
        app,
        engine,
        events,
        started: vec![],
    };
    h.press(KeyCode::Char('G'));
    assert_eq!(h.app.current_node().unwrap().label, "T99-TC01 Slow");
    h.press(KeyCode::Char('t'));
    h.press(KeyCode::Enter);
    let started = Instant::now();
    // Robot is running once it prints its first line.
    h.until(|app| !app.session.run().logs.is_empty()).await;
    assert!(h.app.session.run().active());
    h.press(KeyCode::Char('c'));
    assert!(h.app.session.cancel_prompt().is_some());
    h.press(KeyCode::Enter);
    assert_eq!(h.app.notice, "Cancellation requested");
    h.until(|app| !app.session.run().active()).await;
    let run = h.app.session.run();
    assert!(run.cancelled);
    assert_eq!(
        h.app.notice,
        "Execution cancelled. Partial artifacts may be incomplete."
    );
    // Finished arrives after the process group is reaped, long before the sleep ends.
    assert!(started.elapsed() < Duration::from_secs(30));
    let screen = rows(&h.draw(120, 35)).join("\n");
    assert!(screen.contains("Execution cancelled"), "{screen}");
    let report = h.engine.shutdown().await;
    assert!(!report.had_run, "nothing was left running: {report:?}");
}
