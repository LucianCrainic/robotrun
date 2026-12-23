//! Export the real Ratatui buffer as SVG for the design reviews.
//!
//! ```sh
//! cargo run -p robotrun --example snapshot -- out.svg history     # one mode
//! cargo run -p robotrun --example snapshot -- out.txt running     # plain text
//! cargo run -p robotrun --example snapshot -- docs/design/after all
//! ```
//!
//! Every screen is reached the way the event loop reaches it: keys and
//! commands into the app, and simulated engine events (console lines,
//! results, a scanned history, discovered environments) out of a fixed
//! script. The clock is frozen, so frames are reproducible, and the demo
//! project is copied to a scratch directory shown only by relative paths.
//! `ROBOTRUN_SNAPSHOT_PALETTE` (`tokyonight`, `gruvbox`, `solarized-light`)
//! picks the terminal theme of a single mode; `all` writes every mode in
//! every palette as `<palette>-<mode>.svg`.
use anyhow::{Context as _, Result};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Terminal,
    backend::TestBackend,
    buffer::Buffer,
    style::{Color, Modifier},
};
use robotrun::{
    app::{App, Clock, Pane},
    ui,
};
use robotrun_core::{
    config::Config,
    discovery,
    environments::{DiscoveryInput, EnvSource, Environment, Probe},
    execution::{
        ExecutionPlan, Scope,
        results::{RunResults, Status, TestResult},
    },
    history::{Counts, EnvRecord, HistoryEntry, Loaded, RunMeta},
    protocol::{Command, CoreEvent, Effect, FilterField},
    session::{Restore, Session},
};
use std::{
    collections::VecDeque,
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MODES: [&str; 18] = [
    "source",
    "filters",
    "output",
    "results",
    "running",
    "failed",
    "history",
    "history-merge",
    "history-delete",
    "env-picker",
    "zoom-explorer",
    "zoom-detail",
    "stacked",
    "narrow",
    "wide",
    "monitor",
    "monitor-failed",
    "monitor-narrow",
];
/// The home directory the simulated environments live in.
const HOME: &str = "/home/user";
/// 2026-12-06 09:46:00 UTC: the wall clock when the script starts.
const WALL: u64 = 1_796_550_360;
/// The id the live run is shown under (its real id comes from the clock).
const LIVE_ID: &str = "run-20261206-094610-0000";
/// The id an open review's run would get.
const REVIEW_ID: &str = "run-20261206-094603-0000";
/// The console width the simulated Robot prints at.
const CONSOLE: usize = 58;

fn size(mode: &str) -> (u16, u16) {
    match mode {
        "narrow" | "monitor-narrow" => (80, 24),
        "wide" => (200, 50),
        _ => (122, 35),
    }
}

// ---- the simulated project and engine ----

/// The demo's outcome: `(test name prefix, status, message, seconds)`.
const OUTCOME: [(&str, Status, &str, f64); 11] = [
    ("T01-TC01", Status::Pass, "", 0.042),
    ("T01-TC02", Status::Fail, "denied != accepted", 0.031),
    ("T01-TC03", Status::Pass, "", 0.018),
    (
        "T01-TC04",
        Status::Skip,
        "Demonstrates a skipped test",
        0.004,
    ),
    ("T02-TC01", Status::Pass, "", 0.009),
    ("T02-TC02", Status::Pass, "", 0.022),
    ("T02-TC03", Status::Pass, "", 0.006),
    ("T02-TC04", Status::Pass, "", 0.015),
    ("T03-TC01", Status::Pass, "", 1.840),
    ("T03-TC02", Status::Pass, "", 0.007),
    ("T03-TC03", Status::Pass, "", 0.013),
];

/// An earlier run in the scanned history.
struct Past {
    id: &'static str,
    /// Seconds before the script starts.
    ago: u64,
    verdict: &'static str,
    scope: &'static str,
    seconds: f64,
    results: RunResults,
    environment: EnvRecord,
    pinned: bool,
    merged: &'static [&'static str],
}

struct Demo {
    app: App,
    /// The instant the script starts; every event is stamped relative to it.
    t0: Instant,
    /// Effects answered later, in order.
    pending: VecDeque<CoreEvent>,
    plan: Option<ExecutionPlan>,
    live_id: Option<String>,
    root: PathBuf,
    scratch: tempfile::TempDir,
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn environment(name: &str, source: EnvSource, root: PathBuf, probe: Probe) -> Environment {
    Environment {
        name: name.into(),
        source,
        interpreter: root.join("bin/python"),
        root,
        probe,
    }
}
fn ready(python: &str, robot: Option<&str>) -> Probe {
    Probe::Ready {
        python: python.into(),
        robot: robot.map(Into::into),
    }
}

impl Demo {
    fn new() -> Result<Self> {
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo");
        let scratch = tempfile::tempdir()?;
        let root = scratch.path().canonicalize()?.join("demo");
        copy_dir(&demo, &root)?;
        let project = discovery::discover(&root, true)?;
        let config = Config {
            output_dir: root.join("results"),
            ..Config::default()
        };
        let mut app = App::new(Session::new(project, config, true));
        app.home = Some(PathBuf::from(HOME));
        let mut demo = Self {
            app,
            t0: Instant::now(),
            pending: VecDeque::new(),
            plan: None,
            live_id: None,
            root: root.clone(),
            scratch,
        };
        demo.freeze(0.0);
        let restore = Restore {
            discovery: Some(DiscoveryInput {
                project: root,
                home: PathBuf::from(HOME),
                vars: Default::default(),
                search_paths: vec![],
                include: vec![
                    EnvSource::Project,
                    EnvSource::Virtualenvwrapper,
                    EnvSource::Pyenv,
                    EnvSource::Poetry,
                    EnvSource::Conda,
                ],
            }),
            ..Restore::default()
        };
        let effects = demo.app.restore(restore, demo.t0);
        demo.settle(effects, 0.0);
        if demo.app.session.history().is_empty() {
            demo.apply(vec![Command::RefreshHistory], 0.0);
        }
        anyhow::ensure!(!demo.app.session.history().is_empty(), "no history");
        Ok(demo)
    }
    fn at(&self, seconds: f64) -> Instant {
        self.t0 + Duration::from_secs_f64(seconds)
    }
    /// Freeze the clocks `seconds` into the script.
    fn freeze(&mut self, seconds: f64) {
        self.app.clock = Clock {
            instant: Some(self.at(seconds)),
            wall: Some(UNIX_EPOCH + Duration::from_secs(WALL) + Duration::from_secs_f64(seconds)),
        };
    }
    fn wall(&self, seconds_before: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(WALL - seconds_before)
    }
    fn apply(&mut self, commands: Vec<Command>, seconds: f64) {
        self.freeze(seconds);
        let effects = self.app.apply(commands, self.at(seconds));
        self.settle(effects, seconds);
    }
    fn key(&mut self, code: KeyCode, seconds: f64) {
        self.freeze(seconds);
        let effects = self.app.key(KeyEvent::from(code), self.at(seconds));
        self.settle(effects, seconds);
    }
    fn event(&mut self, event: CoreEvent, seconds: f64) {
        self.freeze(seconds);
        let effects = self.app.handle(event, self.at(seconds));
        self.settle(effects, seconds);
    }
    /// Answer engine effects the way the engine would, until none are left.
    fn settle(&mut self, effects: Vec<Effect>, seconds: f64) {
        self.queue(effects);
        while let Some(event) = self.pending.pop_front() {
            let effects = self.app.handle(event, self.at(seconds));
            self.queue(effects);
        }
    }
    fn queue(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            let event = match effect {
                Effect::Start(plan) => {
                    self.plan = Some(*plan);
                    CoreEvent::Launched
                }
                Effect::ScanHistory { .. } => CoreEvent::HistoryScanned(Ok(self.history())),
                Effect::DiscoverEnvironments(_) => {
                    CoreEvent::EnvironmentsDiscovered(self.environments())
                }
                Effect::CheckEnvironment { .. } => CoreEvent::EnvironmentChecked { warning: None },
                Effect::RecordRun { dir, meta } => {
                    let id = dir.file_name().unwrap().to_string_lossy().into_owned();
                    self.live_id = Some(id.clone());
                    let mut meta = *meta;
                    meta.start_unix_ms = (WALL + 10) * 1000;
                    let entry = HistoryEntry {
                        id: id.clone(),
                        dir,
                        started: Some(self.wall(0) + Duration::from_secs(10)),
                        counts: meta.counts,
                        meta: Some(meta),
                        results: Loaded::NotLoaded,
                        broken: None,
                        missing_sources: vec![],
                    };
                    CoreEvent::RunRecorded {
                        id,
                        result: Ok(entry),
                    }
                }
                // Probes answer immediately, except Poetry's, which is still
                // running when the picker opens.
                Effect::ProbeEnvironments(interpreters) => {
                    for interpreter in interpreters {
                        let found = self.environments().into_iter().find(|environment| {
                            environment.interpreter == interpreter
                                && environment.source != EnvSource::Poetry
                        });
                        if let Some(found) = found {
                            self.pending.push_back(CoreEvent::EnvironmentProbed {
                                interpreter,
                                probe: found.probe,
                            });
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            self.pending.push_back(event);
        }
    }

    fn environments(&self) -> Vec<Environment> {
        let home = Path::new(HOME);
        vec![
            environment(
                ".venv",
                EnvSource::Project,
                self.root.join(".venv"),
                ready("3.12.7", Some("7.1.1")),
            ),
            environment(
                "rf6",
                EnvSource::Virtualenvwrapper,
                home.join(".virtualenvs/rf6"),
                ready("3.11.9", Some("6.1.1")),
            ),
            environment(
                "scratch",
                EnvSource::Virtualenvwrapper,
                home.join(".virtualenvs/scratch"),
                ready("3.12.7", None),
            ),
            environment(
                "3.13.1",
                EnvSource::Pyenv,
                home.join(".pyenv/versions/3.13.1"),
                ready("3.13.1", None),
            ),
            environment(
                "demo-Xq3f9kLm-py3.12",
                EnvSource::Poetry,
                home.join("Library/Caches/pypoetry/virtualenvs/demo-Xq3f9kLm-py3.12"),
                Probe::Pending,
            ),
            environment(
                "base",
                EnvSource::Conda,
                home.join("miniconda3"),
                Probe::Failed("python did not answer".into()),
            ),
        ]
    }

    /// Results for the tests whose names start with one of `prefixes`
    /// (all when empty), with the demo's outcome; tests in `fail_too` fail.
    fn results(&self, prefixes: &[&str], fail_too: &[&str]) -> RunResults {
        let tests = &self.app.session.project().tests;
        let mut results = vec![];
        for (prefix, status, message, seconds) in OUTCOME {
            if !prefixes.is_empty() && !prefixes.iter().any(|p| prefix.starts_with(p)) {
                continue;
            }
            let test = tests
                .iter()
                .find(|test| test.name.starts_with(prefix))
                .unwrap();
            let (status, message) = if fail_too.contains(&prefix) {
                (Status::Fail, "Expected 'ok' but got 'degraded'")
            } else {
                (status, message)
            };
            results.push(TestResult {
                name: test.name.clone(),
                long_name: format!("{}.{}", test.suite_name, test.name),
                source: Some(test.path.clone()),
                line: Some(test.start_line),
                status,
                message: message.into(),
                start: None,
                elapsed: Some(Duration::from_secs_f64(seconds)),
            });
        }
        RunResults {
            tests: results,
            start: None,
            elapsed: None,
        }
    }

    /// Five earlier runs: a failed suite run, a merge of two runs, a pinned
    /// smoke run in another environment, another failed run and a cancelled one.
    fn history(&self) -> Vec<HistoryEntry> {
        let venv = EnvRecord {
            name: ".venv".into(),
            path: self.root.join(".venv"),
            python: Some("3.12.7".into()),
            robot: Some("7.1.1".into()),
        };
        let rf6 = EnvRecord {
            name: "rf6".into(),
            path: Path::new(HOME).join(".virtualenvs/rf6"),
            python: Some("3.11.9".into()),
            robot: Some("6.1.1".into()),
        };
        let runs = [
            Past {
                id: "run-20261206-091812-0000",
                ago: 1668,
                verdict: "failed",
                scope: "T01 Authentication",
                seconds: 2.1,
                results: self.results(&["T01"], &[]),
                environment: venv.clone(),
                pinned: false,
                merged: &[],
            },
            Past {
                id: "run-20261205-174403-0000",
                ago: 57717,
                verdict: "failed",
                scope: "merge of 2 runs",
                seconds: 0.6,
                results: self.results(&["T02", "T03"], &["T03-TC02"]),
                environment: venv.clone(),
                pinned: false,
                merged: &["run-20261205-165912-0000", "run-20261205-171530-0000"],
            },
            Past {
                id: "run-20261205-171530-0000",
                ago: 59430,
                verdict: "passed",
                scope: "tags: smoke",
                seconds: 1.4,
                results: self.results(&["T01-TC01", "T02-TC01", "T03-TC01"], &[]),
                environment: rf6,
                pinned: true,
                merged: &[],
            },
            Past {
                id: "run-20261205-165912-0000",
                ago: 60408,
                verdict: "failed",
                scope: "T03 System Integration",
                seconds: 2.3,
                results: self.results(&["T03"], &["T03-TC02"]),
                environment: venv.clone(),
                pinned: false,
                merged: &[],
            },
            Past {
                id: "run-20261204-102245-0000",
                ago: 170635,
                verdict: "cancelled",
                scope: "Demo",
                seconds: 0.9,
                results: self.results(&["T01-TC01", "T01-TC02"], &[]),
                environment: venv,
                pinned: false,
                merged: &[],
            },
        ];
        let tests = &self.app.session.project().tests;
        runs.into_iter()
            .map(|run| {
                let counts = Counts {
                    passed: run.results.passed(),
                    failed: run.results.failed(),
                    skipped: run.results.skipped(),
                };
                let planned = (run.results.tests.iter())
                    .filter_map(|result| {
                        let test = tests.iter().find(|test| test.name == result.name)?;
                        Some(test.id.clone())
                    })
                    .collect();
                let meta = RunMeta {
                    format: 1,
                    start: String::new(),
                    start_unix_ms: (WALL - run.ago) * 1000,
                    elapsed_ms: Some((run.seconds * 1000.0) as u64),
                    exit_code: Some(i32::from(run.verdict != "passed")),
                    verdict: run.verdict.into(),
                    scope: run.scope.into(),
                    planned,
                    command: String::new(),
                    merged_from: run.merged.iter().map(|id| (*id).to_owned()).collect(),
                    pinned: run.pinned,
                    counts: Some(counts),
                    environment: Some(run.environment),
                };
                HistoryEntry {
                    id: run.id.into(),
                    dir: self.root.join("results").join(run.id),
                    meta: Some(meta),
                    started: Some(self.wall(run.ago)),
                    counts: Some(counts),
                    results: Loaded::Ready(Arc::new(run.results)),
                    broken: None,
                    missing_sources: vec![],
                }
            })
            .collect()
    }

    // ---- runs ----

    /// Scope the run to the whole project, review it and start it at 10 s.
    fn start(&mut self) {
        for _ in 0..4 {
            if self.app.session.scope() == Scope::Project {
                break;
            }
            self.apply(vec![Command::CycleScope { forward: true }], 9.0);
        }
        self.apply(vec![Command::ReviewSelection, Command::ConfirmRun], 10.0);
        assert!(self.app.session.run().active(), "{}", self.app.notice);
    }
    fn console(&mut self, lines: Vec<String>, seconds: f64) {
        for line in lines {
            self.event(
                CoreEvent::Output {
                    stderr: false,
                    line,
                },
                seconds,
            );
        }
    }
    /// Robot's console for the first `count` tests of the outcome.
    fn console_for(&self, count: usize) -> Vec<String> {
        let rule = |c: char| c.to_string().repeat(CONSOLE);
        let line = |name: &str, status: &str| {
            let width = CONSOLE - 9;
            let name = if name.chars().count() > width {
                format!("{}...", name.chars().take(width - 3).collect::<String>())
            } else {
                name.to_owned()
            };
            format!("{name:<width$} | {status} |")
        };
        let header = |name: &str| {
            if name.chars().count() > CONSOLE {
                format!("{}...", name.chars().take(CONSOLE - 3).collect::<String>())
            } else {
                name.to_owned()
            }
        };
        let tests = &self.app.session.project().tests;
        let suites = [
            (
                "T01",
                "Authentication: sign-in, lockout and session handling.",
            ),
            (
                "T02",
                "Data validation: input rules, templates and literal names.",
            ),
            (
                "T03",
                "System integration: startup, status and shared keywords.",
            ),
        ];
        let top = tests[0]
            .suite_name
            .split('.')
            .next()
            .unwrap_or("Demo")
            .to_owned();
        let mut out = vec![
            rule('='),
            header(&format!(
                "{top} :: RobotRun demonstration: inherited tags and suite lifecycle."
            )),
            rule('='),
        ];
        let mut done = 0;
        let (mut passed, mut failed, mut skipped) = (0, 0, 0);
        for (code, doc) in suites {
            if done >= count {
                break;
            }
            let rows: Vec<_> = (OUTCOME.iter())
                .filter(|(prefix, ..)| prefix.starts_with(code))
                .collect();
            let suite = tests
                .iter()
                .find(|test| test.name.starts_with(code))
                .unwrap();
            let suite_name = suite.suite_name.clone();
            out.push(header(&format!("{suite_name} :: {code} · {doc}")));
            out.push(rule('='));
            let (mut p, mut f, mut s) = (0, 0, 0);
            for (prefix, status, message, _) in rows {
                if done >= count {
                    return out;
                }
                done += 1;
                let test = tests
                    .iter()
                    .find(|test| test.name.starts_with(prefix))
                    .unwrap();
                let mut name = test.name.clone();
                if !test.documentation.is_empty() {
                    let first = test.documentation.lines().next().unwrap_or_default();
                    name = format!("{name} :: {first}");
                }
                let word = match status {
                    Status::Pass => {
                        p += 1;
                        "PASS"
                    }
                    Status::Fail => {
                        f += 1;
                        "FAIL"
                    }
                    _ => {
                        s += 1;
                        "SKIP"
                    }
                };
                out.push(line(&name, word));
                if !message.is_empty() {
                    out.push((*message).to_owned());
                }
                out.push(rule('-'));
            }
            out.pop();
            out.push(rule('-'));
            let verdict = if f > 0 { "FAIL" } else { "PASS" };
            out.push(line(&format!("{suite_name} :: {code} · {doc}"), verdict));
            out.push(counts_line(p, f, s));
            out.push(rule('='));
            (passed, failed, skipped) = (passed + p, failed + f, skipped + s);
        }
        out.push(line(
            &format!("{top} :: RobotRun demonstration: inherited tags and suite lifecycle."),
            if failed > 0 { "FAIL" } else { "PASS" },
        ));
        out.push(counts_line(passed, failed, skipped));
        out.push(rule('='));
        out
    }
    /// Run every test to the end: finished at 14.2 s.
    fn finish(&mut self) {
        self.start();
        let lines = self.console_for(OUTCOME.len());
        self.console(lines, 12.0);
        let output_dir = self.plan.as_ref().unwrap().output_dir.clone();
        let shown = |file: &str| self.app.display_path(&output_dir.join(file));
        let artifacts = vec![
            format!("Output:  {}", shown("output.xml")),
            format!("Log:     {}", shown("log.html")),
            format!("Report:  {}", shown("report.html")),
        ];
        self.console(artifacts, 14.0);
        let results = self.results(&[], &[]);
        let finished = CoreEvent::Finished {
            code: Some(1),
            cancelled: false,
            elapsed: Duration::from_millis(4200),
            results: Ok(results),
        };
        self.event(finished, 14.2);
        // A second later: the status flashes are fading, the toast is fresh.
        self.freeze(15.2);
        self.app.tick();
        self.app.flashes.clear();
    }
    /// Stop half-way: T01 done, T02 two tests in, at 12.4 s.
    fn running(&mut self) {
        self.start();
        let lines = self.console_for(6);
        self.console(lines, 11.6);
        self.freeze(12.4);
    }
    /// The explorer focused on the failed test, its source in the detail pane.
    fn on_failure(&mut self) {
        let id = (self.app.session.project().tests.iter())
            .find(|test| test.name.starts_with("T01-TC02"))
            .unwrap()
            .id
            .clone();
        self.app.show_pane(Pane::Source);
        self.app.detail_focus = false;
        self.app.cursor = self.app.session.tree().row_of(&id).unwrap();
    }
    fn select(&mut self, prefix: &str) {
        let id = (self.app.session.project().tests.iter())
            .find(|test| test.name.starts_with(prefix))
            .unwrap()
            .id
            .clone();
        self.apply(vec![Command::ToggleSelection { key: id.clone() }], 1.0);
        self.app.cursor = self.app.session.tree().row_of(&id).unwrap();
    }
}

fn counts_line(passed: usize, failed: usize, skipped: usize) -> String {
    let total = passed + failed + skipped;
    if skipped > 0 {
        format!("{total} tests, {passed} passed, {failed} failed, {skipped} skipped")
    } else {
        format!("{total} tests, {passed} passed, {failed} failed")
    }
}

/// Bring a fresh demo to `mode`'s screen.
fn scene(mode: &str) -> Result<Demo> {
    let mut demo = Demo::new()?;
    match mode {
        "source" | "filters" => {
            demo.select("T01-TC03");
            demo.select("T01-TC01");
            if mode == "filters" {
                demo.key(KeyCode::Char('f'), 2.0);
                let filter = Command::SetFilterField {
                    field: FilterField::Expression,
                    value: "(smoke OR integration) AND NOT unstable".into(),
                };
                demo.apply(vec![filter], 3.0);
            }
            demo.freeze(5.0);
        }
        "running" => demo.running(),
        "monitor" | "monitor-narrow" => {
            demo.key(KeyCode::Char('M'), 2.0);
            demo.running();
        }
        // The failure selected, in its list and in the map.
        "monitor-failed" => {
            demo.key(KeyCode::Char('M'), 2.0);
            demo.finish();
            let (width, height) = size(mode);
            render(&mut demo, width, height)?;
            demo.key(KeyCode::Char('j'), 15.2);
        }
        "output" => {
            demo.finish();
            demo.app.show_pane(Pane::Output);
        }
        "results" => {
            demo.finish();
            demo.key(KeyCode::Char('3'), 15.2);
        }
        "failed" | "narrow" | "wide" | "stacked" | "zoom-explorer" | "zoom-detail" => {
            demo.finish();
            demo.on_failure();
            match mode {
                "stacked" => demo.key(KeyCode::Char('\\'), 15.2),
                "zoom-explorer" => demo.key(KeyCode::Char('z'), 15.2),
                // The failed test's source and result banner, full width
                // (the Output tab has its own mode).
                "zoom-detail" => {
                    demo.app.detail_focus = true;
                    demo.key(KeyCode::Char('z'), 15.2);
                }
                _ => {}
            }
        }
        "history-delete" => {
            // Mark a source of the merged run and the cancelled run, then `d`.
            demo.key(KeyCode::Char('3'), 2.0);
            for at in [2.1, 2.2, 2.3] {
                demo.key(KeyCode::Char('j'), at);
            }
            demo.key(KeyCode::Char(' '), 2.4);
            demo.key(KeyCode::Char('j'), 2.5);
            demo.key(KeyCode::Char(' '), 2.6);
            demo.key(KeyCode::Char('d'), 3.0);
            demo.freeze(5.0);
        }
        "history" | "history-merge" => {
            demo.key(KeyCode::Char('3'), 2.0);
            demo.key(KeyCode::Char('j'), 2.5);
            if mode == "history" {
                demo.key(KeyCode::Enter, 3.0);
            } else {
                demo.key(KeyCode::Char('j'), 2.6);
                demo.key(KeyCode::Char(' '), 2.7);
                demo.key(KeyCode::Char('j'), 2.8);
                demo.key(KeyCode::Char(' '), 2.9);
                demo.key(KeyCode::Char('m'), 3.0);
            }
            demo.freeze(5.0);
        }
        "env-picker" => {
            demo.key(KeyCode::Char('e'), 2.0);
            demo.key(KeyCode::Down, 2.2);
            demo.freeze(2.5);
        }
        other => anyhow::bail!(
            "Unknown snapshot mode {other}; choose {} or all",
            MODES.join(", ")
        ),
    }
    Ok(demo)
}

fn render(demo: &mut Demo, width: u16, height: u16) -> Result<Buffer> {
    let mut terminal = Terminal::new(TestBackend::new(width, height))?;
    terminal.draw(|frame| ui::render(frame, &mut demo.app))?;
    let mut buffer = terminal.backend().buffer().clone();
    // Run directories are named by the real clock: show fixed names.
    if let Some(live) = &demo.live_id {
        replace(&mut buffer, live, LIVE_ID);
    }
    let review = (demo.app.session.review()).and_then(|review| review.plan.as_ref().ok());
    if let Some(name) = review.and_then(|plan| plan.output_dir.file_name()) {
        replace(&mut buffer, &name.to_string_lossy(), REVIEW_ID);
    }
    // Snapshots are published: no machine paths.
    let text = rows(&buffer).join("\n");
    let scratch = demo.scratch.path().to_string_lossy().into_owned();
    let home = std::env::var("HOME").unwrap_or_else(|_| "/Users/".into());
    for leak in [scratch.as_str(), "/var/folders", "/private/", home.as_str()] {
        anyhow::ensure!(!text.contains(leak), "the frame shows {leak}:\n{text}");
    }
    Ok(buffer)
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
/// Replace ASCII `from` with `to` (same length) wherever a row shows it.
fn replace(buffer: &mut Buffer, from: &str, to: &str) {
    for y in 0..buffer.area.height {
        let cells: Vec<String> = (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol().to_owned())
            .collect();
        let mut x = 0;
        while x + from.len() <= cells.len() {
            let window: String = cells[x..x + from.len()].concat();
            if window == from {
                for (offset, c) in to.chars().enumerate() {
                    buffer[(x as u16 + offset as u16, y)].set_char(c);
                }
                x += from.len();
            } else {
                x += 1;
            }
        }
    }
}

// ---- SVG ----

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
/// A terminal theme: background, default foreground and the 16 ANSI slots.
struct Palette {
    name: &'static str,
    background: &'static str,
    foreground: &'static str,
    ansi: [&'static str; 16],
}
const TOKYO_NIGHT: Palette = Palette {
    name: "tokyonight",
    background: "#1a1b26",
    foreground: "#c0caf5",
    ansi: [
        "#15161e", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#a9b1d6",
        "#565f89", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#c0caf5",
    ],
};
const GRUVBOX_DARK: Palette = Palette {
    name: "gruvbox",
    background: "#282828",
    foreground: "#ebdbb2",
    ansi: [
        "#282828", "#cc241d", "#98971a", "#d79921", "#458588", "#b16286", "#689d6a", "#a89984",
        "#928374", "#fb4934", "#b8bb26", "#fabd2f", "#83a598", "#d3869b", "#8ec07c", "#ebdbb2",
    ],
};
const SOLARIZED_LIGHT: Palette = Palette {
    name: "solarized-light",
    background: "#fdf6e3",
    foreground: "#657b83",
    ansi: [
        "#073642", "#dc322f", "#859900", "#b58900", "#268bd2", "#d33682", "#2aa198", "#eee8d5",
        "#002b36", "#cb4b16", "#586e75", "#657b83", "#839496", "#6c71c4", "#93a1a1", "#fdf6e3",
    ],
};
const PALETTES: [&Palette; 3] = [&TOKYO_NIGHT, &GRUVBOX_DARK, &SOLARIZED_LIGHT];
/// RobotRun draws with the terminal's own palette, so documentation renders
/// it through a representative theme.
fn palette() -> Result<&'static Palette> {
    match std::env::var("ROBOTRUN_SNAPSHOT_PALETTE").as_deref() {
        Err(_) | Ok("tokyonight" | "TOKYO_NIGHT") => Ok(&TOKYO_NIGHT),
        Ok("gruvbox" | "GRUVBOX_DARK") => Ok(&GRUVBOX_DARK),
        Ok("solarized-light" | "SOLARIZED_LIGHT") => Ok(&SOLARIZED_LIGHT),
        Ok(other) => anyhow::bail!("Unknown palette {other}"),
    }
}
fn color(palette: &Palette, color: Color, fallback: &str) -> String {
    let index = match color {
        Color::Rgb(r, g, b) => return format!("#{r:02x}{g:02x}{b:02x}"),
        Color::Black => 0,
        Color::Red => 1,
        Color::Green => 2,
        Color::Yellow => 3,
        Color::Blue => 4,
        Color::Magenta => 5,
        Color::Cyan => 6,
        Color::Gray => 7,
        Color::DarkGray => 8,
        Color::LightRed => 9,
        Color::LightGreen => 10,
        Color::LightYellow => 11,
        Color::LightBlue => 12,
        Color::LightMagenta => 13,
        Color::LightCyan => 14,
        Color::White => 15,
        _ => return fallback.into(),
    };
    palette.ansi[index].into()
}
/// A box-drawing character as a path through its 10 × 18 cell at
/// (`x`, `y`), with its stroke width; `None` for other symbols.
fn box_path(symbol: &str, x: f32, y: f32) -> Option<(String, f32)> {
    let (cx, cy, r) = (x + 5.0, y + 9.0, 4.0);
    let (right, bottom) = (x + 10.0, y + 18.0);
    let left_half = format!("M{x} {cy}H{cx}");
    let right_half = format!("M{cx} {cy}H{right}");
    let up = format!("M{cx} {y}V{cy}");
    let down = format!("M{cx} {cy}V{bottom}");
    let (path, weight) = match symbol {
        "─" => (format!("M{x} {cy}H{right}"), 1.0),
        "━" => (format!("M{x} {cy}H{right}"), 3.0),
        "╸" => (left_half, 3.0),
        "╺" => (right_half, 3.0),
        "│" => (format!("M{cx} {y}V{bottom}"), 1.0),
        "┃" => (format!("M{cx} {y}V{bottom}"), 3.0),
        "╭" => (
            format!(
                "M{cx} {bottom}V{}Q{cx} {cy} {} {cy}H{right}",
                cy + r,
                cx + r
            ),
            1.0,
        ),
        "╮" => (
            format!("M{x} {cy}H{}Q{cx} {cy} {cx} {}V{bottom}", cx - r, cy + r),
            1.0,
        ),
        "╰" => (
            format!("M{cx} {y}V{}Q{cx} {cy} {} {cy}H{right}", cy - r, cx + r),
            1.0,
        ),
        "╯" => (
            format!("M{x} {cy}H{}Q{cx} {cy} {cx} {}V{y}", cx - r, cy - r),
            1.0,
        ),
        "├" => (format!("{up}{down}{right_half}"), 1.0),
        "┤" => (format!("{up}{down}{left_half}"), 1.0),
        "└" => (format!("{up}{right_half}"), 1.0),
        "┘" => (format!("{up}{left_half}"), 1.0),
        "┌" => (format!("{down}{right_half}"), 1.0),
        "┐" => (format!("{down}{left_half}"), 1.0),
        "┬" => (format!("M{x} {cy}H{right}{down}"), 1.0),
        "┴" => (format!("M{x} {cy}H{right}{up}"), 1.0),
        "┼" => (format!("M{x} {cy}H{right}M{cx} {y}V{bottom}"), 1.0),
        _ => return None,
    };
    Some((path, weight))
}
/// A block element as (x offset, y offset, width, height) within its cell.
fn block(symbol: &str) -> Option<(f32, f32, f32, f32)> {
    const EIGHTHS: &str = "▁▂▃▄▅▆▇█";
    let c = symbol.chars().next()?;
    if let Some(at) = EIGHTHS.chars().position(|eighth| eighth == c) {
        let height = 18.0 * (at + 1) as f32 / 8.0;
        return Some((0.0, 18.0 - height, 10.0, height));
    }
    Some(match symbol {
        "▀" => (0.0, 0.0, 10.0, 9.0),
        "▌" => (0.0, 0.0, 5.0, 18.0),
        "▐" => (5.0, 0.0, 5.0, 18.0),
        "▏" => (0.0, 0.0, 1.5, 18.0),
        _ => return None,
    })
}
fn svg(buffer: &Buffer, palette: &Palette) -> Result<String> {
    let (columns, lines) = (buffer.area.width as usize, buffer.area.height as usize);
    let (width, height) = (20 + columns * 10, 20 + lines * 18);
    let (background, foreground) = (palette.background, palette.foreground);
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\"><rect width=\"{width}\" height=\"{height}\" rx=\"12\" fill=\"{background}\"/><g font-family=\"DejaVu Sans Mono,Menlo,monospace\" font-size=\"14\" xml:space=\"preserve\">",
    );
    for y in 0..lines {
        for x in 0..columns {
            let cell = &buffer[(x as u16, y as u16)];
            let (px, py) = (10 + x * 10, 10 + y * 18);
            let (mut fg, mut bg) = (
                color(palette, cell.fg, foreground),
                color(palette, cell.bg, background),
            );
            if cell.modifier.contains(Modifier::REVERSED) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if bg != background {
                write!(
                    svg,
                    "<rect x=\"{px}\" y=\"{py}\" width=\"10\" height=\"18\" fill=\"{bg}\"/>"
                )?;
            }
            let opacity = if cell.modifier.contains(Modifier::DIM) {
                " stroke-opacity=\"0.45\" fill-opacity=\"0.45\""
            } else {
                ""
            };
            if let Some((path, weight)) = box_path(cell.symbol(), px as f32, py as f32) {
                // Fonts leave gaps between box-drawing glyphs: draw them.
                write!(
                    svg,
                    "<path d=\"{path}\" stroke=\"{fg}\" stroke-width=\"{weight}\" fill=\"none\"{opacity}/>"
                )?;
            } else if let Some((x, y, width, height)) = block(cell.symbol()) {
                write!(
                    svg,
                    "<rect x=\"{}\" y=\"{}\" width=\"{width}\" height=\"{height}\" fill=\"{fg}\"{opacity}/>",
                    px as f32 + x,
                    py as f32 + y
                )?;
            } else if cell.symbol() != " " && !cell.symbol().is_empty() {
                let mut style = String::new();
                if cell.modifier.contains(Modifier::BOLD) {
                    style.push_str(" font-weight=\"bold\"");
                }
                // Terminals draw SGR dim (faint) at reduced intensity.
                if cell.modifier.contains(Modifier::DIM) {
                    style.push_str(" fill-opacity=\"0.45\"");
                }
                if cell.modifier.contains(Modifier::UNDERLINED) {
                    style.push_str(" text-decoration=\"underline\"");
                }
                write!(
                    svg,
                    "<text x=\"{px}\" y=\"{}\" fill=\"{fg}\"{style}>{}</text>",
                    py + 14,
                    escape(cell.symbol())
                )?;
            }
        }
    }
    svg.push_str("</g></svg>\n");
    Ok(svg)
}

fn write(mode: &str, output: &Path, palette: &Palette) -> Result<()> {
    let mut demo = scene(mode)?;
    let (width, height) = size(mode);
    let buffer = render(&mut demo, width, height)?;
    // A `.txt` target writes the plain cell symbols, handy for quick review.
    let text = if output
        .extension()
        .is_some_and(|extension| extension == "txt")
    {
        rows(&buffer).join("\n") + "\n"
    } else {
        svg(&buffer, palette)?
    };
    std::fs::write(output, text).with_context(|| format!("writing {}", output.display()))?;
    println!("{}", output.display());
    Ok(())
}

fn main() -> Result<()> {
    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "snapshot.svg".into());
    let mode = std::env::args().nth(2).unwrap_or_else(|| "source".into());
    if mode == "all" {
        let directory = Path::new(&output);
        std::fs::create_dir_all(directory)?;
        for palette in PALETTES {
            for mode in MODES {
                let file = directory.join(format!("{}-{mode}.svg", palette.name));
                write(mode, &file, palette)?;
            }
        }
        return Ok(());
    }
    write(&mode, Path::new(&output), palette()?)
}
