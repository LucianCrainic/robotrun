//! Run history (ADR 0002 D5, D6, §5): the `history` module on temporary
//! directories, the `Session`'s viewed run, reset, pin, delete, merge reviews
//! and retention through its public API, and the engine's history jobs.
use robotrun_core::{
    config::Config,
    engine::Engine,
    environments::{EnvSource, Environment, Probe},
    execution::{
        PlanKind,
        results::{RunResults, Status, TestResult},
    },
    history::{
        Counts, EnvRecord, HistoryEntry, Loaded, RunMeta, SIDECAR, merge_plan, new_run_dir,
        prune_candidates, read_meta, run_dir_name, scan, write_meta,
    },
    model::{Project, Suite, Test},
    protocol::{Command, CoreEvent, Effect},
    session::{Restore, Session, Verdict},
    state::ProjectState,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tempfile::TempDir;

// ---- fixtures ----

fn at(ms: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(ms)
}

fn result(long_name: &str, status: Status) -> TestResult {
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

/// Results of `Project.Suite.Test {i}` for each status given.
fn run_results(statuses: &[Status]) -> RunResults {
    RunResults {
        tests: (statuses.iter().enumerate())
            .map(|(i, status)| result(&format!("Project.Suite.Test {i}"), *status))
            .collect(),
        ..RunResults::default()
    }
}

/// A scanned entry under `/results` started at `ms`.
fn entry(id: &str, ms: u64) -> HistoryEntry {
    HistoryEntry {
        id: id.into(),
        dir: PathBuf::from("/results").join(id),
        meta: Some(RunMeta {
            format: 1,
            start_unix_ms: ms,
            verdict: "passed".into(),
            ..RunMeta::default()
        }),
        started: Some(at(ms)),
        counts: None,
        results: Loaded::NotLoaded,
        broken: None,
        missing_sources: vec![],
    }
}
fn pinned(mut entry: HistoryEntry) -> HistoryEntry {
    entry.meta.as_mut().unwrap().pinned = true;
    entry
}
fn merged(mut entry: HistoryEntry, sources: &[&str]) -> HistoryEntry {
    entry.meta.as_mut().unwrap().merged_from = sources.iter().map(|s| (*s).into()).collect();
    entry
}
fn loaded(mut entry: HistoryEntry, statuses: &[Status]) -> HistoryEntry {
    entry.results = Loaded::Ready(Arc::new(run_results(statuses)));
    entry
}

/// Tests `id{i}` named `Test {i}` of `Project.Suite`, in an empty temporary root.
fn project(root: &Path) -> Project {
    let path = root.join("sub/suite.robot");
    Project {
        root: root.to_owned(),
        tests: (0..3)
            .map(|i| Test {
                id: format!("id{i}"),
                name: format!("Test {i}"),
                suite_name: "Project.Suite".into(),
                path: path.clone(),
                ..Test::default()
            })
            .collect(),
        suites: vec![Suite {
            name: "Suite".into(),
            long_name: "Project.Suite".into(),
            path,
            tests: vec![0, 1, 2],
        }],
        ..Project::default()
    }
}

/// A session over `project` without `restore` (ADR 0001 behaviour).
fn plain(config: Config) -> (TempDir, Session) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    (directory, Session::new(project(&root), config, true))
}

/// A restored session: it scans `<root>/.robotrun/results`, records runs and prunes.
fn restored_with(config: Config, state: ProjectState) -> (TempDir, Session) {
    let (directory, mut s) = plain(config);
    let effects = s.restore(
        Restore {
            state,
            ..Restore::default()
        },
        Instant::now(),
    );
    let dir = history_dir(&s);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::ScanHistory { dir: d } if *d == dir)),
        "{effects:?}"
    );
    (directory, s)
}
fn restored() -> (TempDir, Session) {
    restored_with(Config::default(), ProjectState::default())
}
fn history_dir(s: &Session) -> PathBuf {
    s.project().root.join(".robotrun/results")
}

/// Effects in a comparable shape; `SaveState` (the state agent's) is left out.
fn kinds(effects: &[Effect]) -> Vec<String> {
    effects
        .iter()
        .filter_map(|effect| {
            Some(match effect {
                Effect::SaveState { .. } => return None,
                Effect::Notify(notice) => format!("Notify({notice:?})"),
                Effect::Start(plan) => format!("Start({:?})", plan.kind),
                Effect::LoadRun { id, .. } => format!("LoadRun({id})"),
                Effect::RecordRun { dir, .. } => {
                    format!("RecordRun({})", dir.file_name().unwrap().to_string_lossy())
                }
                Effect::UpdateRunMeta { dir, meta } => format!(
                    "UpdateRunMeta({}, pinned={})",
                    dir.file_name().unwrap().to_string_lossy(),
                    meta.pinned
                ),
                Effect::DeleteRuns { runs, prune } => {
                    let ids: Vec<_> = runs.iter().map(|(id, _)| id.as_str()).collect();
                    format!("DeleteRuns({}, prune={prune})", ids.join(" "))
                }
                Effect::ScanHistory { .. } => "ScanHistory".into(),
                Effect::StatusChanged { .. } => "StatusChanged".into(),
                Effect::RunStarted => "RunStarted".into(),
                Effect::RunEnded => "RunEnded".into(),
                Effect::ShowOutput => "ShowOutput".into(),
                Effect::Exit => "Exit".into(),
                other => format!("{other:?}"),
            })
        })
        .collect()
}
fn cmd(s: &mut Session, command: Command) -> Vec<String> {
    kinds(&s.apply(command, Instant::now()))
}
fn ev(s: &mut Session, event: CoreEvent) -> Vec<String> {
    kinds(&s.handle(event, Instant::now()))
}

fn key_of(s: &Session, label: &str) -> String {
    let node = s.tree().nodes().iter().find(|n| n.label == label);
    node.unwrap_or_else(|| panic!("no node {label}"))
        .key
        .clone()
}
/// Review and start a run of every test (the `sub/` node); returns ConfirmRun's effects.
fn start_all(s: &mut Session) -> Vec<Effect> {
    let key = key_of(s, "sub/");
    s.apply(Command::ReviewNode { key }, Instant::now());
    s.apply(Command::ConfirmRun, Instant::now())
}
fn finish(s: &mut Session, code: i32, results: RunResults) -> Vec<Effect> {
    s.handle(
        CoreEvent::Finished {
            code: Some(code),
            cancelled: false,
            elapsed: Duration::from_millis(2_500),
            results: Ok(results),
        },
        Instant::now(),
    )
}
/// The output directory name of the run started last.
fn last_run_id(s: &Session) -> String {
    let plan = s.run().last_plan.as_ref().unwrap();
    plan.output_dir
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}
fn statuses(s: &Session) -> Vec<Option<Status>> {
    (0..3).map(|test| s.status_of(test)).collect()
}

// ---- history module ----

#[test]
fn run_directory_names_are_sortable_local_time_with_a_counter() {
    let name = run_dir_name(at(1_765_046_883_000), 7);
    let parts: Vec<_> = name.split('-').collect();
    assert_eq!(parts.len(), 4, "{name}");
    assert_eq!(parts[0], "run");
    assert!(parts[1].len() == 8 && parts[1].chars().all(|c| c.is_ascii_digit()));
    assert!(parts[2].len() == 6 && parts[2].chars().all(|c| c.is_ascii_digit()));
    assert_eq!(parts[3], "0007");
    assert!(run_dir_name(at(0), 12).ends_with("-0012"));
    // Later starts sort later; the counter breaks ties within a second.
    let mut names = vec![
        run_dir_name(at(1_765_046_883_000 + 86_400_000 * 40), 1),
        run_dir_name(at(1_765_046_883_000 + 3_600_000), 1),
        run_dir_name(at(1_765_046_883_000), 2),
        run_dir_name(at(1_765_046_883_000), 1),
    ];
    let expected: Vec<_> = names.iter().rev().cloned().collect();
    names.sort();
    assert_eq!(names, expected);
}

#[test]
fn a_new_run_directory_takes_the_first_free_counter_and_is_not_created() {
    let temp = tempfile::tempdir().unwrap();
    for _ in 0..5 {
        let now = SystemTime::now();
        let taken = [run_dir_name(now, 1), run_dir_name(now, 2)];
        for name in &taken {
            fs::create_dir_all(temp.path().join(name)).unwrap();
        }
        let fresh = new_run_dir(temp.path()).unwrap();
        assert_eq!(fresh.parent(), Some(temp.path()));
        assert!(!fresh.exists(), "not created");
        let name = fresh.file_name().unwrap().to_str().unwrap().to_owned();
        if name[..name.len() - 4] != taken[0][..taken[0].len() - 4] {
            continue; // the second changed meanwhile
        }
        assert_eq!(name, run_dir_name(now, 3));
        let again = new_run_dir(temp.path()).unwrap();
        assert_ne!(again, fresh, "a name handed out is not handed out again");
        return;
    }
    panic!("the clock never stayed within one second");
}

#[test]
fn sidecars_round_trip_atomically_and_read_unknown_keys_and_newer_formats() {
    let temp = tempfile::tempdir().unwrap();
    assert_eq!(read_meta(temp.path()).unwrap(), None);
    let meta = RunMeta {
        format: 1,
        start: "2026-12-06T18:48:03Z".into(),
        start_unix_ms: 1_765_046_883_000,
        elapsed_ms: Some(12_345),
        exit_code: Some(1),
        verdict: "failed".into(),
        scope: "2 failed tests".into(),
        planned: vec!["a".into(), "b".into()],
        command: "python -m robot --outputdir x".into(),
        merged_from: vec!["run-1".into()],
        pinned: true,
        counts: Some(Counts {
            passed: 8,
            failed: 2,
            skipped: 1,
        }),
        environment: Some(EnvRecord {
            name: ".venv".into(),
            path: "/p/.venv".into(),
            python: Some("3.12.3".into()),
            robot: None,
        }),
    };
    write_meta(temp.path(), &meta).unwrap();
    assert_eq!(read_meta(temp.path()).unwrap(), Some(meta.clone()));
    let files: Vec<_> = fs::read_dir(temp.path()).unwrap().collect();
    assert_eq!(files.len(), 1, "no temporary file is left behind");
    // Overwrites replace the file.
    let unpinned = RunMeta {
        pinned: false,
        ..meta.clone()
    };
    write_meta(temp.path(), &unpinned).unwrap();
    assert!(!read_meta(temp.path()).unwrap().unwrap().pinned);
    // A newer writer's file: unknown keys are ignored, missing ones default.
    fs::write(
        temp.path().join(SIDECAR),
        "format = 9\nverdict = \"passed\"\nshiny = [1, 2]\n[later]\nkey = true\n",
    )
    .unwrap();
    let newer = read_meta(temp.path()).unwrap().unwrap();
    assert_eq!((newer.format, newer.verdict.as_str()), (9, "passed"));
    assert_eq!(newer.counts, None);
    fs::write(temp.path().join(SIDECAR), "verdict = [").unwrap();
    assert!(read_meta(temp.path()).is_err());
}

fn write_run(dir: &Path, meta: Option<&RunMeta>, output: bool) {
    fs::create_dir_all(dir).unwrap();
    if let Some(meta) = meta {
        write_meta(dir, meta).unwrap();
    }
    if output {
        fs::write(dir.join("output.xml"), "<robot/>").unwrap();
    }
}
fn set_mtime(path: &Path, time: SystemTime) {
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

#[test]
fn scanning_lists_runs_newest_first_and_never_fails_because_of_one() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("results");
    assert!(
        scan(&dir).unwrap().is_empty(),
        "a missing history has no runs"
    );
    let meta = |ms: u64, verdict: &str| RunMeta {
        start_unix_ms: ms,
        verdict: verdict.into(),
        counts: Some(Counts {
            passed: 1,
            failed: 0,
            skipped: 0,
        }),
        ..RunMeta::default()
    };
    write_run(&dir.join("run-a"), Some(&meta(1_000_000, "passed")), true);
    write_run(&dir.join("run-b"), Some(&meta(3_000_000, "failed")), true);
    // No sidecar: ordered by output.xml's mtime.
    write_run(&dir.join("plain"), None, true);
    set_mtime(&dir.join("plain/output.xml"), at(2_000_000));
    // Not runs: an empty directory and a file.
    fs::create_dir_all(dir.join("notes")).unwrap();
    fs::write(dir.join("run-file"), "").unwrap();
    // Broken: an unreadable sidecar, and a run without output.xml.
    write_run(&dir.join("garbled"), None, true);
    fs::write(dir.join("garbled").join(SIDECAR), "start_unix_ms = \"x\"").unwrap();
    write_run(&dir.join("lost"), Some(&meta(500_000, "error")), false);
    // A cancelled run may have no output.xml: listed, not broken, not loadable.
    write_run(
        &dir.join("stopped"),
        Some(&meta(400_000, "cancelled")),
        false,
    );
    // A merge of run-a and a deleted run.
    let mut merge = meta(4_000_000, "passed");
    merge.merged_from = vec!["run-a".into(), "run-gone".into()];
    write_run(&dir.join("run-m"), Some(&merge), true);

    let entries = scan(&dir).unwrap();
    let ids: Vec<_> = entries.iter().map(|e| e.id.as_str()).collect();
    let readable: Vec<_> = (entries.iter())
        .filter(|e| e.id != "garbled")
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(
        readable,
        ["run-m", "run-b", "plain", "run-a", "lost", "stopped"],
        "{ids:?}"
    );
    assert!(!ids.contains(&"notes") && !ids.contains(&"run-file"));
    let by_id = |id: &str| entries.iter().find(|e| e.id == id).unwrap();
    assert_eq!(by_id("run-b").started, Some(at(3_000_000)));
    assert_eq!(by_id("run-b").counts.unwrap().passed, 1);
    assert!(by_id("plain").meta.is_none());
    assert_eq!(by_id("plain").started, Some(at(2_000_000)));
    assert_eq!(by_id("plain").counts, None);
    assert!(by_id("garbled").broken.is_some());
    assert!(
        by_id("garbled").started.is_some(),
        "falls back to file times"
    );
    assert!(
        by_id("lost")
            .broken
            .as_ref()
            .unwrap()
            .contains("output.xml")
    );
    assert!(by_id("stopped").broken.is_none());
    assert!(matches!(by_id("stopped").results, Loaded::Failed(_)));
    assert!(matches!(by_id("run-a").results, Loaded::NotLoaded));
    assert_eq!(by_id("run-m").missing_sources, ["run-gone"]);
    assert!(by_id("run-a").missing_sources.is_empty());
}

#[test]
fn prune_candidates_spare_pinned_merged_and_source_runs() {
    let entries = vec![
        merged(entry("m", 9), &["s"]),
        entry("e", 8),
        entry("d", 7),
        pinned(entry("p", 6)),
        entry("c", 5),
        entry("s", 4),
        entry("b", 3),
        entry("a", 2),
    ];
    // Eligible: e d c b a (5). With the new run, keep 3 → delete 3, oldest first.
    assert_eq!(prune_candidates(&entries, 3), ["a", "b", "c"]);
    assert_eq!(prune_candidates(&entries, 6), Vec::<String>::new());
    assert_eq!(prune_candidates(&entries, 5), ["a"], "the new run counts");
    assert_eq!(prune_candidates(&entries, 1), ["a", "b", "c", "d", "e"]);
    assert!(
        prune_candidates(&entries, 0).is_empty(),
        "0 keeps every run"
    );
    assert!(prune_candidates(&[], 1).is_empty());
}

#[test]
fn merge_plans_run_rebot_over_sources_oldest_first() {
    let newest_first = [
        entry("run-c", 3_000),
        entry("run-a", 1_000),
        entry("run-b", 2_000),
    ];
    let sources: Vec<&HistoryEntry> = newest_first.iter().collect();
    let output = PathBuf::from("/results/run-merge");
    let config = Config {
        robot: "/x/bin/robot".into(),
        working_dir: Some("/work".into()),
        ..Config::default()
    };
    let plan = merge_plan(&config, None, &sources, output.clone()).unwrap();
    assert_eq!(plan.program, "/x/bin/rebot");
    assert_eq!(
        plan.args,
        [
            "--merge",
            "--outputdir",
            "/results/run-merge",
            "--output",
            "output.xml",
            "--log",
            "log.html",
            "--report",
            "report.html",
            "/results/run-a/output.xml",
            "/results/run-b/output.xml",
            "/results/run-c/output.xml",
        ]
    );
    assert_eq!(
        plan.kind,
        PlanKind::Merge {
            sources: vec!["run-a".into(), "run-b".into(), "run-c".into()]
        }
    );
    assert_eq!(plan.cwd, Path::new("/work"));
    assert_eq!(plan.output_dir, output);
    assert!(plan.test_ids.is_empty() && plan.expected_tests.is_empty());
    assert!(plan.source_stamps.is_empty() && plan.selection_file.is_none());
    assert_eq!(plan.virtual_env, None);

    let python = Config {
        python: Some("/usr/bin/python3".into()),
        ..Config::default()
    };
    let plan = merge_plan(&python, None, &sources, output.clone()).unwrap();
    assert_eq!(plan.program, "/usr/bin/python3");
    assert_eq!(plan.args[..3], ["-m", "robot.rebot", "--merge"]);
    let bare = merge_plan(&Config::default(), None, &sources, output.clone()).unwrap();
    assert_eq!(bare.program, "rebot");
    assert_eq!(
        bare.cwd,
        Path::new("/results"),
        "without a working directory"
    );

    let environment = Environment {
        name: ".venv".into(),
        source: EnvSource::Project,
        root: "/p/.venv".into(),
        interpreter: "/p/.venv/bin/python".into(),
        probe: Probe::Pending,
    };
    let plan = merge_plan(&python, Some(&environment), &sources, output.clone()).unwrap();
    assert_eq!(plan.program, "/p/.venv/bin/python");
    assert_eq!(plan.args[..2], ["-m", "robot.rebot"]);
    assert_eq!(plan.virtual_env.as_deref(), Some(Path::new("/p/.venv")));

    assert!(merge_plan(&config, None, &sources[..1], output.clone()).is_err());
    let twice = [&newest_first[0], &newest_first[0]];
    assert!(merge_plan(&config, None, &twice, output.clone()).is_err());
    let odd = Config {
        robot: "/x/bin/pybot".into(),
        ..Config::default()
    };
    assert!(merge_plan(&odd, None, &sources, output).is_err());
}

// ---- session: the viewed run ----

#[test]
fn a_finished_run_becomes_the_viewed_entry_and_is_recorded() {
    let (_directory, mut s) = restored();
    ev(&mut s, CoreEvent::HistoryScanned(Ok(vec![])));
    assert!(s.viewed().is_none());
    start_all(&mut s);
    assert!(s.viewing_active());
    s.handle(CoreEvent::Launched, Instant::now());
    assert!(s.viewing_active());
    let effects = finish(
        &mut s,
        1,
        run_results(&[Status::Pass, Status::Fail, Status::Skip]),
    );
    let id = last_run_id(&s);
    let kinds = kinds(&effects);
    let finished = kinds
        .iter()
        .position(|k| k.starts_with("Notify(RunFinished"))
        .unwrap();
    assert_eq!(kinds[finished + 1], format!("RecordRun({id})"), "{kinds:?}");
    let Some(Effect::RecordRun { dir, meta }) = effects
        .iter()
        .find(|effect| matches!(effect, Effect::RecordRun { .. }))
    else {
        unreachable!()
    };
    assert_eq!(dir, &s.run().last_plan.as_ref().unwrap().output_dir);
    assert_eq!(meta.scope, "sub");
    assert_eq!(meta.planned, ["id0", "id1", "id2"]);
    assert_eq!(meta.verdict, "failed");
    assert_eq!(meta.exit_code, Some(1));
    assert_eq!(meta.elapsed_ms, Some(2_500));
    assert_eq!(
        meta.counts,
        Some(Counts {
            passed: 1,
            failed: 1,
            skipped: 1
        })
    );
    assert_eq!(
        meta.command,
        s.run().last_plan.as_ref().unwrap().command_display()
    );
    assert!(meta.merged_from.is_empty() && !meta.pinned);
    assert_eq!(
        (meta.start_unix_ms, meta.start.as_str()),
        (0, ""),
        "the engine stamps it"
    );
    assert_eq!(meta.environment, None, "robot on PATH");

    assert!(!s.viewing_active());
    assert_eq!(s.history()[0].id, id);
    assert_eq!(s.viewed().unwrap().id, id);
    assert_eq!(
        statuses(&s),
        [Some(Status::Pass), Some(Status::Fail), Some(Status::Skip)]
    );
    assert_eq!(s.test_result(1).unwrap().status, Status::Fail);
    assert_eq!(s.viewed_verdict(), Verdict::Failed);
    assert_eq!(s.progress(), (1, 1, 1, 3));
    assert_eq!(s.result_test_id(2), Some("id2"));

    // The engine's final entry replaces it and keeps the loaded results.
    let mut recorded = entry(&id, 99);
    recorded.dir = dir.clone();
    assert!(
        ev(
            &mut s,
            CoreEvent::RunRecorded {
                id: id.clone(),
                result: Ok(recorded)
            }
        )
        .is_empty()
    );
    assert_eq!(s.history().len(), 1);
    assert_eq!(s.history()[0].started, Some(at(99)));
    assert!(matches!(s.history()[0].results, Loaded::Ready(_)));
    assert_eq!(statuses(&s)[1], Some(Status::Fail));
    assert_eq!(
        ev(
            &mut s,
            CoreEvent::RunRecorded {
                id,
                result: Err("disk full".into())
            }
        ),
        ["Notify(HistoryFailed { error: \"disk full\" })"]
    );
}

#[test]
fn without_restore_runs_are_viewed_but_not_recorded_or_pruned() {
    let (_directory, mut s) = plain(Config {
        history_keep: 1,
        ..Config::default()
    });
    for _ in 0..3 {
        let started = kinds(&start_all(&mut s));
        assert!(
            !started.iter().any(|k| k.starts_with("DeleteRuns")),
            "{started:?}"
        );
        let finished = kinds(&finish(&mut s, 0, run_results(&[Status::Pass])));
        assert!(
            !finished.iter().any(|k| k.starts_with("RecordRun")),
            "{finished:?}"
        );
    }
    assert_eq!(s.viewed().unwrap().id, last_run_id(&s));
    assert_eq!(s.status_of(0), Some(Status::Pass));
}

#[test]
fn viewing_another_run_changes_the_statuses_the_tree_shows() {
    let (_directory, mut s) = restored();
    let old = entry("run-old", 1_000);
    let new = entry("run-new", 2_000);
    // The newest readable run is viewed; its results load lazily.
    assert_eq!(
        ev(&mut s, CoreEvent::HistoryScanned(Ok(vec![new, old]))),
        ["LoadRun(run-new)"]
    );
    assert_eq!(s.viewed().unwrap().id, "run-new");
    assert!(matches!(s.viewed().unwrap().results, Loaded::Loading));
    assert_eq!(statuses(&s), [None, None, None], "not loaded yet");
    let loaded_new = CoreEvent::RunLoaded {
        id: "run-new".into(),
        results: Ok(run_results(&[Status::Pass, Status::Pass, Status::Pass])),
    };
    assert!(ev(&mut s, loaded_new).is_empty());
    assert_eq!(statuses(&s), [Some(Status::Pass); 3]);
    assert_eq!(
        s.history_entry("run-new").unwrap().counts,
        Some(Counts {
            passed: 3,
            failed: 0,
            skipped: 0
        })
    );
    assert_eq!(
        cmd(
            &mut s,
            Command::FocusRun {
                id: "run-old".into()
            }
        ),
        ["LoadRun(run-old)"]
    );
    assert!(
        cmd(
            &mut s,
            Command::FocusRun {
                id: "run-old".into()
            }
        )
        .is_empty(),
        "loading"
    );
    assert!(
        cmd(
            &mut s,
            Command::FocusRun {
                id: "run-new".into()
            }
        )
        .is_empty(),
        "loaded"
    );
    assert!(
        ev(
            &mut s,
            CoreEvent::RunLoaded {
                id: "run-old".into(),
                results: Ok(run_results(&[Status::Fail, Status::Skip])),
            }
        )
        .is_empty()
    );
    assert_eq!(statuses(&s), [Some(Status::Pass); 3], "focus does not view");
    assert!(
        cmd(
            &mut s,
            Command::ViewRun {
                id: "run-old".into()
            }
        )
        .is_empty()
    );
    assert_eq!(s.viewed().unwrap().id, "run-old");
    assert_eq!(statuses(&s), [Some(Status::Fail), Some(Status::Skip), None]);
    assert_eq!(s.test_result(0).unwrap().long_name, "Project.Suite.Test 0");
    assert_eq!(s.progress(), (0, 1, 1, 2));
    assert_eq!(s.viewed_verdict(), Verdict::Passed, "the sidecar's verdict");

    // Unknown and unreadable runs are refused; the view stays.
    assert_eq!(
        cmd(&mut s, Command::ViewRun { id: "run-x".into() }),
        ["Notify(RunUnavailable { id: \"run-x\", reason: \"The run is not in the history\" })"]
    );
    let mut broken = entry("run-broken", 500);
    broken.broken = Some("output.xml is missing".into());
    let scanned = vec![entry("run-new", 2_000), entry("run-old", 1_000), broken];
    assert!(ev(&mut s, CoreEvent::HistoryScanned(Ok(scanned))).is_empty());
    assert_eq!(s.viewed().unwrap().id, "run-old", "a rescan keeps the view");
    assert_eq!(
        statuses(&s)[0],
        Some(Status::Fail),
        "and the loaded results"
    );
    assert_eq!(
        cmd(
            &mut s,
            Command::ViewRun {
                id: "run-broken".into()
            }
        ),
        ["Notify(RunUnavailable { id: \"run-broken\", reason: \"output.xml is missing\" })"]
    );
    assert_eq!(s.viewed().unwrap().id, "run-old");
    // Viewing is refused while a run is active; the active run is viewed.
    start_all(&mut s);
    assert!(s.viewed().is_none() && s.viewing_active());
    assert_eq!(statuses(&s), [None, None, None]);
    assert_eq!(
        cmd(
            &mut s,
            Command::ViewRun {
                id: "run-old".into()
            }
        ),
        ["Notify(WaitForActiveRun)"]
    );
}

#[test]
fn a_viewed_run_that_cannot_be_loaded_is_reported() {
    let (_directory, mut s) = restored();
    ev(
        &mut s,
        CoreEvent::HistoryScanned(Ok(vec![entry("run-a", 1)])),
    );
    assert_eq!(
        ev(
            &mut s,
            CoreEvent::RunLoaded {
                id: "run-a".into(),
                results: Err("Cannot read output.xml".into()),
            }
        ),
        ["Notify(RunUnavailable { id: \"run-a\", reason: \"Cannot read output.xml\" })"]
    );
    assert!(matches!(s.history()[0].results, Loaded::Failed(_)));
    assert_eq!(
        ev(&mut s, CoreEvent::HistoryScanned(Err("denied".into()))),
        ["Notify(HistoryFailed { error: \"denied\" })"]
    );
    assert_eq!(cmd(&mut s, Command::RefreshHistory), ["ScanHistory"]);
}

#[test]
fn reset_shows_a_neutral_tree_is_persisted_and_survives_a_rescan() {
    let (_directory, mut s) = restored();
    ev(&mut s, CoreEvent::HistoryScanned(Ok(vec![])));
    start_all(&mut s);
    assert_eq!(
        cmd(&mut s, Command::ResetResults),
        ["Notify(WaitForActiveRun)"]
    );
    finish(
        &mut s,
        1,
        run_results(&[Status::Fail, Status::Pass, Status::Pass]),
    );
    let id = last_run_id(&s);
    assert_eq!(cmd(&mut s, Command::ResetResults), ["Notify(ResultsReset)"]);
    assert!(s.results_reset() && s.state().results_reset);
    assert!(s.viewed().is_none());
    assert_eq!(statuses(&s), [None, None, None]);
    assert_eq!(s.progress(), (0, 0, 0, 0));
    assert_eq!(s.viewed_verdict(), Verdict::Idle);
    assert!(s.test_result(0).is_none() && s.result_test_id(0).is_none());
    assert_eq!(s.history().len(), 1, "nothing is deleted");
    assert_eq!(
        s.run().verdict(),
        Verdict::Failed,
        "the session's run is kept"
    );
    assert_eq!(
        cmd(&mut s, Command::ReviewFailed),
        ["Notify(NoFailuresToRerun)"]
    );
    // Viewing a run clears the reset.
    assert!(cmd(&mut s, Command::ViewRun { id }).is_empty());
    assert!(!s.results_reset());
    assert_eq!(s.status_of(0), Some(Status::Fail));

    // A restored reset survives the startup scan, until a run finishes.
    let (_directory, mut s) = restored_with(
        Config::default(),
        ProjectState {
            results_reset: true,
            ..ProjectState::default()
        },
    );
    let scanned = vec![loaded(entry("run-a", 1), &[Status::Pass])];
    assert!(ev(&mut s, CoreEvent::HistoryScanned(Ok(scanned))).is_empty());
    assert!(s.viewed().is_none() && s.results_reset());
    assert_eq!(s.status_of(0), None);
    start_all(&mut s);
    finish(&mut s, 0, run_results(&[Status::Pass]));
    assert!(!s.results_reset() && !s.state().results_reset);
    assert_eq!(s.viewed().unwrap().id, last_run_id(&s));
}

#[test]
fn rerunning_failures_reads_the_viewed_run() {
    let (_directory, mut s) = restored();
    let scanned = vec![
        loaded(
            entry("run-new", 2),
            &[Status::Pass, Status::Fail, Status::Pass],
        ),
        loaded(
            entry("run-old", 1),
            &[Status::Pass, Status::Pass, Status::Fail],
        ),
    ];
    assert!(ev(&mut s, CoreEvent::HistoryScanned(Ok(scanned))).is_empty());
    assert_eq!(
        cmd(&mut s, Command::ReviewFailed),
        ["Notify(Review { tests: 1 })"]
    );
    let review = s.review().unwrap();
    assert_eq!(review.target.as_ref().unwrap().label, "1 failed test");
    assert_eq!(review.plan.as_ref().unwrap().test_ids, ["id1"]);
    cmd(&mut s, Command::CloseReview);
    cmd(
        &mut s,
        Command::ViewRun {
            id: "run-old".into(),
        },
    );
    cmd(&mut s, Command::ReviewFailed);
    assert_eq!(s.review().unwrap().plan.as_ref().unwrap().test_ids, ["id2"]);
    cmd(&mut s, Command::CloseReview);
    // ReviewResult indexes the viewed run's results.
    cmd(&mut s, Command::ReviewResult { index: 0 });
    assert_eq!(s.review().unwrap().plan.as_ref().unwrap().test_ids, ["id0"]);
    cmd(&mut s, Command::CloseReview);
    assert_eq!(
        cmd(&mut s, Command::ReviewResult { index: 3 }),
        ["Notify(NoResultToRerun)"]
    );
}

// ---- session: pin, delete, retention, merge ----

#[test]
fn pinning_updates_the_sidecar_and_reports_it() {
    let (_directory, mut s) = restored();
    let mut plain_entry = entry("run-plain", 1);
    plain_entry.meta = None;
    ev(
        &mut s,
        CoreEvent::HistoryScanned(Ok(vec![entry("run-a", 2), plain_entry])),
    );
    assert_eq!(
        cmd(&mut s, Command::TogglePin { id: "run-a".into() }),
        [
            "UpdateRunMeta(run-a, pinned=true)",
            "Notify(RunPinned { pinned: true })"
        ]
    );
    assert!(s.history_entry("run-a").unwrap().pinned());
    assert_eq!(
        cmd(&mut s, Command::TogglePin { id: "run-a".into() }),
        [
            "UpdateRunMeta(run-a, pinned=false)",
            "Notify(RunPinned { pinned: false })"
        ]
    );
    // A run without a sidecar gets a minimal one.
    let effects = s.apply(
        Command::TogglePin {
            id: "run-plain".into(),
        },
        Instant::now(),
    );
    let Some(Effect::UpdateRunMeta { dir, meta }) = effects.first() else {
        panic!("{effects:?}")
    };
    assert_eq!(dir, Path::new("/results/run-plain"));
    assert!(meta.pinned && meta.format == 1 && meta.start_unix_ms == 1);
    let written = RunMeta {
        pinned: true,
        verdict: "passed".into(),
        ..RunMeta::clone(meta)
    };
    assert!(
        ev(
            &mut s,
            CoreEvent::RunMetaUpdated {
                id: "run-plain".into(),
                result: Ok(written.clone())
            }
        )
        .is_empty()
    );
    assert_eq!(s.history_entry("run-plain").unwrap().meta, Some(written));
    assert_eq!(
        ev(
            &mut s,
            CoreEvent::RunMetaUpdated {
                id: "run-a".into(),
                result: Err("read-only".into())
            }
        ),
        ["Notify(HistoryFailed { error: \"read-only\" })"]
    );
    assert_eq!(
        cmd(&mut s, Command::TogglePin { id: "run-x".into() }),
        ["Notify(RunUnavailable { id: \"run-x\", reason: \"The run is not in the history\" })"]
    );
    // A run pinned before it is recorded is pinned once recorded.
    start_all(&mut s);
    finish(&mut s, 0, run_results(&[Status::Pass]));
    let id = last_run_id(&s);
    assert_eq!(
        cmd(&mut s, Command::TogglePin { id: id.clone() }),
        ["Notify(RunPinned { pinned: true })"]
    );
    assert_eq!(
        ev(
            &mut s,
            CoreEvent::RunRecorded {
                id: id.clone(),
                result: Ok(entry(&id, 3))
            }
        ),
        [format!("UpdateRunMeta({id}, pinned=true)")]
    );
    assert!(s.history_entry(&id).unwrap().pinned());
}

#[test]
fn deleting_runs_asks_first_then_forgets_them() {
    let (_directory, mut s) = restored();
    let scanned = vec![
        merged(entry("run-m", 4), &["run-a", "run-b"]),
        entry("run-b", 3),
        entry("run-a", 2),
    ];
    ev(&mut s, CoreEvent::HistoryScanned(Ok(scanned)));
    cmd(&mut s, Command::ViewRun { id: "run-b".into() });
    let ask = |ids: &[&str]| Command::DeleteRuns {
        ids: ids.iter().map(|id| (*id).into()).collect(),
    };
    assert!(cmd(&mut s, ask(&["run-x"])).is_empty());
    assert_eq!(s.pending_delete(), None, "nothing to delete");
    assert!(cmd(&mut s, ask(&["run-b", "run-x", "run-b"])).is_empty());
    assert_eq!(s.pending_delete(), Some(&["run-b".to_owned()][..]));
    assert!(cmd(&mut s, Command::DismissDelete).is_empty());
    assert_eq!(s.pending_delete(), None);
    assert!(
        cmd(&mut s, Command::ConfirmDelete).is_empty(),
        "nothing pending"
    );
    cmd(&mut s, ask(&["run-b"]));
    let effects = s.apply(Command::ConfirmDelete, Instant::now());
    assert_eq!(kinds(&effects), ["DeleteRuns(run-b, prune=false)"]);
    let Some(Effect::DeleteRuns { runs, .. }) = effects.first() else {
        unreachable!()
    };
    assert_eq!(runs[0].1, Path::new("/results/run-b"));
    assert_eq!(s.pending_delete(), None);
    assert_eq!(s.history().len(), 3, "until the engine answers");
    assert_eq!(
        ev(
            &mut s,
            CoreEvent::RunsDeleted {
                ids: vec!["run-b".into()],
                errors: vec!["run-z: denied".into()],
                prune: false
            }
        ),
        ["Notify(RunsDeleted { count: 1, errors: [\"run-z: denied\"], prune: false })"]
    );
    let ids: Vec<_> = s.history().iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["run-m", "run-a"]);
    assert!(s.viewed().is_none(), "the deleted run is no longer viewed");
    assert_eq!(s.history_entry("run-m").unwrap().missing_sources, ["run-b"]);
}

#[test]
fn retention_prunes_when_a_run_starts_and_only_when_needed() {
    let config = Config {
        history_keep: 3,
        ..Config::default()
    };
    let (_directory, mut s) = restored_with(config, ProjectState::default());
    let scanned = vec![
        entry("run-d", 4),
        pinned(entry("run-c", 3)),
        entry("run-b", 2),
        entry("run-a", 1),
    ];
    ev(&mut s, CoreEvent::HistoryScanned(Ok(scanned)));
    // Unpinned: d b a; with the new run 4 > 3: the oldest goes.
    assert_eq!(
        kinds(&start_all(&mut s)),
        [
            "RunStarted",
            "Notify(Launching)",
            "DeleteRuns(run-a, prune=true)",
            "Start(Run)"
        ]
    );
    finish(&mut s, 0, run_results(&[Status::Pass]));
    ev(
        &mut s,
        CoreEvent::RunsDeleted {
            ids: vec!["run-a".into()],
            errors: vec![],
            prune: true,
        },
    );
    // new d b (3) + the next run: b goes.
    let started = kinds(&start_all(&mut s));
    assert_eq!(started[2], "DeleteRuns(run-b, prune=true)", "{started:?}");
    finish(&mut s, 0, run_results(&[Status::Pass]));
    ev(
        &mut s,
        CoreEvent::RunsDeleted {
            ids: vec!["run-b".into()],
            errors: vec![],
            prune: true,
        },
    );
    // Within the limit after a generous keep: no effect at all.
    let (_directory, mut s) = restored_with(
        Config {
            history_keep: 10,
            ..Config::default()
        },
        ProjectState::default(),
    );
    ev(
        &mut s,
        CoreEvent::HistoryScanned(Ok(vec![entry("run-a", 1)])),
    );
    assert_eq!(
        kinds(&start_all(&mut s)),
        ["RunStarted", "Notify(Launching)", "Start(Run)"]
    );
}

fn merge_session(config: Config) -> (TempDir, Session) {
    let (directory, mut s) = restored_with(config, ProjectState::default());
    let scanned = vec![
        loaded(entry("run-c", 3), &[Status::Pass]),
        loaded(entry("run-b", 2), &[Status::Fail]),
        loaded(entry("run-a", 1), &[Status::Fail]),
        entry("run-0", 0),
    ];
    ev(&mut s, CoreEvent::HistoryScanned(Ok(scanned)));
    (directory, s)
}

#[test]
fn merging_opens_a_rebot_review_that_starts_like_a_run() {
    let config = Config {
        robot: "/x/bin/robot".into(),
        history_keep: 1,
        ..Config::default()
    };
    let (_directory, mut s) = merge_session(config);
    let merge = |ids: &[&str]| Command::MergeRuns {
        ids: ids.iter().map(|id| (*id).into()).collect(),
    };
    assert_eq!(
        cmd(&mut s, merge(&["run-c"])),
        ["Notify(MergeNeedsTwoRuns)"]
    );
    assert_eq!(
        cmd(&mut s, merge(&["run-c", "run-c", "run-x"])),
        ["Notify(MergeNeedsTwoRuns)"]
    );
    assert!(s.review().is_none());
    assert_eq!(
        cmd(&mut s, merge(&["run-c", "run-a"])),
        ["Notify(Review { tests: 0 })"]
    );
    let review = s.review().unwrap();
    assert_eq!(review.target.as_ref().unwrap().label, "merge of 2 runs");
    assert!(review.target.as_ref().unwrap().ids.is_empty());
    let plan = review.plan.as_ref().unwrap();
    assert_eq!(
        plan.kind,
        PlanKind::Merge {
            sources: vec!["run-a".into(), "run-c".into()]
        },
        "oldest first, whatever the marking order"
    );
    assert_eq!(plan.program, "/x/bin/rebot");
    assert_eq!(plan.output_dir.parent(), Some(history_dir(&s).as_path()));
    assert!(
        plan.output_dir
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("run-")
    );
    // The scope of a merge review is fixed.
    let scope = s.scope();
    cmd(&mut s, Command::CycleScope { forward: true });
    assert_eq!(s.scope(), scope);
    // ConfirmRun starts it through the run path. It does not count against
    // `history.keep` (1), and its sources are spared: run-b and run-0 are
    // eligible, so only the oldest of them, run-0, goes.
    assert_eq!(
        kinds(&s.apply(Command::ConfirmRun, Instant::now())),
        [
            "RunStarted",
            "Notify(Launching)",
            "DeleteRuns(run-0, prune=true)",
            "Start(Merge { sources: [\"run-a\", \"run-c\"] })"
        ]
    );
    assert!(s.viewing_active());
    assert_eq!(
        cmd(&mut s, merge(&["run-c", "run-a"])),
        ["Notify(RunAlreadyActive)", "ShowOutput"]
    );
    // rebot's output: the union of its inputs, later runs winning.
    let effects = finish(&mut s, 0, run_results(&[Status::Pass]));
    let Some(Effect::RecordRun { meta, .. }) = effects
        .iter()
        .find(|effect| matches!(effect, Effect::RecordRun { .. }))
    else {
        panic!("{effects:?}")
    };
    assert_eq!(meta.merged_from, ["run-a", "run-c"]);
    assert_eq!(meta.scope, "merge of 2 runs");
    assert!(meta.planned.is_empty());
    let viewed = s.viewed().unwrap();
    assert_eq!(viewed.merged_from(), ["run-a", "run-c"]);
    assert_eq!(s.status_of(0), Some(Status::Pass));
    assert_eq!(s.progress(), (1, 0, 0, 1));

    // A run that cannot be read is not merged; a merge that cannot be planned
    // still opens its review, blocked.
    let (_directory, mut s) = merge_session(Config {
        robot: "/x/bin/pybot".into(),
        ..Config::default()
    });
    assert_eq!(
        cmd(&mut s, merge(&["run-a", "run-b"]))[0],
        "Notify(PlanFailed { error: \"Cannot find rebot for robot command \\\"/x/bin/pybot\\\". Select an environment or use --python to merge runs\" })"
    );
    assert!(s.review().unwrap().plan.is_err());
}

#[test]
fn a_rescan_keeps_runs_finished_but_not_yet_recorded() {
    let (_directory, mut s) = restored();
    ev(
        &mut s,
        CoreEvent::HistoryScanned(Ok(vec![entry("run-a", 1)])),
    );
    start_all(&mut s);
    finish(&mut s, 0, run_results(&[Status::Pass, Status::Pass]));
    let id = last_run_id(&s);
    // The scan sees the directory before its sidecar is written.
    let mut early = entry(&id, 5);
    early.meta = None;
    ev(
        &mut s,
        CoreEvent::HistoryScanned(Ok(vec![early, entry("run-a", 1)])),
    );
    let ids: Vec<_> = s.history().iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, [id.as_str(), "run-a"]);
    assert!(s.history()[0].meta.is_some(), "the session's entry stays");
    assert_eq!(s.viewed().unwrap().id, id);
    assert_eq!(s.status_of(1), Some(Status::Pass));
}

// ---- engine jobs ----

const OUTPUT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<robot generator="Robot 7.5.1" schemaversion="5">
<suite id="s1" name="Project">
<test id="s1-t1" name="One"><status status="PASS" start="2026-12-06T18:48:03.000001" elapsed="0.250"/></test>
<status status="PASS" start="2026-12-06T18:48:02.900000" elapsed="0.400"/>
</suite>
</robot>
"#;

async fn next(events: &mut tokio::sync::mpsc::Receiver<CoreEvent>) -> CoreEvent {
    tokio::time::timeout(Duration::from_secs(30), events.recv())
        .await
        .expect("timed out waiting for an engine event")
        .expect("the engine stopped")
}

#[tokio::test]
async fn engine_jobs_scan_load_record_pin_and_delete_runs() {
    let temp = tempfile::tempdir().unwrap();
    let results = temp.path().join("results");
    let run = results.join("run-20261206-184803-0001");
    fs::create_dir_all(&run).unwrap();
    fs::write(run.join("output.xml"), OUTPUT).unwrap();
    let (engine, mut events) = Engine::spawn();

    engine.execute(Effect::ScanHistory {
        dir: results.clone(),
    });
    let CoreEvent::HistoryScanned(Ok(entries)) = next(&mut events).await else {
        panic!("expected a scan")
    };
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, "run-20261206-184803-0001");
    assert!(entries[0].meta.is_none());

    engine.execute(Effect::LoadRun {
        id: "run-1".into(),
        output: run.join("output.xml"),
    });
    let CoreEvent::RunLoaded {
        id,
        results: Ok(loaded),
    } = next(&mut events).await
    else {
        panic!("expected loaded results")
    };
    assert_eq!(id, "run-1");
    assert_eq!(loaded.tests[0].elapsed, Some(Duration::from_millis(250)));
    assert_eq!(loaded.elapsed, Some(Duration::from_millis(400)));
    engine.execute(Effect::LoadRun {
        id: "run-x".into(),
        output: temp.path().join("missing.xml"),
    });
    let CoreEvent::RunLoaded {
        id,
        results: Err(error),
    } = next(&mut events).await
    else {
        panic!("expected a load error")
    };
    assert_eq!(id, "run-x");
    assert!(error.contains("missing.xml"), "{error}");

    let before = SystemTime::now();
    let meta = RunMeta {
        elapsed_ms: Some(60_000),
        verdict: "passed".into(),
        ..RunMeta::default()
    };
    engine.execute(Effect::RecordRun {
        dir: run.clone(),
        meta: Box::new(meta),
    });
    let CoreEvent::RunRecorded {
        id,
        result: Ok(recorded),
    } = next(&mut events).await
    else {
        panic!("expected a recorded run")
    };
    assert_eq!(id, "run-20261206-184803-0001");
    let meta = recorded.meta.clone().unwrap();
    let start = at(meta.start_unix_ms);
    assert!(start <= before - Duration::from_secs(59), "now − elapsed");
    assert!(start >= before - Duration::from_secs(120));
    assert!(
        meta.start.ends_with('Z') && meta.start.len() == 20,
        "{}",
        meta.start
    );
    assert_eq!(meta.format, 1);
    assert_eq!(recorded.started, Some(start));
    assert_eq!(read_meta(&run).unwrap(), Some(meta.clone()));
    engine.execute(Effect::RecordRun {
        dir: temp.path().join("gone/run-9"),
        meta: Box::default(),
    });
    let CoreEvent::RunRecorded { id, result: Err(_) } = next(&mut events).await else {
        panic!("expected a record error")
    };
    assert_eq!(id, "run-9");

    let pinned_meta = RunMeta {
        pinned: true,
        ..meta
    };
    engine.execute(Effect::UpdateRunMeta {
        dir: run.clone(),
        meta: Box::new(pinned_meta.clone()),
    });
    let CoreEvent::RunMetaUpdated { id, result } = next(&mut events).await else {
        panic!("expected an update")
    };
    assert_eq!(
        (id.as_str(), result),
        ("run-20261206-184803-0001", Ok(pinned_meta))
    );
    engine.execute(Effect::UpdateRunMeta {
        dir: results.join("run-gone"),
        meta: Box::default(),
    });
    let CoreEvent::RunMetaUpdated { result: Err(_), .. } = next(&mut events).await else {
        panic!("expected an update error")
    };

    // Only run directories are deleted; the others are reported.
    let notes = results.join("notes");
    fs::create_dir_all(&notes).unwrap();
    fs::write(notes.join("keep.txt"), "mine").unwrap();
    engine.execute(Effect::DeleteRuns {
        runs: vec![
            ("run-20261206-184803-0001".into(), run.clone()),
            ("notes".into(), notes.clone()),
            ("run-other".into(), notes.clone()),
        ],
        prune: true,
    });
    let CoreEvent::RunsDeleted { ids, errors, prune } = next(&mut events).await else {
        panic!("expected deletions")
    };
    assert_eq!(ids, ["run-20261206-184803-0001"]);
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(prune);
    assert!(!run.exists());
    assert!(notes.join("keep.txt").exists());
    engine.execute(Effect::ScanHistory {
        dir: results.clone(),
    });
    let CoreEvent::HistoryScanned(Ok(entries)) = next(&mut events).await else {
        panic!("expected a scan")
    };
    assert!(entries.is_empty());
    assert_eq!(engine.shutdown().await, Default::default());
}

#[tokio::test(flavor = "multi_thread")]
async fn history_round_trips_through_session_and_engine() {
    // ScanHistory → HistoryScanned → LoadRun → RunLoaded, then ViewRun.
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let results = root.join(".robotrun/results");
    for (name, status) in [
        ("run-20260101-000000-0001", "FAIL"),
        ("run-20260102-000000-0001", "PASS"),
    ] {
        let dir = results.join(name);
        fs::create_dir_all(&dir).unwrap();
        let xml = format!(
            r#"<robot><suite name="Project"><suite name="Suite"><test name="Test 0"><status status="{status}"/></test></suite></suite></robot>"#
        );
        fs::write(dir.join("output.xml"), xml).unwrap();
        let ms = if status == "FAIL" { 1_000 } else { 2_000 };
        write_meta(
            &dir,
            &RunMeta {
                start_unix_ms: ms,
                verdict: if status == "FAIL" { "failed" } else { "passed" }.into(),
                ..RunMeta::default()
            },
        )
        .unwrap();
    }
    let mut s = Session::new(project(&root), Config::default(), true);
    let (engine, mut events) = Engine::spawn();
    let mut pending = s.restore(Restore::default(), Instant::now());
    let mut seen = vec![];
    for _ in 0..2 {
        for effect in pending.drain(..) {
            if effect.is_engine() {
                engine.execute(effect);
            } else {
                seen.push(effect);
            }
        }
        let event = next(&mut events).await;
        pending = s.handle(event, Instant::now());
    }
    assert!(
        pending.is_empty() && seen.is_empty(),
        "{pending:?} {seen:?}"
    );
    assert_eq!(s.history().len(), 2);
    assert_eq!(s.viewed().unwrap().id, "run-20260102-000000-0001");
    assert_eq!(s.status_of(0), Some(Status::Pass));
    let view = Command::ViewRun {
        id: "run-20260101-000000-0001".into(),
    };
    for effect in s.apply(view, Instant::now()) {
        assert!(effect.is_engine() || matches!(effect, Effect::SaveState { .. }));
        engine.execute(effect);
    }
    let event = next(&mut events).await;
    assert!(s.handle(event, Instant::now()).is_empty());
    assert_eq!(s.status_of(0), Some(Status::Fail));
    assert_eq!(s.viewed_verdict(), Verdict::Failed);
    assert_eq!(engine.shutdown().await, Default::default());
}
