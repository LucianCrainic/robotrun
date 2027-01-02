//! What the browser renders: serializable views of the `Session`.
//!
//! The project (tests, suites, tree nodes) is sent once per discovery; the
//! dynamic state is split into sections so the host only re-sends a section
//! whose JSON changed (`host::Host::flush`).
use robotrun_core::{
    environments::{ActiveEnvironment, EnvReason, EnvSource, Environment, Probe},
    execution::{PlanKind, Scope, results::Status},
    history::{HistoryEntry, Loaded},
    model::Project,
    session::{ReviewBlocked, RunPhase, Session, Verdict},
    syntax::{LineState, Section, TokenKind, tokenize},
    tree::NodeKind,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    path::Path,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectView {
    pub root: String,
    pub name: String,
    pub tests: Vec<TestView>,
    pub suites: Vec<SuiteView>,
    pub nodes: Vec<NodeView>,
    /// `(tag, number of tests)`, sorted by tag.
    pub tags: Vec<(String, usize)>,
    pub warnings: Vec<String>,
    pub discovery_ms: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestView {
    pub id: String,
    pub name: String,
    pub suite: String,
    pub path: String,
    pub line: usize,
    pub end_line: usize,
    pub tags: Vec<String>,
    pub doc: String,
    pub setup: Option<String>,
    pub teardown: Option<String>,
    pub timeout: Option<String>,
    pub template: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuiteView {
    pub name: String,
    pub long_name: String,
    pub path: String,
    pub tests: Vec<usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeView {
    pub key: String,
    pub label: String,
    pub depth: usize,
    pub kind: &'static str,
    pub tests: Vec<usize>,
    /// Byte range of a leading test code (`T01-TC02`) in `label`, as UTF-16
    /// offsets are not needed: codes are ASCII.
    pub code_end: usize,
    pub title_start: usize,
}

pub fn project(session: &Session) -> ProjectView {
    let project = session.project();
    let rel = |path: &Path| project.relative(path).display().to_string();
    ProjectView {
        root: project.root.display().to_string(),
        name: project_name(project),
        tests: (project.tests.iter())
            .map(|test| TestView {
                id: test.id.clone(),
                name: test.name.clone(),
                suite: test.suite_name.clone(),
                path: rel(&test.path),
                line: test.start_line,
                end_line: test.end_line,
                tags: test.tags.clone(),
                doc: test.documentation.clone(),
                setup: test.setup.clone(),
                teardown: test.teardown.clone(),
                timeout: test.timeout.clone(),
                template: test.template.clone(),
            })
            .collect(),
        suites: (project.suites.iter())
            .map(|suite| SuiteView {
                name: suite.name.clone(),
                long_name: suite.long_name.clone(),
                path: rel(&suite.path),
                tests: suite.tests.clone(),
            })
            .collect(),
        nodes: (session.tree().nodes().iter())
            .map(|node| NodeView {
                key: node.key.clone(),
                label: node.label.clone(),
                depth: node.depth,
                kind: match node.kind {
                    NodeKind::Directory => "directory",
                    NodeKind::Suite => "suite",
                    NodeKind::Test => "test",
                },
                tests: node.tests.clone(),
                code_end: node.code_end,
                title_start: node.title_start,
            })
            .collect(),
        tags: (project.tags.iter())
            .map(|(tag, tests)| (tag.clone(), tests.len()))
            .collect(),
        warnings: project.warnings.clone(),
        discovery_ms: project.discovery_elapsed.as_secs_f64() * 1000.0,
    }
}

pub fn project_name(project: &Project) -> String {
    let root = &project.root;
    let root = if root.is_file() {
        root.parent().unwrap_or(root)
    } else {
        root
    };
    root.file_name().map_or_else(
        || root.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// What the host adds to the session's own state.
#[derive(Default)]
pub struct Extra {
    /// Wall-clock start of the active run, for the browser's ticking clock.
    pub run_started_ms: Option<u64>,
    /// The scope or target label of the run that is active or ran last.
    pub run_label: String,
    /// Wall-clock time the test now running started.
    pub running_since_ms: Option<u64>,
}

/// Every dynamic section, keyed by name. Sections are independent JSON values;
/// the browser merges the ones it receives into its store.
pub fn sections(session: &Session, extra: &Extra, now: Instant) -> Vec<(&'static str, Value)> {
    vec![
        ("tree", tree(session)),
        ("selection", selection(session)),
        ("filter", filter(session)),
        ("statuses", statuses(session)),
        ("plan", plan(session)),
        ("run", run(session, extra, now)),
        ("dialogs", dialogs(session)),
        ("history", history(session)),
        ("environments", environments(session)),
        ("overrides", overrides(session)),
    ]
}

/// Execution overrides (ADR 0003 D2): both layers as the browser edits them,
/// with sensitive values masked, and every Robot setting per layer.
fn overrides(session: &Session) -> Value {
    use robotrun_core::overrides::{OverrideScope, masked};
    let persistent = session.overrides(OverrideScope::Persistent);
    let run = session.overrides(OverrideScope::Run);
    let active = session.active_run_overrides();
    json!({
        "persistent": masked(persistent),
        "run": masked(run),
        "counts": { "persistent": persistent.count(), "run": run.count() },
        // What the active run took, so the panel can say the next run has none.
        "active": (session.run().active() && !active.is_empty()).then(|| masked(active)),
        "settings": session.override_settings(),
    })
}

/// The next run's environment, by name, with sensitive values masked.
pub fn run_environment(session: &Session) -> Vec<Value> {
    use robotrun_core::overrides::{MASK, Origin};
    let show = |value: &Option<String>, sensitive: bool| {
        value.as_ref().map(|value| {
            if sensitive {
                MASK.to_owned()
            } else {
                value.clone()
            }
        })
    };
    let change = |change: &Option<Option<String>>, sensitive: bool| {
        change
            .as_ref()
            .map(|value| json!({ "value": show(value, sensitive) }))
    };
    (session.run_environment_view().iter())
        .map(|entry| {
            json!({
                "name": entry.name,
                "value": show(&entry.value, entry.sensitive),
                "inherited": show(&entry.inherited, entry.sensitive),
                "origin": match entry.origin {
                    Origin::Inherited => "inherited",
                    Origin::Persistent => "persistent",
                    Origin::Run => "run",
                    Origin::Managed => "managed",
                },
                "persistent": change(&entry.persistent, entry.sensitive),
                "run": change(&entry.run, entry.sensitive),
                "sensitive": entry.sensitive,
            })
        })
        .collect()
}

fn tree(session: &Session) -> Value {
    let tree = session.tree();
    let expanded: Vec<_> = (tree.nodes().iter().enumerate())
        .filter(|(_, node)| tree.expanded().contains(&node.key))
        .map(|(index, _)| index)
        .collect();
    json!({
        "generation": tree.generation(),
        "visible": tree.visible(),
        "expanded": expanded,
        "matching": session.matching(),
    })
}

fn selection(session: &Session) -> Value {
    let project = session.project();
    let mut selected: Vec<usize> = (project.tests.iter().enumerate())
        .filter(|(_, test)| session.selected().contains(&test.id))
        .map(|(index, _)| index)
        .collect();
    selected.sort_unstable();
    json!({
        "selected": selected,
        "selectedMatching": session.selected_matching(),
        "scope": scope_name(session.scope()),
        "scopeLabel": session.scope().to_string(),
    })
}

pub fn scope_name(scope: Scope) -> &'static str {
    match scope {
        Scope::Selected => "selected",
        Scope::Matching => "matching",
        Scope::SelectedMatching => "selectedMatching",
        Scope::Project => "project",
    }
}

fn filter(session: &Session) -> Value {
    let filter = session.filter();
    json!({
        "search": filter.search,
        "suite": filter.suite,
        "directory": filter.directory,
        "expression": filter.expression,
        "error": session.filter_error(),
        "editing": session.editing_filter(),
    })
}

fn status_char(status: Option<Status>) -> char {
    match status {
        Some(Status::Pass) => 'P',
        Some(Status::Fail) => 'F',
        Some(Status::Skip) => 'S',
        None => '.',
    }
}

pub fn status_name(status: Status) -> &'static str {
    match status {
        Status::Pass => "pass",
        Status::Fail => "fail",
        Status::Skip => "skip",
    }
}

/// One character per project test (`P`, `F`, `S`, `.`), plus the running test
/// and which tests the active or last run planned.
fn statuses(session: &Session) -> Value {
    let codes = status_codes(session);
    json!({
        "codes": codes,
        "running": session.running_test(),
    })
}

/// One character per test: `P`, `F`, `S` or `.` (no status).
pub fn status_codes(session: &Session) -> String {
    (0..session.project().tests.len())
        .map(|test| status_char(session.status_of(test)))
        .collect()
}

/// The tests the run planned, in project order: changes once per run, so it
/// is its own section and not resent with every status change.
fn plan(session: &Session) -> Value {
    let project = session.project();
    let planned: Vec<usize> = (project.tests.iter().enumerate())
        .filter(|(_, test)| session.run().planned.contains(&test.id))
        .map(|(index, _)| index)
        .collect();
    json!({ "planned": planned })
}

/// Result details of the viewed run, for tests that have one. The host sends
/// them whole to a new client and as per-test patches after that: a long run
/// would otherwise resend every earlier result each time a test finishes.
pub fn result_entries(session: &Session) -> Vec<(usize, Value)> {
    let project = session.project();
    (0..project.tests.len())
        .filter_map(|test| {
            let result = session.test_result(test)?;
            Some((
                test,
                json!({
                    "status": status_name(result.status),
                    "message": robotrun_core::execution::results::plain_message(&result.message),
                    "elapsedMs": result.elapsed.map(|e| e.as_millis() as u64),
                    "start": result.start,
                }),
            ))
        })
        .collect()
}

fn verdict_name(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Running => "running",
        Verdict::Cancelled => "cancelled",
        Verdict::ExecutionError => "error",
        Verdict::Idle => "idle",
        Verdict::Failed => "failed",
        Verdict::Passed => "passed",
    }
}

/// The progress bar as `[status, cells]` parts: small however many tests run.
fn bar(session: &Session) -> Value {
    const CELLS: usize = 400;
    let cells = session.progress_cells(CELLS);
    let parts: Vec<Value> = (cells.chunk_by(|a, b| a == b))
        .map(|part| json!([status_char(Some(part[0])), part.len()]))
        .collect();
    json!({ "cells": CELLS, "parts": parts })
}

fn run(session: &Session, extra: &Extra, now: Instant) -> Value {
    let run = session.run();
    let (passed, failed, skipped, planned) = session.progress();
    let phase = match run.phase {
        RunPhase::Idle => "idle",
        RunPhase::Launching => "launching",
        RunPhase::Running => "running",
    };
    let viewed = session.viewed();
    let ended = outcome(session, extra);
    json!({
        "phase": phase,
        "active": run.active(),
        "verdict": verdict_name(session.viewed_verdict()),
        "liveVerdict": verdict_name(run.verdict()),
        "passed": passed,
        "failed": failed,
        "skipped": skipped,
        "planned": planned,
        "bar": bar(session),
        // While active the browser ticks from `startedAtMs`.
        "elapsedMs": session.elapsed(now).as_millis() as u64,
        "startedAtMs": run.active().then_some(extra.run_started_ms).flatten(),
        "runningSinceMs": run.active().then_some(extra.running_since_ms).flatten(),
        "exitCode": ended.exit_code,
        "resultError": ended.error,
        "label": ended.label,
        // Automatic reruns of failures: the setting, and which rerun this is (0: none).
        "rerunFailed": session.rerun_failed(),
        "rerunAttempt": session.rerun_attempt(),
        "viewingActive": session.viewing_active(),
        "viewedId": viewed.map(|entry| entry.id.clone()),
        "resultsReset": session.results_reset(),
        "refreshing": session.refreshing(),
        "command": ended.command,
        "artifacts": artifacts(session),
        // A run this RobotRun reconnected to (ADR 0003 D5): whether it records
        // it, and whether it had ended before.
        "adopted": run.adoption.as_ref().map(|adoption| json!({
            "owner": adoption.owner, "ended": adoption.ended,
        })),
        "adopting": session.adopting(),
    })
}

/// How the shown run ended. Everything comes from the same run as the counts
/// beside it: the viewed history run, else the session's own.
#[derive(Default)]
struct Outcome {
    exit_code: Option<i32>,
    error: Option<String>,
    label: String,
    command: Option<String>,
}

fn outcome(session: &Session, extra: &Extra) -> Outcome {
    if let Some(entry) = session.viewed() {
        let meta = entry.meta.as_ref();
        return Outcome {
            exit_code: meta.and_then(|meta| meta.exit_code),
            error: match &entry.results {
                Loaded::Failed(error) if !error.is_empty() => Some(error.clone()),
                _ => None,
            },
            label: meta.map(|meta| meta.scope.clone()).unwrap_or_default(),
            command: meta.map(|meta| meta.command.clone()),
        };
    }
    // Nothing is shown: no run yet, or a reset.
    if session.viewed_verdict() == Verdict::Idle {
        return Outcome::default();
    }
    let run = session.run();
    Outcome {
        exit_code: run.exit_code,
        error: run.result_error.clone(),
        label: extra.run_label.clone(),
        command: run.last_plan.as_ref().map(command_line),
    }
}

/// The run whose `log.html`/`report.html` the dashboard links: the viewed
/// history run, else the session's last run; nothing while a run is active
/// or after a reset.
fn artifacts(session: &Session) -> Option<Value> {
    if session.run().active() || session.results_reset() {
        return None;
    }
    let dir = match session.viewed() {
        Some(entry) => entry.dir.clone(),
        None => session.run().last_plan.as_ref()?.output_dir.clone(),
    };
    let id = dir.file_name()?.to_str()?.to_string();
    Some(json!({
        "id": id,
        "dir": dir.display().to_string(),
        "log": dir.join("log.html").is_file(),
        "report": dir.join("report.html").is_file(),
    }))
}

fn command_line(plan: &robotrun_core::execution::ExecutionPlan) -> String {
    let quote = |arg: &str| {
        if arg.is_empty() || arg.contains(|c: char| c.is_whitespace() || "'\"$`\\".contains(c)) {
            format!("'{}'", arg.replace('\'', r"'\''"))
        } else {
            arg.to_string()
        }
    };
    // Values of variables with sensitive names are masked, as in
    // `ExecutionPlan::command_display`.
    let mut previous = "";
    let mut shown = vec![quote(&plan.program)];
    for arg in &plan.args {
        shown.push(if previous == "--variable" {
            quote(&robotrun_core::overrides::masked_variable(arg))
        } else {
            quote(arg)
        });
        previous = arg;
    }
    shown.join(" ")
}

/// The plan's environment changes for the review, values masked when sensitive.
fn env_changes(plan: &robotrun_core::execution::ExecutionPlan) -> Vec<Value> {
    use robotrun_core::overrides::{MASK, is_sensitive};
    (plan.env.iter())
        .map(|(name, value)| {
            let value = value.as_ref().map(|value| {
                if is_sensitive(name) {
                    MASK
                } else {
                    value.as_str()
                }
            });
            json!({ "name": name, "value": value })
        })
        .collect()
}

fn dialogs(session: &Session) -> Value {
    let review = session.review().map(|review| {
        let target = review.target.as_ref().map(|target| target.label.clone());
        match &review.plan {
            Ok(plan) => {
                let (kind, sources) = match &plan.kind {
                    PlanKind::Run => ("run", vec![]),
                    PlanKind::Merge { sources } => ("merge", sources.clone()),
                };
                json!({
                    "ok": true,
                    "target": target,
                    "kind": kind,
                    "sources": sources,
                    "tests": plan.test_ids.len(),
                    "scope": scope_name(plan.scope),
                    "scopeLabel": plan.scope.to_string(),
                    "filterExpression": plan.filter_expression,
                    "selectedSuites": plan.selected_suites,
                    "command": command_line(plan),
                    "cwd": plan.cwd.display().to_string(),
                    "outputDir": plan.output_dir.display().to_string(),
                    "virtualEnv": plan.virtual_env.as_ref().map(|p| p.display().to_string()),
                    "env": env_changes(plan),
                })
            }
            Err(blocked) => {
                let error = match blocked {
                    ReviewBlocked::InvalidFilter(error) | ReviewBlocked::Plan(error) => error,
                };
                json!({ "ok": false, "target": target, "error": error })
            }
        }
    });
    json!({
        "review": review,
        "cancelPrompt": session.cancel_prompt().map(|prompt| json!({ "quit": prompt.quit })),
        "pendingDelete": session.pending_delete(),
    })
}

pub fn unix_ms(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_millis() as u64)
}

fn history_entry(entry: &HistoryEntry) -> Value {
    let meta = entry.meta.as_ref();
    let loaded = match &entry.results {
        Loaded::NotLoaded => "no",
        Loaded::Loading => "loading",
        Loaded::Ready(_) => "ready",
        Loaded::Failed(_) => "failed",
    };
    json!({
        "id": entry.id,
        "dir": entry.dir.display().to_string(),
        "startedMs": entry.started.and_then(unix_ms),
        "counts": entry.counts.map(|c| json!({
            "passed": c.passed, "failed": c.failed, "skipped": c.skipped
        })),
        "verdict": meta.map(|m| m.verdict.clone()),
        "scope": meta.map(|m| m.scope.clone()),
        "elapsedMs": meta.and_then(|m| m.elapsed_ms),
        "exitCode": meta.and_then(|m| m.exit_code),
        "planned": meta.map(|m| m.planned.len()),
        "command": meta.map(|m| m.command.clone()),
        "environment": meta.and_then(|m| m.environment.as_ref()).map(|env| json!({
            "name": env.name, "python": env.python, "robot": env.robot,
        })),
        "pinned": entry.pinned(),
        "mergedFrom": entry.merged_from(),
        "missingSources": entry.missing_sources,
        "live": entry.live,
        "broken": entry.broken,
        "loaded": loaded,
        "loadError": match &entry.results { Loaded::Failed(error) => Some(error.clone()), _ => None },
        "hasLog": entry.log().is_file(),
        "hasReport": entry.report().is_file(),
    })
}

fn history(session: &Session) -> Value {
    // Other runs of the project in progress, which `attachRun` watches.
    let live: Vec<Value> = (session.live_runs().iter())
        .map(|run| {
            let manifest = run.manifest.as_deref();
            json!({
                "id": run.id,
                "label": manifest.map(|manifest| manifest.label.clone()),
                "startedMs": manifest.map(|manifest| manifest.started_unix_ms),
            })
        })
        .collect();
    let (dir, setting) = session.results_dir();
    json!({
        "entries": session.history().iter().map(history_entry).collect::<Vec<_>>(),
        "live": live,
        // Where each run gets its folder, and what the project sets for it.
        "folder": { "dir": dir, "setting": setting },
    })
}

fn source_name(source: EnvSource) -> &'static str {
    match source {
        EnvSource::Project => "project",
        EnvSource::Active => "active",
        EnvSource::Virtualenvwrapper => "virtualenvwrapper",
        EnvSource::Pyenv => "pyenv",
        EnvSource::Poetry => "poetry",
        EnvSource::Pipenv => "pipenv",
        EnvSource::Conda => "conda",
        EnvSource::Hatch => "hatch",
        EnvSource::Configured => "configured",
    }
}

fn reason_name(reason: EnvReason) -> &'static str {
    match reason {
        EnvReason::Cli => "command line",
        EnvReason::Remembered => "remembered",
        EnvReason::Default => "configured default",
        EnvReason::Project => "project environment",
        EnvReason::Active => "active environment",
        EnvReason::Path => "PATH",
        EnvReason::Picked => "picked",
    }
}

fn environment(env: &Environment, active: bool) -> Value {
    let (state, python, robot, error) = match &env.probe {
        Probe::Pending => ("pending", None, None, None),
        Probe::Ready { python, robot } => ("ready", Some(python.clone()), robot.clone(), None),
        Probe::Failed(error) => ("failed", None, None, Some(error.clone())),
    };
    json!({
        "name": env.name,
        "source": source_name(env.source),
        "root": env.root.display().to_string(),
        "interpreter": env.interpreter.display().to_string(),
        "probe": state,
        "python": python,
        "robot": robot,
        "error": error,
        "active": active,
    })
}

fn environments(session: &Session) -> Value {
    let active_interpreter = match session.environment() {
        ActiveEnvironment::Environment { interpreter, .. } => Some(interpreter.clone()),
        _ => None,
    };
    let current = match session.environment() {
        ActiveEnvironment::Resolving => json!({ "kind": "resolving" }),
        ActiveEnvironment::Environment {
            interpreter,
            reason,
        } => {
            let env = session.active_environment();
            json!({
                "kind": "environment",
                "interpreter": interpreter.display().to_string(),
                "name": env.map(|env| env.name.clone()),
                "robot": env.and_then(|env| match &env.probe {
                    Probe::Ready { robot, .. } => robot.clone(),
                    _ => None,
                }),
                "python": env.and_then(|env| match &env.probe {
                    Probe::Ready { python, .. } => Some(python.clone()),
                    _ => None,
                }),
                "reason": reason_name(*reason),
            })
        }
        ActiveEnvironment::Command {
            program,
            python,
            reason,
        } => json!({
            "kind": "command",
            "program": program,
            "python": python,
            "reason": reason_name(*reason),
        }),
    };
    json!({
        "list": (session.environments().iter())
            .map(|env| environment(env, Some(&env.interpreter) == active_interpreter.as_ref()))
            .collect::<Vec<_>>(),
        "current": current,
        "warning": session.environment_warning(),
        "scanning": session.environments_scanning(),
    })
}

/// A test's source with syntax tokens, highlighted by core's tokenizer.
pub fn source(session: &Session, test: usize) -> Option<Value> {
    let test = session.project().tests.get(test)?;
    let mut state = LineState::in_section(Section::Settings);
    if test.template.is_some() && !has_template(&test.source) {
        tokenize("Test Template    Inherited", &mut state);
    }
    tokenize("*** Test Cases ***", &mut state);
    let lines: Vec<Value> = (test.source.lines())
        .map(|line| {
            let tokens: Vec<Value> = tokenize(line, &mut state)
                .into_iter()
                .map(|token| {
                    // The browser slices by UTF-16 code units.
                    let start = line[..token.range.start].encode_utf16().count();
                    let len = line[token.range.clone()].encode_utf16().count();
                    json!([start, len, token_name(token.kind)])
                })
                .collect();
            json!({ "text": line, "tokens": tokens })
        })
        .collect();
    Some(json!({
        "test": session.project().tests.iter().position(|t| t.id == test.id),
        "startLine": test.start_line,
        "lines": lines,
    }))
}

fn has_template(source: &str) -> bool {
    source.lines().any(|line| {
        let cell = line
            .trim_start_matches([' ', '\t', '|'])
            .to_ascii_lowercase();
        cell.starts_with("[template]")
    })
}

fn token_name(kind: TokenKind) -> &'static str {
    match kind {
        TokenKind::SectionHeader => "header",
        TokenKind::Setting => "setting",
        TokenKind::Name => "name",
        TokenKind::Keyword => "keyword",
        TokenKind::Argument => "argument",
        TokenKind::Variable => "variable",
        TokenKind::Comment => "comment",
        TokenKind::Continuation => "continuation",
        TokenKind::Control => "control",
        TokenKind::Tag => "tag",
        TokenKind::Separator => "separator",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use robotrun_core::{
        config::Config,
        history::RunMeta,
        protocol::{Command, CoreEvent},
        session::Restore,
    };

    #[test]
    fn an_old_run_is_shown_with_its_own_end_not_the_latest_runs() {
        let now = Instant::now();
        let mut session = Session::new(Project::default(), Config::default(), true);
        session.restore(Restore::default(), now);
        session.handle(
            CoreEvent::Finished {
                code: Some(0),
                cancelled: false,
                elapsed: Default::default(),
                results: Err("the latest run's error".into()),
            },
            now,
        );
        let old = HistoryEntry {
            id: "run-old".into(),
            dir: "/results/run-old".into(),
            meta: Some(RunMeta {
                exit_code: Some(1),
                verdict: "failed".into(),
                scope: "Whole project".into(),
                ..RunMeta::default()
            }),
            started: None,
            counts: None,
            results: Loaded::Ready(Default::default()),
            broken: None,
            missing_sources: vec![],
            live: false,
        };
        let extra = Extra {
            run_label: "the latest run".into(),
            ..Extra::default()
        };
        let latest = run(&session, &extra, now);
        assert_eq!(latest["exitCode"], 0);
        assert_eq!(latest["resultError"], "the latest run's error");
        assert_eq!(latest["label"], "the latest run");

        session.handle(CoreEvent::HistoryScanned(Ok(vec![old])), now);
        let id = "run-old".to_string();
        session.apply(Command::ViewRun { id }, now);
        let viewed = run(&session, &extra, now);
        assert_eq!(viewed["verdict"], "failed");
        assert_eq!(viewed["exitCode"], 1);
        assert_eq!(viewed["resultError"], Value::Null);
        assert_eq!(viewed["label"], "Whole project");

        session.apply(Command::ResetResults, now);
        let reset = run(&session, &extra, now);
        assert_eq!(reset["verdict"], "idle");
        assert_eq!(reset["exitCode"], Value::Null);
    }
}
