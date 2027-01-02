//! `Session` through its public API only: commands in, effects out, no Tokio,
//! no terminal. Tests keep the names of the `App` tests they port.
use robotrun_core::{
    config::Config,
    discovery::discover,
    environments::{ActiveEnvironment, EnvReason},
    execution::{
        ExecutionPlan, Scope,
        results::{RunResults, Status, TestResult},
    },
    filter::Filter,
    model::{Project, Suite, Test},
    session::{
        CancelPrompt, Command, CoreEvent, Effect, FilterField, Notice, Operator, Restore,
        ReviewBlocked, RunOutcome, RunPhase, Session, Verdict,
    },
    state::ProjectState,
    tree::NodeKind,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tempfile::TempDir;

/// An `Effect` compared by value; `Start` by its planned test ids.
#[derive(Debug, PartialEq)]
enum E {
    Start(Vec<String>),
    Cancel,
    Refresh(PathBuf, bool),
    Notify(Notice),
    Changed(String, Status),
    RunStarted,
    RunEnded,
    ShowOutput,
    Exit,
    /// ADR 0002 effects, by their `Debug` text.
    Other(String),
}
fn e(effects: Vec<Effect>) -> Vec<E> {
    effects
        .into_iter()
        .map(|effect| match effect {
            Effect::Start(plan) => E::Start(plan.test_ids),
            Effect::Cancel => E::Cancel,
            Effect::Refresh {
                root,
                respect_gitignore,
            } => E::Refresh(root, respect_gitignore),
            Effect::Notify(notice) => E::Notify(notice),
            Effect::StatusChanged { id, status } => E::Changed(id, status),
            Effect::RunStarted => E::RunStarted,
            Effect::RunEnded => E::RunEnded,
            Effect::ShowOutput => E::ShowOutput,
            Effect::Exit => E::Exit,
            effect => E::Other(format!("{effect:?}")),
        })
        .collect()
}
fn note(notice: Notice) -> Vec<E> {
    vec![E::Notify(notice)]
}
fn changed(id: &str, status: Status) -> E {
    E::Changed(id.into(), status)
}
fn cmd(s: &mut Session, command: Command) -> Vec<E> {
    e(s.apply(command, Instant::now()))
}
fn ev(s: &mut Session, event: CoreEvent) -> Vec<E> {
    e(s.handle(event, Instant::now()))
}

// ---- fixtures ----

/// Tests `id{i}` of `Project.Suite` in `sub/suite.robot` below `root`.
fn small_project(root: &Path, names: &[&str]) -> Project {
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
const NAMES: [&str; 3] = ["Test 0", "Test 1", "Test 2"];
/// Rows: sub/, Suite, Test 0..2. The root is an empty temporary directory,
/// so plans resolve a real working directory.
fn small() -> (TempDir, Session) {
    let directory = tempfile::tempdir().unwrap();
    let root = robotrun_core::dirs::canonicalize(directory.path()).unwrap();
    let session = Session::new(small_project(&root, &NAMES), Config::default(), true);
    (directory, session)
}
/// Rows: T01, three tests, T02, two tests.
fn families() -> Session {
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
    Session::new(project, Config::default(), true)
}
fn write_files(root: &Path, files: &[(&str, &str)]) {
    for (relative, text) in files {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}
/// A discovered on-disk project.
fn disk(files: &[(&str, &str)]) -> (TempDir, Session) {
    let directory = tempfile::tempdir().unwrap();
    write_files(directory.path(), files);
    let project = discover(directory.path(), true).unwrap();
    (directory, Session::new(project, Config::default(), true))
}
const THREE: &str =
    "*** Test Cases ***\nOne\n    No Operation\nTwo\n    No Operation\nThree\n    No Operation\n";

// ---- lookups ----

/// The key of any node (visible or not) with this label.
fn key_of(s: &Session, label: &str) -> String {
    let node = s.tree().nodes().iter().find(|n| n.label == label);
    node.unwrap_or_else(|| panic!("no node {label}"))
        .key
        .clone()
}
fn row(s: &Session, label: &str) -> Option<usize> {
    s.tree().row_of(&key_of(s, label))
}
fn row_key(s: &Session, row: usize) -> String {
    s.tree().row(row).unwrap().key.clone()
}
fn id_of(s: &Session, name: &str) -> String {
    let test = s.project().tests.iter().find(|t| t.name == name).unwrap();
    test.id.clone()
}
fn names(s: &Session, ids: &[String]) -> Vec<String> {
    let mut names: Vec<_> = ids
        .iter()
        .map(|id| {
            let test = s.project().tests.iter().find(|t| &t.id == id).unwrap();
            test.name.clone()
        })
        .collect();
    names.sort();
    names
}
fn review_plan(s: &Session) -> &ExecutionPlan {
    let review = s.review().expect("an open review");
    review.plan.as_ref().expect("a runnable review")
}
fn review_names(s: &Session) -> Vec<String> {
    names(s, &review_plan(s).test_ids)
}
fn started_plan(effects: Vec<Effect>) -> ExecutionPlan {
    effects
        .into_iter()
        .find_map(|effect| match effect {
            Effect::Start(plan) => Some(*plan),
            _ => None,
        })
        .expect("a started run")
}
fn ids(list: &[&str]) -> HashSet<String> {
    list.iter().map(|id| (*id).to_owned()).collect()
}

// ---- runs ----

/// Review a run of every test of the node with `label` and start it at `now`.
fn start_node_at(s: &mut Session, label: &str, now: Instant) -> Vec<E> {
    let key = key_of(s, label);
    let review = e(s.apply(Command::ReviewNode { key }, now));
    assert!(
        matches!(review.as_slice(), [E::Notify(Notice::Review { .. })]),
        "{review:?}"
    );
    e(s.apply(Command::ConfirmRun, now))
}
fn start_node(s: &mut Session, label: &str) -> Vec<E> {
    start_node_at(s, label, Instant::now())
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
fn results(tests: Vec<TestResult>) -> Result<RunResults, String> {
    Ok(RunResults {
        tests,
        ..Default::default()
    })
}
fn finish(s: &mut Session, results: Result<RunResults, String>) -> Vec<E> {
    ev(
        s,
        CoreEvent::Finished {
            code: Some(0),
            cancelled: false,
            elapsed: Duration::ZERO,
            results,
        },
    )
}
fn console(s: &mut Session, stderr: bool, lines: &[&str]) -> Vec<E> {
    let mut effects = vec![];
    for line in lines {
        let line = (*line).to_owned();
        effects.extend(ev(s, CoreEvent::Output { stderr, line }));
    }
    effects
}
const SUITE_HEADER: [&str; 3] = [
    "========================================",
    "Project.Suite :: docs",
    "========================================",
];
fn set_scope(s: &mut Session, scope: Scope) {
    for _ in 0..4 {
        if s.scope() == scope {
            return;
        }
        assert_eq!(cmd(s, Command::CycleScope { forward: true }), []);
    }
    panic!("scope {scope:?} not reachable");
}

// ---- ported App tests ----

#[test]
fn recursive_selection_has_no_duplicates_and_clears() {
    let (_directory, mut s) = small();
    assert_eq!(s.tree().nodes()[0].kind, NodeKind::Directory);
    let selection = |selected, selected_matching| {
        note(Notice::SelectionChanged {
            selected,
            selected_matching,
        })
    };
    let key = row_key(&s, 0);
    assert_eq!(
        cmd(&mut s, Command::ToggleSelection { key }),
        selection(3, 3)
    );
    assert_eq!(s.selected().len(), 3);
    let key = row_key(&s, 1);
    assert_eq!(
        cmd(&mut s, Command::ToggleSelection { key }),
        selection(0, 0)
    );
    assert!(s.selected().is_empty());
    let key = row_key(&s, 2);
    assert_eq!(
        cmd(&mut s, Command::ToggleSelection { key }),
        selection(1, 1)
    );
    assert_eq!(s.selected().len(), 1);
    assert_eq!(s.selected_in(&s.tree().nodes()[0]), 1);
}

#[test]
fn minus_collapses_everything_onto_the_cursor_family_and_plus_restores() {
    let mut s = families();
    let cursor = 6; // the last test of T02
    let root = s.tree().root_row(cursor).unwrap();
    let key = row_key(&s, root);
    assert_eq!(
        cmd(&mut s, Command::CollapseAll),
        note(Notice::CollapsedAll)
    );
    assert_eq!(s.tree().visible().len(), 2);
    let cursor = s.tree().refocus(Some(&key), root);
    assert_eq!(s.tree().row(cursor).unwrap().label, "T02 Data");
    assert_eq!(cmd(&mut s, Command::ExpandAll), note(Notice::ExpandedAll));
    assert_eq!(s.tree().visible().len(), 7);
    let cursor = s.tree().refocus(Some(&key), cursor);
    assert_eq!(s.tree().row(cursor).unwrap().label, "T02 Data");
}

#[test]
fn collapse_navigation_and_search_preserve_selection() {
    let (_directory, mut s) = small();
    assert_eq!(cmd(&mut s, Command::SelectAllMatching), []);
    let key = row_key(&s, 0);
    let collapse = Command::SetExpanded {
        key: key.clone(),
        expanded: false,
    };
    assert_eq!(cmd(&mut s, collapse), []);
    assert_eq!(s.tree().visible().len(), 1);
    let expand = Command::SetExpanded {
        key,
        expanded: true,
    };
    assert_eq!(cmd(&mut s, expand), []);
    assert_eq!(s.tree().visible().len(), 5);
    // `/` edits the search live, without a filter edit.
    let search = Command::SetFilterField {
        field: FilterField::Search,
        value: "q".into(),
    };
    assert_eq!(cmd(&mut s, search), []);
    assert_eq!(s.filter().search, "q");
    assert!(!s.editing_filter());
    assert_eq!(s.selected().len(), 3);
}

#[test]
fn filter_popup_previews_then_applies_or_restores_the_workspace() {
    let (_directory, mut s) = small();
    cmd(&mut s, Command::SelectAllMatching);
    let search = |value: &str| Command::SetFilterField {
        field: FilterField::Search,
        value: value.into(),
    };
    assert_eq!(cmd(&mut s, Command::BeginFilterEdit), []);
    assert!(s.editing_filter());
    cmd(&mut s, search("0"));
    assert_eq!(s.matching().len(), 1);
    assert_eq!(s.tree().visible().len(), 3);
    assert_eq!(
        cmd(&mut s, Command::CancelFilterEdit),
        note(Notice::FiltersCancelled)
    );
    assert!(!s.editing_filter());
    assert_eq!(s.filter().search, "");
    assert_eq!(s.matching().len(), 3);
    assert_eq!(s.tree().visible().len(), 5);
    assert_eq!(s.selected().len(), 3);
    cmd(&mut s, Command::BeginFilterEdit);
    cmd(&mut s, search("0"));
    assert_eq!(
        cmd(&mut s, Command::ApplyFilterEdit),
        note(Notice::FiltersApplied {
            matching: 1,
            selected_matching: 1
        })
    );
    assert!(!s.editing_filter());
    assert_eq!(s.matching().len(), 1);
    assert_eq!(s.selected().len(), 3);
}

#[test]
fn invalid_popup_draft_cannot_apply_and_shortcuts_remain_text() {
    let (_directory, mut s) = small();
    cmd(&mut s, Command::BeginFilterEdit);
    let expression = Command::SetFilterField {
        field: FilterField::Expression,
        value: "smoke AND".into(),
    };
    cmd(&mut s, expression);
    assert!(s.filter_error().is_some());
    assert_eq!(
        cmd(&mut s, Command::ApplyFilterEdit),
        note(Notice::FilterInvalidForApply)
    );
    assert!(s.editing_filter(), "an invalid draft stays in the editor");
    cmd(&mut s, Command::CancelFilterEdit);
    assert!(!s.editing_filter());
    assert!(s.filter().expression.is_empty());
    assert!(s.filter_error().is_none());
    cmd(&mut s, Command::BeginFilterEdit);
    let search = Command::SetFilterField {
        field: FilterField::Search,
        value: "q134rf".into(),
    };
    cmd(&mut s, search);
    assert!(s.editing_filter());
    assert_eq!(s.filter().search, "q134rf");
    assert_eq!(
        cmd(&mut s, Command::ApplyFilterEdit),
        note(Notice::FiltersApplied {
            matching: 0,
            selected_matching: 0
        })
    );
    assert!(!s.editing_filter());
}

#[test]
fn starting_an_execution_opens_output_in_the_same_workspace() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("suite.robot");
    std::fs::write(&path, "*** Test Cases ***\nExample\n    No Operation\n").unwrap();
    let project = discover(&path, true).unwrap();
    let mut s = Session::new(project, Config::default(), true);
    let id = s.project().tests[0].id.clone();
    cmd(&mut s, Command::SelectAllMatching);
    assert_eq!(
        cmd(&mut s, Command::ReviewSelection),
        note(Notice::Review { tests: 1 })
    );
    let generation = s.tree().generation();
    assert_eq!(
        cmd(&mut s, Command::ConfirmRun),
        [
            E::RunStarted,
            E::Notify(Notice::Launching),
            E::Start(vec![id])
        ]
    );
    assert!(s.run().active());
    assert!(s.review().is_none());
    assert_eq!(s.tree().generation(), generation, "the tree is untouched");
    assert_eq!(s.selected().len(), 1);
}

#[test]
fn run_this_targets_the_cursor_without_changing_the_selection() {
    let (_directory, mut s) = disk(&[(
        "suite.robot",
        "*** Test Cases ***\nFirst\n    No Operation\nSecond\n    No Operation\n",
    )]);
    cmd(&mut s, Command::SelectAllMatching);
    let key = key_of(&s, "Second");
    assert_eq!(
        cmd(&mut s, Command::ReviewNode { key: key.clone() }),
        note(Notice::Review { tests: 1 })
    );
    let target = s.review().unwrap().target.as_ref().unwrap();
    assert_eq!(target.label, "Second");
    assert_eq!(target.ids, HashSet::from([key]));
    assert_eq!(review_plan(&s).test_ids.len(), 1);
    // The target's scope is fixed; cycling cannot widen it to the selection.
    assert_eq!(cmd(&mut s, Command::CycleScope { forward: true }), []);
    assert_eq!(review_plan(&s).test_ids.len(), 1);
    assert_eq!(s.scope(), Scope::SelectedMatching);
    assert_eq!(s.selected().len(), 2, "selection is untouched");
    assert_eq!(cmd(&mut s, Command::CloseReview), []);
    assert!(s.review().is_none());
    cmd(&mut s, Command::ReviewSelection);
    assert!(s.review().unwrap().target.is_none());
    assert_eq!(review_plan(&s).test_ids.len(), 2);
}

#[test]
fn results_rerun_the_highlighted_test_and_failures_keep_the_selection() {
    let (_directory, mut s) = disk(&[(
        "suite.robot",
        "*** Test Cases ***\nFirst\n    No Operation\nSecond\n    Fail    no\n",
    )]);
    let suite = s.project().tests[0].suite_name.clone();
    let label = s.project().suites[0].name.clone();
    start_node(&mut s, &label);
    finish(
        &mut s,
        results(vec![
            result(&format!("{suite}.First"), Status::Pass),
            result(&format!("{suite}.Second"), Status::Fail),
        ]),
    );
    assert_eq!(s.result_test_id(1), Some(id_of(&s, "Second").as_str()));
    assert_eq!(
        cmd(&mut s, Command::ReviewResult { index: 1 }),
        note(Notice::Review { tests: 1 })
    );
    let target = s.review().unwrap().target.as_ref().unwrap();
    assert_eq!(target.label, "Second");
    assert_eq!(review_names(&s), ["Second"]);
    cmd(&mut s, Command::CloseReview);
    assert_eq!(
        cmd(&mut s, Command::ReviewFailed),
        note(Notice::Review { tests: 1 })
    );
    let target = s.review().unwrap().target.as_ref().unwrap();
    assert_eq!(target.label, "1 failed test");
    assert!(
        s.selected().is_empty(),
        "rerunning failures keeps the selection"
    );
}

#[test]
fn console_progress_marks_live_status_and_running_test_then_flashes() {
    let (_directory, mut s) = small();
    start_node(&mut s, "sub/");
    let rule = "-".repeat(40);
    let effects = console(
        &mut s,
        false,
        &[
            SUITE_HEADER[0],
            SUITE_HEADER[1],
            SUITE_HEADER[2],
            "Test 0 :: something                 | PASS |",
            &rule,
        ],
    );
    assert_eq!(effects, [changed("id0", Status::Pass)], "flashes id0");
    assert_eq!(s.run().live.get("id0"), Some(&Status::Pass));
    assert_eq!(s.status_of(0), Some(Status::Pass));
    assert_eq!(s.running_test(), Some(1));
    // Final XML results replace provisional statuses.
    let effects = ev(
        &mut s,
        CoreEvent::Finished {
            code: Some(1),
            cancelled: false,
            elapsed: Duration::from_secs(1),
            results: Ok(RunResults {
                tests: vec![TestResult {
                    message: "late failure".into(),
                    ..result("Project.Suite.Test 0", Status::Fail)
                }],
                ..Default::default()
            }),
        },
    );
    assert_eq!(
        effects,
        [
            changed("id0", Status::Fail),
            E::RunEnded,
            E::Notify(Notice::RunFinished(RunOutcome::Failures))
        ]
    );
    assert!(s.run().live.is_empty());
    assert_eq!(s.status_of(0), Some(Status::Fail));
    assert_eq!(s.running_test(), None);
}

#[test]
fn the_progress_bar_keeps_a_failure_where_it_happened() {
    use Status::{Fail as F, Pass as P, Skip as S};
    let (_directory, mut s) = small();
    start_node(&mut s, "sub/");
    assert_eq!(s.progress_cells(6), []);
    let line = |test: &str, status: &str| format!("{test} | {status} |");
    console(&mut s, false, &SUITE_HEADER);
    console(&mut s, false, &[&line("Test 0", "PASS")]);
    console(&mut s, false, &[&line("Test 1", "FAIL")]);
    assert_eq!(s.progress_cells(6), [P, P, F, F]);
    // Three tests in two cells: the failure shows, and the bar is not full.
    assert_eq!(s.progress_cells(2), [P]);
    console(&mut s, false, &[&line("Test 2", "PASS")]);
    assert_eq!(s.progress_cells(6), [P, P, F, F, P, P]);
    assert_eq!(s.progress_cells(2), [P, F]);
    assert_eq!(s.progress_cells(0), []);
    // As in output.xml once the run ended.
    let tests = [("Test 0", S), ("Test 1", F), ("Test 2", P)];
    ev(
        &mut s,
        CoreEvent::Finished {
            code: Some(1),
            cancelled: false,
            elapsed: Duration::from_secs(1),
            results: Ok(RunResults {
                tests: (tests.iter())
                    .map(|(name, status)| result(&format!("Project.Suite.{name}"), *status))
                    .collect(),
                ..Default::default()
            }),
        },
    );
    assert_eq!(s.progress_cells(3), [S, F, P]);
}

#[test]
fn result_association_requires_a_unique_source_identity() {
    let directory = tempfile::tempdir().unwrap();
    let root = robotrun_core::dirs::canonicalize(directory.path()).unwrap();
    let mut project = small_project(&root, &["Test 0", "Test 0", "Test 2"]);
    let other = root.join("other/suite.robot");
    project.tests[1].path = other.clone();
    let mut s = Session::new(project, Config::default(), true);
    // Only `Test 2` has a unique Robot selector, so it is the one that runs.
    start_node(&mut s, "Test 2");
    finish(
        &mut s,
        results(vec![result("Project.Suite.Test 0", Status::Fail)]),
    );
    assert!(
        s.run().result_by_id.is_empty(),
        "ambiguous results cannot mark or rerun a source test"
    );
    assert_eq!(s.result_test_id(0), None);
    start_node(&mut s, "Test 2");
    finish(
        &mut s,
        results(vec![TestResult {
            source: Some(other),
            ..result("Project.Suite.Test 0", Status::Fail)
        }]),
    );
    assert_eq!(s.run().result_by_id.get("id1"), Some(&0));
    assert!(!s.run().result_by_id.contains_key("id0"));
    assert_eq!(s.result_test_id(0), Some("id1"));
}

#[test]
fn output_is_bounded_and_cancel_requires_confirmation() {
    let (_directory, mut s) = small();
    for _ in 0..5100 {
        ev(
            &mut s,
            CoreEvent::Output {
                stderr: false,
                line: "line".into(),
            },
        );
    }
    assert_eq!(s.run().logs.len(), 5000);
    start_node(&mut s, "sub/");
    assert_eq!(cmd(&mut s, Command::Quit), []);
    assert_eq!(s.cancel_prompt(), Some(CancelPrompt { quit: true }));
    assert_eq!(
        cmd(&mut s, Command::ConfirmCancel),
        [E::Notify(Notice::Cancelling { quit: true }), E::Cancel]
    );
}

// ---- ported characterization tests ----

#[test]
fn characterize_refresh_keeps_existing_selection_and_expansion_and_reassociates_results() {
    let (directory, mut s) = disk(&[
        (
            "a/one.robot",
            "*** Test Cases ***\nFirst\n    No Operation\nSecond\n    No Operation\n",
        ),
        (
            "b/two.robot",
            "*** Test Cases ***\nThird\n    No Operation\n",
        ),
    ]);
    cmd(&mut s, Command::SelectAllMatching);
    assert_eq!(s.selected().len(), 3);
    let collapse = Command::SetExpanded {
        key: key_of(&s, "b/"),
        expanded: false,
    };
    cmd(&mut s, collapse);
    assert!(row(&s, "Third").is_none(), "b/ is collapsed");
    let expanded = s.tree().expanded().clone();
    let first = id_of(&s, "First");
    let old_third = id_of(&s, "Third");
    let prefix = |s: &Session, name: &str| {
        let test = s.project().tests.iter().find(|t| t.name == name).unwrap();
        format!("{}.{}", test.suite_name, test.name)
    };
    let run_results = vec![
        result(&prefix(&s, "First"), Status::Fail),
        result(&prefix(&s, "Second"), Status::Pass),
        result(&prefix(&s, "Third"), Status::Pass),
        // A test that only exists after the refresh.
        result(
            &prefix(&s, "First").replace(".A.One.First", ".C.Three.Fourth"),
            Status::Skip,
        ),
    ];
    cmd(&mut s, Command::ReviewSelection);
    cmd(&mut s, Command::ConfirmRun);
    finish(&mut s, results(run_results));
    assert_eq!(s.run().result_by_id.len(), 3);
    assert_eq!(
        cmd(&mut s, Command::Refresh),
        [
            E::Notify(Notice::Refreshing),
            E::Refresh(s.project().root.clone(), true)
        ]
    );
    assert!(s.refreshing());
    // Remove Second, shift Third down a line (ids are line independent) and add c/.
    write_files(
        directory.path(),
        &[
            (
                "a/one.robot",
                "*** Test Cases ***\nFirst\n    No Operation\n",
            ),
            (
                "b/two.robot",
                "\n*** Test Cases ***\nThird\n    No Operation\n",
            ),
            (
                "c/three.robot",
                "*** Test Cases ***\nFourth\n    No Operation\n",
            ),
        ],
    );
    let project = discover(directory.path(), true).unwrap();
    let elapsed = project.discovery_elapsed;
    assert_eq!(
        ev(&mut s, CoreEvent::Refreshed(project)),
        note(Notice::Refreshed { tests: 3, elapsed })
    );
    let new_third = id_of(&s, "Third");
    assert_eq!(old_third, new_third, "ids do not embed the start line");
    assert_eq!(
        s.selected(),
        &HashSet::from([first.clone(), new_third.clone()]),
        "only ids that still exist stay selected"
    );
    assert_eq!(s.tree().expanded(), &expanded, "expansion is kept as-is");
    assert!(row(&s, "c/").is_some(), "the new directory is visible");
    assert!(!s.tree().expanded().contains(&key_of(&s, "c/")));
    assert!(
        row(&s, "Fourth").is_none(),
        "the new directory is collapsed"
    );
    assert!(row(&s, "Third").is_none(), "b/ stays collapsed");
    assert!(row(&s, "First").is_some());
    assert_eq!(s.run().results.len(), 4, "results are kept");
    let fourth = id_of(&s, "Fourth");
    assert_eq!(
        s.run().result_by_id,
        HashMap::from([(first, 0), (new_third, 2), (fourth.clone(), 3)]),
        "results re-associate against the new project"
    );
    assert_eq!(s.result_test_id(3), Some(fourth.as_str()));
    assert_eq!(s.result_test_id(1), None);
    assert!(!s.refreshing());
}

#[test]
fn characterize_refresh_key_is_blocked_while_refreshing_or_active() {
    let (_directory, mut s) = small();
    let refresh = |s: &Session| {
        vec![
            E::Notify(Notice::Refreshing),
            E::Refresh(s.project().root.clone(), true),
        ]
    };
    let expected = refresh(&s);
    assert_eq!(cmd(&mut s, Command::Refresh), expected);
    assert!(s.refreshing());
    assert_eq!(cmd(&mut s, Command::Refresh), [], "no second refresh");
    assert!(s.refreshing());
    assert_eq!(
        ev(
            &mut s,
            CoreEvent::RefreshFailed {
                error: "gone".into()
            }
        ),
        note(Notice::RefreshFailed {
            error: "gone".into()
        })
    );
    assert!(!s.refreshing());
    start_node(&mut s, "sub/");
    assert_eq!(
        cmd(&mut s, Command::Refresh),
        [],
        "not while a run is active"
    );
    assert!(!s.refreshing());
    finish(&mut s, results(vec![]));
    assert_eq!(cmd(&mut s, Command::Refresh), expected);
}

#[test]
fn characterize_finish_stores_the_outcome_and_chooses_one_of_four_notices() {
    let fail = || result("Project.Suite.Test 0", Status::Fail);
    let pass = || result("Project.Suite.Test 1", Status::Pass);
    type Case = (bool, Result<RunResults, String>, RunOutcome, Vec<E>);
    let cases: [Case; 5] = [
        (
            true,
            results(vec![pass()]),
            RunOutcome::Cancelled,
            vec![changed("id1", Status::Pass)],
        ),
        (true, Err("broken".into()), RunOutcome::Cancelled, vec![]),
        (
            false,
            Err("broken".into()),
            RunOutcome::ReconciliationFailed,
            vec![],
        ),
        (
            false,
            results(vec![pass(), fail()]),
            RunOutcome::Failures,
            vec![changed("id1", Status::Pass), changed("id0", Status::Fail)],
        ),
        (
            false,
            results(vec![pass()]),
            RunOutcome::Passed,
            vec![changed("id1", Status::Pass)],
        ),
    ];
    for (cancelled, outcome, verdict, mut expected) in cases {
        let (_directory, mut s) = small();
        let error = outcome.as_ref().err().cloned();
        let count = outcome.as_ref().map(|r| r.tests.len()).unwrap_or_default();
        start_node(&mut s, "sub/");
        console(&mut s, false, &SUITE_HEADER);
        console(&mut s, false, &["Test 2                     | PASS |"]);
        assert_eq!(s.run().live.len(), 1);
        cmd(&mut s, Command::RequestCancel);
        assert!(s.cancel_prompt().is_some());
        let effects = ev(
            &mut s,
            CoreEvent::Finished {
                code: Some(3),
                cancelled,
                elapsed: Duration::from_millis(1500),
                results: outcome,
            },
        );
        expected.extend([E::RunEnded, E::Notify(Notice::RunFinished(verdict))]);
        assert_eq!(effects, expected);
        assert!(!s.run().active());
        assert_eq!(s.run().phase, RunPhase::Idle);
        assert!(s.cancel_prompt().is_none(), "an open stop prompt is closed");
        assert!(s.run().live.is_empty());
        assert_eq!(s.run().elapsed, Duration::from_millis(1500));
        assert_eq!(s.elapsed(Instant::now()), Duration::from_millis(1500));
        assert_eq!(s.run().exit_code, Some(3));
        assert_eq!(s.run().cancelled, cancelled);
        assert_eq!(s.run().result_error, error);
        if error.is_some() {
            assert!(s.run().results.is_empty(), "an error clears the results");
            assert!(s.run().result_by_id.is_empty());
        } else {
            assert_eq!(s.run().results.len(), count, "results are replaced");
        }
    }
    // Only the stop prompt is closed; a review stays open.
    let (_directory, mut s) = small();
    cmd(&mut s, Command::ReviewSelection);
    assert!(s.review().is_some());
    let effects = ev(
        &mut s,
        CoreEvent::Finished {
            code: None,
            cancelled: false,
            elapsed: Duration::ZERO,
            results: results(vec![]),
        },
    );
    assert!(s.review().is_some());
    assert_eq!(s.run().exit_code, None);
    assert_eq!(
        effects,
        [
            E::RunEnded,
            E::Notify(Notice::RunFinished(RunOutcome::Passed))
        ]
    );
}

#[test]
fn characterize_stop_dialog_and_quit_keys() {
    let (_directory, mut s) = small();
    // Not active: a cancel request does nothing, quit exits at once.
    assert_eq!(cmd(&mut s, Command::RequestCancel), []);
    assert!(s.cancel_prompt().is_none());
    assert_eq!(cmd(&mut s, Command::Quit), [E::Exit]);
    assert!(s.cancel_prompt().is_none());

    start_node(&mut s, "sub/");
    for _ in 0..2 {
        assert_eq!(cmd(&mut s, Command::RequestCancel), []);
        assert_eq!(s.cancel_prompt(), Some(CancelPrompt { quit: false }));
        assert_eq!(cmd(&mut s, Command::DismissCancel), []);
        assert!(s.cancel_prompt().is_none());
        assert!(s.run().active());
    }
    assert_eq!(cmd(&mut s, Command::Quit), []);
    assert_eq!(s.cancel_prompt(), Some(CancelPrompt { quit: true }));
    assert_eq!(
        cmd(&mut s, Command::ConfirmCancel),
        [E::Notify(Notice::Cancelling { quit: true }), E::Cancel]
    );
    assert!(s.run().quit_after_cancel);
    // A later plain cancel replaces the quit request.
    cmd(&mut s, Command::RequestCancel);
    assert_eq!(
        cmd(&mut s, Command::ConfirmCancel),
        [E::Notify(Notice::Cancelling { quit: false }), E::Cancel]
    );
    assert!(s.cancel_prompt().is_none());
    assert!(!s.run().quit_after_cancel);
    assert!(s.run().active(), "the run stays active until it finishes");
    assert_eq!(cmd(&mut s, Command::ConfirmCancel), [], "no prompt");
    cmd(&mut s, Command::Quit);
    assert_eq!(
        cmd(&mut s, Command::ConfirmCancel),
        [E::Notify(Notice::Cancelling { quit: true }), E::Cancel]
    );
    assert!(s.run().quit_after_cancel);
}

#[test]
fn characterize_review_reports_filter_and_plan_errors_but_still_opens() {
    let (_directory, mut s) = small();
    let expression = Command::SetFilterField {
        field: FilterField::Expression,
        value: "smoke AND".into(),
    };
    cmd(&mut s, expression);
    let error = s.filter_error().unwrap().to_owned();
    assert_eq!(
        cmd(&mut s, Command::ReviewSelection),
        note(Notice::FilterInvalidForRun {
            error: error.clone()
        })
    );
    let review = s.review().expect("the review opens");
    assert!(review.target.is_none());
    assert_eq!(
        review.plan.as_ref().unwrap_err(),
        &ReviewBlocked::InvalidFilter(error)
    );
    assert_eq!(cmd(&mut s, Command::ConfirmRun), [], "nothing to start");
    assert!(s.review().is_some());
    assert_eq!(cmd(&mut s, Command::CloseReview), []);
    assert!(s.review().is_none());

    let (_directory, mut s) = small();
    assert_eq!(s.scope(), Scope::SelectedMatching);
    let error = "Execution scope contains zero tests. No process was started".to_owned();
    assert_eq!(
        cmd(&mut s, Command::ReviewSelection),
        note(Notice::PlanFailed {
            error: error.clone()
        })
    );
    let review = s.review().expect("the review opens");
    assert_eq!(
        review.plan.as_ref().unwrap_err(),
        &ReviewBlocked::Plan(error)
    );
    cmd(&mut s, Command::CloseReview);
    assert!(s.review().is_none());
}

#[test]
fn characterize_review_scope_cycles_and_updates_the_preview() {
    let (_directory, mut s) = disk(&[("suite.robot", THREE)]);
    for name in ["One", "Two"] {
        let key = key_of(&s, name);
        cmd(&mut s, Command::ToggleSelection { key });
    }
    let search = Command::SetFilterField {
        field: FilterField::Search,
        value: "t".into(),
    };
    cmd(&mut s, search);
    assert_eq!(
        cmd(&mut s, Command::ReviewSelection),
        note(Notice::Review { tests: 1 })
    );
    assert_eq!(s.scope(), Scope::SelectedMatching);
    assert_eq!(review_names(&s), ["Two"]);
    let cycles = [
        (true, Scope::Selected, &["One", "Two"][..]),
        (true, Scope::Matching, &["Three", "Two"][..]),
        (true, Scope::Project, &["One", "Three", "Two"][..]),
        (true, Scope::SelectedMatching, &["Two"][..]),
        (false, Scope::Project, &["One", "Three", "Two"][..]),
        (false, Scope::Matching, &["Three", "Two"][..]),
    ];
    for (forward, scope, expected) in cycles {
        assert_eq!(
            cmd(&mut s, Command::CycleScope { forward }),
            note(Notice::Review {
                tests: expected.len()
            }),
            "{scope:?}"
        );
        assert_eq!(s.scope(), scope);
        assert_eq!(review_names(&s), expected, "{scope:?}");
        assert!(s.review().unwrap().target.is_none());
    }
    // The scope chosen in the review stays after the review closes.
    cmd(&mut s, Command::CloseReview);
    assert_eq!(s.scope(), Scope::Matching);
    assert!(s.review().is_none());
}

#[test]
fn characterize_review_while_active_and_start_clears_review_state() {
    let (_directory, mut s) = disk(&[("suite.robot", THREE)]);
    let suite = s.project().suites[0].name.clone();
    start_node(&mut s, &suite);
    assert_eq!(
        cmd(&mut s, Command::ReviewSelection),
        [E::Notify(Notice::RunAlreadyActive), E::ShowOutput]
    );
    assert!(s.review().is_none());
    finish(&mut s, results(vec![]));
    let two = key_of(&s, "Two");
    cmd(&mut s, Command::ReviewNode { key: two.clone() });
    assert!(s.review().unwrap().target.is_some());
    assert_eq!(
        cmd(&mut s, Command::ConfirmRun),
        [
            E::RunStarted,
            E::Notify(Notice::Launching),
            E::Start(vec![two])
        ]
    );
    let plan = s.run().last_plan.as_ref().unwrap();
    assert_eq!(plan.scope, Scope::Selected, "a target runs as a selection");
    assert!(s.review().is_none());
    assert!(s.run().active(), "the session is active once confirmed");
    assert_eq!(s.run().phase, RunPhase::Launching);
    assert!(s.selected().is_empty());
}

#[test]
fn characterize_rerun_from_the_output_pane_uses_a_fresh_copy_of_the_last_plan() {
    let (_directory, mut s) = disk(&[("suite.robot", THREE)]);
    assert_eq!(
        cmd(&mut s, Command::ReviewLastRun),
        note(Notice::NoPreviousRun)
    );
    assert!(s.review().is_none());
    cmd(&mut s, Command::SelectAllMatching);
    cmd(&mut s, Command::ReviewSelection);
    let last = started_plan(s.apply(Command::ConfirmRun, Instant::now()));
    assert_eq!(
        cmd(&mut s, Command::ReviewLastRun),
        note(Notice::RunAlreadyActive),
        "no output directive: the output is already shown"
    );
    assert!(s.review().is_none());
    finish(&mut s, results(vec![]));
    set_scope(&mut s, Scope::Project);
    assert_eq!(
        cmd(&mut s, Command::ReviewLastRun),
        [],
        "the rerun review keeps the notice"
    );
    let review = s.review().unwrap();
    assert!(review.target.is_none());
    let preview = review_plan(&s);
    assert_ne!(preview.output_dir, last.output_dir);
    assert_eq!(preview.output_dir.parent(), last.output_dir.parent());
    assert_eq!(preview.test_ids, last.test_ids);
    assert_eq!(s.scope(), last.scope);
    assert_eq!(s.scope(), Scope::SelectedMatching);
    let next = started_plan(s.apply(Command::ConfirmRun, Instant::now()));
    assert_eq!(next.test_ids, last.test_ids);
}

#[test]
fn characterize_rerun_failed_and_run_this_guards() {
    let (_directory, mut s) = small();
    assert_eq!(
        cmd(&mut s, Command::ReviewFailed),
        note(Notice::NoFailuresToRerun)
    );
    // One failure is associated, another is not: nothing reruns.
    let failures = || {
        results(vec![
            result("Project.Suite.Test 0", Status::Fail),
            result("Project.Suite.Missing", Status::Fail),
        ])
    };
    start_node(&mut s, "sub/");
    finish(&mut s, failures());
    assert_eq!(s.run().result_by_id.len(), 1);
    assert_eq!(
        cmd(&mut s, Command::ReviewFailed),
        note(Notice::NoFailuresToRerun)
    );
    assert!(s.review().is_none());
    start_node(&mut s, "sub/");
    assert_eq!(
        cmd(&mut s, Command::ReviewFailed),
        note(Notice::WaitForActiveRun)
    );
    let key = key_of(&s, "Test 0");
    assert_eq!(
        cmd(&mut s, Command::ReviewNode { key }),
        note(Notice::WaitForActiveRun)
    );
    // A run clears the results, so there is no result to rerun.
    assert_eq!(
        cmd(&mut s, Command::ReviewResult { index: 1 }),
        note(Notice::NoResultToRerun)
    );
    assert!(s.review().is_none());
    finish(&mut s, failures());
    // An unassociated or missing result cannot rerun.
    assert_eq!(
        cmd(&mut s, Command::ReviewResult { index: 1 }),
        note(Notice::ResultNotAssociated {
            label: "Missing".into()
        })
    );
    start_node(&mut s, "sub/");
    finish(&mut s, results(vec![]));
    assert_eq!(
        cmd(&mut s, Command::ReviewResult { index: 0 }),
        note(Notice::NoResultToRerun)
    );
    assert!(s.review().is_none());
}

#[test]
fn characterize_run_this_targets_every_test_of_the_node_regardless_of_filters() {
    let (_directory, mut s) = disk(&[("suite.robot", THREE)]);
    let search = |value: &str| Command::SetFilterField {
        field: FilterField::Search,
        value: value.into(),
    };
    cmd(&mut s, search("t"));
    assert_eq!(s.matching().len(), 2);
    let suite = s.project().suites[0].name.clone();
    let key = key_of(&s, &suite);
    assert_eq!(
        cmd(&mut s, Command::ReviewNode { key }),
        note(Notice::Review { tests: 3 })
    );
    let target = s.review().unwrap().target.as_ref().unwrap();
    assert_eq!(target.label, suite);
    assert_eq!(target.ids.len(), 3, "hidden tests of the node are included");
    assert_eq!(review_names(&s), ["One", "Three", "Two"]);
    cmd(&mut s, Command::CloseReview);
    // A filter that hides every row leaves the front-end no node to review.
    cmd(&mut s, search("nothing matches"));
    assert!(s.tree().visible().is_empty());
    assert!(s.tree().row(0).is_none());
    // Directory labels drop their trailing slash.
    let (_directory, mut s) = small();
    let key = row_key(&s, 0);
    cmd(&mut s, Command::ReviewNode { key });
    let target = s.review().unwrap().target.as_ref().unwrap();
    assert_eq!(target.label, "sub");
    assert_eq!(target.ids.len(), 3);
}

#[test]
fn characterize_filter_view_builds_tag_expressions() {
    let (_directory, mut s) = small();
    cmd(&mut s, Command::BeginFilterEdit);
    let tag = |s: &mut Session, tag: &str| {
        let effects = cmd(s, Command::AddTag { tag: tag.into() });
        assert_eq!(effects, []);
    };
    let op = |s: &mut Session, operator| {
        cmd(s, Command::AppendOperator(operator));
    };
    let back = |s: &mut Session| {
        cmd(s, Command::RemoveLastTerm);
    };
    let set = |s: &mut Session, value: &str| {
        let field = FilterField::Expression;
        let value = value.into();
        cmd(s, Command::SetFilterField { field, value });
    };
    let expression = |s: &Session| s.filter().expression.clone();
    tag(&mut s, "a\"b\\c");
    assert_eq!(expression(&s), r#""a\"b\\c""#);
    op(&mut s, Operator::And);
    assert_eq!(expression(&s), r#""a\"b\\c" AND"#);
    tag(&mut s, "regression");
    assert_eq!(expression(&s), r#""a\"b\\c" AND "regression""#);
    op(&mut s, Operator::Or);
    op(&mut s, Operator::Not);
    tag(&mut s, "smoke");
    let built = r#""a\"b\\c" AND "regression" OR NOT "smoke""#;
    assert_eq!(expression(&s), built);
    assert!(s.filter_error().is_none());
    tag(&mut s, "smoke");
    assert_eq!(expression(&s), format!(r#"{built} AND "smoke""#));
    back(&mut s);
    assert_eq!(expression(&s), format!("{built} AND"));
    back(&mut s);
    assert_eq!(expression(&s), built);
    back(&mut s);
    back(&mut s);
    assert_eq!(expression(&s), r#""a\"b\\c" AND "regression" OR"#);
    assert!(s.filter_error().is_some());
    op(&mut s, Operator::Open);
    tag(&mut s, "smoke");
    op(&mut s, Operator::Close);
    assert_eq!(
        expression(&s),
        r#""a\"b\\c" AND "regression" OR ( "smoke" )"#
    );
    assert!(s.filter_error().is_none());

    // Operators on an empty expression have no leading space.
    set(&mut s, "");
    op(&mut s, Operator::Open);
    assert_eq!(expression(&s), "(");
    tag(&mut s, "smoke");
    assert_eq!(expression(&s), r#"( "smoke""#);
    // RemoveLastTerm drops the last space-separated word, even inside quotes.
    tag(&mut s, "two words");
    assert_eq!(expression(&s), r#"( "smoke" AND "two words""#);
    back(&mut s);
    assert_eq!(expression(&s), r#"( "smoke" AND "two"#);
    assert!(s.filter_error().is_some());
    back(&mut s);
    back(&mut s);
    back(&mut s);
    assert_eq!(expression(&s), "(");
    back(&mut s);
    assert_eq!(expression(&s), "");
    back(&mut s);
    assert_eq!(expression(&s), "");

    // The operator check is a case-sensitive suffix test on the raw text.
    set(&mut s, "BRAND");
    tag(&mut s, "smoke");
    assert_eq!(expression(&s), r#"BRAND "smoke""#);
    assert!(s.filter_error().is_some());
    set(&mut s, "smoke and");
    tag(&mut s, "smoke");
    assert_eq!(expression(&s), r#"smoke and AND "smoke""#);
    assert!(s.filter_error().is_some());
    assert!(s.editing_filter());
}

#[test]
fn characterize_filter_view_fields_reset_and_clear() {
    let (_directory, mut s) = small();
    cmd(&mut s, Command::BeginFilterEdit);
    for (field, text) in [
        (FilterField::Search, "te"),
        (FilterField::Suite, "su"),
        (FilterField::Directory, "sub"),
        (FilterField::Expression, "x"),
    ] {
        // One command per keystroke, as the text fields send them.
        for end in 1..=text.len() {
            let value = text[..end].to_owned();
            assert_eq!(cmd(&mut s, Command::SetFilterField { field, value }), []);
        }
        assert!(s.editing_filter());
    }
    let fields = |s: &Session| {
        let f = s.filter();
        [
            f.search.clone(),
            f.suite.clone(),
            f.directory.clone(),
            f.expression.clone(),
        ]
    };
    assert_eq!(fields(&s), ["te", "su", "sub", "x"]);
    // Clearing one field leaves the others.
    let clear = Command::SetFilterField {
        field: FilterField::Suite,
        value: String::new(),
    };
    cmd(&mut s, clear);
    assert_eq!(fields(&s), ["te", "", "sub", "x"]);
    let backspace = Command::SetFilterField {
        field: FilterField::Directory,
        value: "su".into(),
    };
    cmd(&mut s, backspace);
    assert_eq!(s.filter().directory, "su");
    // ClearFilter resets all four fields.
    assert_eq!(cmd(&mut s, Command::ClearFilter), []);
    assert_eq!(fields(&s), ["", "", "", ""]);
    assert!(s.filter_error().is_none());
    assert_eq!(s.matching().len(), 3);
    assert!(s.editing_filter());
}

#[test]
fn characterize_output_is_sanitized_truncated_and_bounded() {
    let (_directory, mut s) = small();
    let output = |s: &mut Session, stderr, line: String| {
        assert_eq!(ev(s, CoreEvent::Output { stderr, line }), []);
    };
    output(&mut s, false, "a\u{1b}[31mb\tc\r\u{7}\u{85}d".into());
    assert_eq!(
        s.run().logs.back().unwrap(),
        &(false, "a[31mb\tcd".to_owned())
    );
    output(&mut s, true, "é".repeat(5000));
    let (stderr, line) = s.run().logs.back().unwrap();
    assert!(*stderr);
    assert_eq!(line.chars().count(), Session::MAX_LINE_CHARS);
    for i in 0..5003 {
        output(&mut s, false, format!("line {i}"));
    }
    assert_eq!(s.run().logs.len(), Session::MAX_LOG_LINES);
    assert_eq!(s.run().logs.front().unwrap().1, "line 3");
    assert_eq!(s.run().logs.back().unwrap().1, "line 5002");
}

#[test]
fn characterize_only_active_stdout_feeds_live_status() {
    let status_line = "Test 0 :: something                 | PASS |";
    let (_directory, mut s) = small();
    start_node(&mut s, "sub/");
    assert_eq!(console(&mut s, true, &SUITE_HEADER), []);
    assert_eq!(console(&mut s, true, &[status_line]), []);
    assert!(s.run().live.is_empty(), "stderr never reports progress");
    assert_eq!(s.running_test(), None, "stderr opens no suite");
    assert_eq!(s.run().logs.len(), 4);
    assert!(s.run().logs.iter().all(|(stderr, _)| *stderr));

    let (_directory, mut s) = small();
    console(&mut s, false, &SUITE_HEADER);
    assert_eq!(console(&mut s, false, &[status_line]), []);
    assert!(
        s.run().live.is_empty(),
        "inactive output reports no progress"
    );
    // Plan only Test 0 and Test 2.
    for key in ["id0", "id2"] {
        let key = key.to_owned();
        cmd(&mut s, Command::ToggleSelection { key });
    }
    cmd(&mut s, Command::ReviewSelection);
    cmd(&mut s, Command::ConfirmRun);
    assert_eq!(s.run().planned, ids(&["id0", "id2"]));
    // The tracker starts fresh, so a status line before a header has no suite.
    assert_eq!(console(&mut s, false, &[status_line]), []);
    assert!(s.run().live.is_empty());
    console(&mut s, false, &SUITE_HEADER);
    assert_eq!(
        console(&mut s, false, &[status_line]),
        [changed("id0", Status::Pass)]
    );
    assert_eq!(s.run().live.get("id0"), Some(&Status::Pass));
    // Unplanned tests are never marked.
    assert_eq!(
        console(
            &mut s,
            false,
            &["Test 1                              | FAIL |"]
        ),
        []
    );
    assert!(!s.run().live.contains_key("id1"));
}

#[test]
fn characterize_progress_status_selection_scope_and_running_test() {
    let (_directory, mut s) = small();
    start_node(&mut s, "sub/");
    console(&mut s, false, &SUITE_HEADER);
    console(
        &mut s,
        false,
        &[
            "Test 0                              | PASS |",
            "Test 1                              | FAIL |",
        ],
    );
    assert_eq!(s.progress(), (1, 1, 0, 3), "active counts live statuses");
    assert_eq!(s.status_of(0), Some(Status::Pass), "live status");
    assert_eq!(s.status_of(1), Some(Status::Fail));
    assert_eq!(s.status_of(2), None);
    finish(
        &mut s,
        results(vec![result("Project.Suite.Test 2", Status::Skip)]),
    );
    assert_eq!(s.progress(), (0, 0, 1, 1), "finished counts results");
    start_node(&mut s, "sub/");
    finish(
        &mut s,
        results(vec![
            result("Project.Suite.Test 2", Status::Skip),
            result("Project.Suite.Test 0", Status::Pass),
        ]),
    );
    assert_eq!(s.progress(), (1, 0, 1, 2));
    start_node(&mut s, "sub/");
    finish(&mut s, results(vec![]));
    assert_eq!(s.progress(), (0, 0, 0, 3), "no results: planned count");

    start_node(&mut s, "sub/");
    finish(
        &mut s,
        results(vec![result("Project.Suite.Test 0", Status::Fail)]),
    );
    assert_eq!(s.status_of(0), Some(Status::Fail), "final result");
    assert_eq!(s.status_of(1), None, "live statuses end with the run");
    assert_eq!(s.status_of(2), None);

    for (scope, selected, expected) in [
        (Scope::SelectedMatching, false, false),
        (Scope::SelectedMatching, true, true),
        (Scope::Selected, false, false),
        (Scope::Selected, true, true),
        (Scope::Matching, false, false),
        (Scope::Matching, true, false),
        (Scope::Project, false, false),
        (Scope::Project, true, false),
    ] {
        set_scope(&mut s, scope);
        cmd(&mut s, Command::ClearSelection);
        if selected {
            let key = "id0".to_owned();
            cmd(&mut s, Command::ToggleSelection { key });
        }
        assert_eq!(s.selection_scoped(), expected, "{scope:?} {selected}");
    }

    let (_directory, mut s) = small();
    for key in ["id0", "id1"] {
        let key = key.to_owned();
        cmd(&mut s, Command::ToggleSelection { key });
    }
    assert_eq!(s.running_test(), None);
    cmd(&mut s, Command::ReviewSelection);
    cmd(&mut s, Command::ConfirmRun);
    assert_eq!(s.running_test(), None, "no suite seen yet");
    console(&mut s, false, &SUITE_HEADER);
    assert_eq!(s.running_test(), Some(0));
    ev(&mut s, CoreEvent::RunLost);
    assert_eq!(s.running_test(), None, "never while inactive");
    cmd(&mut s, Command::ReviewSelection);
    cmd(&mut s, Command::ConfirmRun);
    console(&mut s, false, &SUITE_HEADER);
    console(
        &mut s,
        false,
        &[
            "Test 0                              | PASS |",
            "Test 1                              | PASS |",
        ],
    );
    assert_eq!(s.running_test(), None, "every planned test reported");
}

#[test]
fn characterize_ambiguous_console_names_mark_tests_in_run_order() {
    // Robot refuses to plan duplicate names, so they arrive by a refresh
    // that lands during the run.
    let duplicate = |s: &Session| small_project(&s.project().root, &["Test 0", "Test 0", "Test 2"]);
    let (_directory, mut s) = small();
    start_node(&mut s, "sub/");
    let project = duplicate(&s);
    ev(&mut s, CoreEvent::Refreshed(project));
    console(&mut s, false, &SUITE_HEADER);
    assert_eq!(s.running_test(), Some(0), "the first duplicate");
    // Robot runs a suite's tests in order: the first unmarked one ended.
    let line = "Test 0                              | PASS |";
    assert_eq!(
        console(&mut s, false, &[line]),
        [changed("id0", Status::Pass)]
    );
    assert_eq!(s.running_test(), Some(1), "then the second");
    let failed = "Test 0                              | FAIL |";
    assert_eq!(
        console(&mut s, false, &[failed]),
        [changed("id1", Status::Fail)]
    );
    // With only one of them planned the name is unique again.
    let (_directory, mut s) = small();
    start_node(&mut s, "Test 1");
    let project = duplicate(&s);
    ev(&mut s, CoreEvent::Refreshed(project));
    console(&mut s, false, &SUITE_HEADER);
    assert_eq!(
        console(&mut s, false, &[line]),
        [changed("id1", Status::Pass)]
    );
    assert_eq!(s.run().live, HashMap::from([("id1".into(), Status::Pass)]));
}

#[test]
fn characterize_start_state_resets_the_previous_run() {
    let t0 = Instant::now();
    let (_directory, mut s) = small();
    cmd(&mut s, Command::ToggleSelection { key: "id1".into() });
    set_scope(&mut s, Scope::Matching);
    start_node_at(&mut s, "sub/", t0);
    console(&mut s, false, &["old"]);
    cmd(&mut s, Command::Quit);
    cmd(&mut s, Command::ConfirmCancel);
    let effects = e(s.handle(
        CoreEvent::Finished {
            code: Some(1),
            cancelled: true,
            elapsed: Duration::from_secs(9),
            results: results(vec![result("Project.Suite.Test 0", Status::Fail)]),
        },
        t0,
    ));
    assert_eq!(effects.last(), Some(&E::Exit));
    assert_eq!(s.run().result_by_id.len(), 1);
    assert!(s.run().quit_after_cancel && s.run().cancelled);
    cmd(&mut s, Command::ReviewNode { key: "id0".into() });
    let t1 = t0 + Duration::from_secs(30);
    let plan = started_plan(s.apply(Command::ConfirmRun, t1));
    let run = s.run();
    assert!(run.results.is_empty() && run.result_by_id.is_empty());
    assert_eq!(s.result_test_id(0), None);
    assert_eq!(run.result_error, None);
    assert!(run.logs.is_empty());
    assert!(run.live.is_empty());
    assert_eq!(run.exit_code, None);
    assert!(!run.cancelled && !run.quit_after_cancel);
    assert!(s.review().is_none() && s.cancel_prompt().is_none());
    assert_eq!(run.elapsed, Duration::ZERO);
    assert_eq!(run.started, Some(t1));
    assert_eq!(run.planned, ids(&["id0"]));
    assert_eq!(run.phase, RunPhase::Launching);
    assert_eq!(run.last_plan.as_ref().unwrap().output_dir, plan.output_dir);
    // The selection and browsing scope are not touched.
    assert_eq!(s.selected(), &ids(&["id1"]));
    assert_eq!(s.scope(), Scope::Matching);
    assert_eq!(s.progress(), (0, 0, 0, 1));

    // A lost run keeps its live statuses and open suite; the next start drops them.
    console(&mut s, false, &SUITE_HEADER);
    console(&mut s, false, &["Test 0                     | PASS |"]);
    ev(&mut s, CoreEvent::RunLost);
    assert_eq!(s.run().live.len(), 1);
    start_node(&mut s, "sub/");
    assert!(s.run().live.is_empty());
    assert_eq!(s.running_test(), None, "the console tracker starts over");
    // A start failure's error is cleared by the next start.
    ev(
        &mut s,
        CoreEvent::StartFailed {
            error: "old".into(),
        },
    );
    assert_eq!(s.run().result_error.as_deref(), Some("old"));
    start_node(&mut s, "sub/");
    assert_eq!(s.run().result_error, None);
}

#[test]
fn characterize_tree_navigation_expansion_and_selection() {
    let mut s = families();
    // Rows: T01, three tests, T02, two tests.
    assert_eq!(
        s.tree().parent_row(2),
        Some(0),
        "h on a test moves to its parent"
    );
    let t01 = row_key(&s, 0);
    assert!(s.tree().expanded().contains(&t01));
    let collapse = Command::SetExpanded {
        key: t01.clone(),
        expanded: false,
    };
    assert_eq!(cmd(&mut s, collapse), []);
    assert_eq!(
        s.tree().visible().len(),
        4,
        "Left collapses an expanded group"
    );
    assert_eq!(s.tree().refocus(Some(&t01), 0), 0);
    assert_eq!(
        s.tree().parent_row(0),
        None,
        "a collapsed root has no parent row"
    );
    let toggle = || Command::ToggleExpanded { key: t01.clone() };
    assert_eq!(cmd(&mut s, toggle()), []);
    assert_eq!(s.tree().visible().len(), 7, "Enter expands a group");
    cmd(&mut s, toggle());
    assert_eq!(s.tree().visible().len(), 4, "Enter collapses it again");
    let expand = Command::SetExpanded {
        key: t01.clone(),
        expanded: true,
    };
    cmd(&mut s, expand);
    assert_eq!(s.tree().visible().len(), 7);
    let key = row_key(&s, 1);
    assert_eq!(
        cmd(&mut s, Command::ToggleSelection { key }),
        note(Notice::SelectionChanged {
            selected: 1,
            selected_matching: 1
        })
    );

    let (_directory, mut s) = small();
    let search = Command::SetFilterField {
        field: FilterField::Search,
        value: "0".into(),
    };
    cmd(&mut s, search);
    assert_eq!(cmd(&mut s, Command::SelectAllMatching), []);
    assert_eq!(s.selected(), &ids(&["id0"]));
    assert_eq!(cmd(&mut s, Command::ClearSelection), []);
    assert!(s.selected().is_empty());
    // A group selects its hidden, non-matching tests as well.
    let key = row_key(&s, 0);
    assert_eq!(
        cmd(&mut s, Command::ToggleSelection { key: key.clone() }),
        note(Notice::SelectionChanged {
            selected: 3,
            selected_matching: 1
        })
    );
    assert_eq!(
        cmd(&mut s, Command::ToggleSelection { key }),
        note(Notice::SelectionChanged {
            selected: 0,
            selected_matching: 0
        })
    );
    assert!(s.selected().is_empty());
}

#[test]
fn characterize_initial_filter_narrows_the_tree_and_invalid_keeps_matches() {
    let mut project = small_project(Path::new("/project"), &NAMES);
    project.tests[1].tags = vec!["smoke".into()];
    project.tests[2].tags = vec!["smoke".into()];
    let s = Session::new(project.clone(), Config::default(), true);
    assert_eq!(s.tree().visible().len(), 5);
    let filter = Filter {
        search: "test".into(),
        expression: "smoke".into(),
        ..Filter::default()
    };
    let mut s = Session::with_filter(project.clone(), Config::default(), true, filter);
    assert_eq!(s.matching(), [1, 2]);
    assert_eq!(s.filter_error(), None);
    assert_eq!(s.tree().visible().len(), 4);
    let search = Command::SetFilterField {
        field: FilterField::Search,
        value: "2".into(),
    };
    cmd(&mut s, search);
    assert_eq!(s.matching(), [2]);
    let visible = s.tree().visible().to_vec();
    let generation = s.tree().generation();
    let expression = Command::SetFilterField {
        field: FilterField::Expression,
        value: "smoke AND".into(),
    };
    cmd(&mut s, expression);
    assert!(s.filter_error().is_some());
    assert_eq!(s.matching(), [2], "the last valid matches are kept");
    assert_eq!(s.tree().visible(), visible);
    assert_eq!(s.tree().generation(), generation, "no rebuild");
    assert_eq!(s.filter().expression, "smoke AND");
    // The stale compiled filter still drives planning-related counts.
    assert_eq!(s.compiled().expression_source(), "smoke");
    // An invalid initial filter hides nothing.
    let filter = Filter {
        expression: "smoke AND".into(),
        ..Filter::default()
    };
    let s = Session::with_filter(project, Config::default(), true, filter);
    assert!(s.filter_error().is_some());
    assert_eq!(s.matching(), [0, 1, 2]);
    assert_eq!(s.compiled().expression_source(), "");
    assert_eq!(s.filter().expression, "smoke AND");
}

// ---- commands not covered above ----

#[test]
fn command_toggle_selection_reaches_hidden_nodes_and_ignores_unknown_keys() {
    let (_directory, mut s) = small();
    let collapse = Command::SetExpanded {
        key: row_key(&s, 0),
        expanded: false,
    };
    cmd(&mut s, collapse);
    assert!(s.tree().row_of("id1").is_none());
    assert_eq!(
        cmd(&mut s, Command::ToggleSelection { key: "id1".into() }),
        note(Notice::SelectionChanged {
            selected: 1,
            selected_matching: 1
        })
    );
    let unknown = Command::ToggleSelection {
        key: "missing".into(),
    };
    assert_eq!(cmd(&mut s, unknown), []);
    assert_eq!(s.selected(), &ids(&["id1"]));
}

#[test]
fn command_tree_commands_ignore_unknown_keys() {
    let (_directory, mut s) = small();
    let generation = s.tree().generation();
    let toggle = Command::ToggleExpanded {
        key: "missing".into(),
    };
    assert_eq!(cmd(&mut s, toggle), []);
    let set = Command::SetExpanded {
        key: "missing".into(),
        expanded: true,
    };
    assert_eq!(cmd(&mut s, set), []);
    assert_eq!(s.tree().generation(), generation);
    assert!(!s.tree().expanded().contains("missing"));
}

#[test]
fn command_cycle_scope_without_a_review_changes_only_the_scope() {
    let (_directory, mut s) = small();
    for scope in [
        Scope::Selected,
        Scope::Matching,
        Scope::Project,
        Scope::SelectedMatching,
    ] {
        assert_eq!(cmd(&mut s, Command::CycleScope { forward: true }), []);
        assert_eq!(s.scope(), scope);
    }
    assert_eq!(cmd(&mut s, Command::CycleScope { forward: false }), []);
    assert_eq!(s.scope(), Scope::Project);
    assert!(s.review().is_none());
}

#[test]
fn command_begin_filter_edit_snapshots_only_once() {
    let (_directory, mut s) = small();
    let search = |value: &str| Command::SetFilterField {
        field: FilterField::Search,
        value: value.into(),
    };
    cmd(&mut s, Command::BeginFilterEdit);
    cmd(&mut s, search("0"));
    assert_eq!(cmd(&mut s, Command::BeginFilterEdit), []);
    cmd(&mut s, search("1"));
    cmd(&mut s, Command::CancelFilterEdit);
    assert_eq!(s.filter().search, "", "the first snapshot is restored");
    assert_eq!(s.matching().len(), 3);
}

#[test]
fn command_set_filter_field_without_begin_edits_the_applied_filter() {
    let (_directory, mut s) = small();
    cmd(&mut s, Command::SelectAllMatching);
    let search = Command::SetFilterField {
        field: FilterField::Search,
        value: "0".into(),
    };
    cmd(&mut s, search);
    assert!(!s.editing_filter());
    assert_eq!(s.matching(), [0]);
    assert_eq!(
        cmd(&mut s, Command::CancelFilterEdit),
        note(Notice::FiltersCancelled)
    );
    assert_eq!(s.filter().search, "0", "nothing to restore");
    assert_eq!(s.matching(), [0]);
    assert_eq!(
        cmd(&mut s, Command::ApplyFilterEdit),
        note(Notice::FiltersApplied {
            matching: 1,
            selected_matching: 1
        })
    );
}

#[test]
fn command_review_node_without_tests_has_nothing_to_run() {
    let mut project = small_project(Path::new("/project"), &NAMES);
    project.suites.push(Suite {
        name: "Empty".into(),
        long_name: "Project.Empty".into(),
        path: PathBuf::from("/project/empty.robot"),
        tests: vec![],
    });
    let mut s = Session::new(project, Config::default(), true);
    let key = key_of(&s, "Empty");
    assert!(s.tree().row_of(&key).is_none(), "an empty suite has no row");
    assert_eq!(
        cmd(&mut s, Command::ReviewNode { key }),
        note(Notice::NothingToRun {
            label: "Empty".into()
        })
    );
    let unknown = Command::ReviewNode {
        key: "missing".into(),
    };
    assert_eq!(cmd(&mut s, unknown), []);
    assert!(s.review().is_none());
}

#[test]
fn command_confirm_run_starts_after_run_started_and_launching() {
    let t0 = Instant::now();
    let (_directory, mut s) = small();
    let key = row_key(&s, 0);
    s.apply(Command::ReviewNode { key }, t0);
    let effects = s.apply(Command::ConfirmRun, t0);
    assert_eq!(
        e(effects),
        [
            E::RunStarted,
            E::Notify(Notice::Launching),
            E::Start(vec!["id0".into(), "id1".into(), "id2".into()])
        ]
    );
    assert_eq!(s.run().phase, RunPhase::Launching);
    assert_eq!(s.run().started, Some(t0));
    assert_eq!(s.run().planned, ids(&["id0", "id1", "id2"]));
    // Without a runnable review there is nothing to confirm.
    assert_eq!(cmd(&mut s, Command::ConfirmRun), []);
}

#[test]
fn command_close_review_keeps_the_selection_and_scope() {
    let (_directory, mut s) = small();
    cmd(&mut s, Command::SelectAllMatching);
    cmd(&mut s, Command::ReviewSelection);
    cmd(&mut s, Command::CycleScope { forward: true });
    assert_eq!(cmd(&mut s, Command::CloseReview), []);
    assert!(s.review().is_none());
    assert_eq!(s.scope(), Scope::Selected);
    assert_eq!(s.selected().len(), 3);
    assert_eq!(cmd(&mut s, Command::CloseReview), [], "already closed");
}

// ---- events ----

#[test]
fn event_launched_moves_a_launching_run_to_running() {
    let (_directory, mut s) = small();
    assert_eq!(ev(&mut s, CoreEvent::Launched), []);
    assert_eq!(s.run().phase, RunPhase::Idle, "no run is launching");
    start_node(&mut s, "sub/");
    assert_eq!(ev(&mut s, CoreEvent::Launched), []);
    assert_eq!(s.run().phase, RunPhase::Running);
    assert!(s.run().active());
}

#[test]
fn event_start_failed_closes_the_prompt_records_the_error_and_exits_after_quit() {
    let (_directory, mut s) = small();
    start_node(&mut s, "sub/");
    cmd(&mut s, Command::RequestCancel);
    let error = "robot not found".to_owned();
    assert_eq!(
        ev(
            &mut s,
            CoreEvent::StartFailed {
                error: error.clone()
            }
        ),
        note(Notice::StartFailed {
            error: error.clone()
        })
    );
    assert_eq!(s.run().phase, RunPhase::Idle);
    assert!(s.cancel_prompt().is_none());
    assert_eq!(s.run().result_error.as_deref(), Some(error.as_str()));
    start_node(&mut s, "sub/");
    cmd(&mut s, Command::Quit);
    cmd(&mut s, Command::ConfirmCancel);
    assert_eq!(
        ev(
            &mut s,
            CoreEvent::StartFailed {
                error: error.clone()
            }
        ),
        [E::Notify(Notice::StartFailed { error }), E::Exit]
    );
}

#[test]
fn event_start_cancelled_measures_elapsed_from_now_and_exits_after_quit() {
    let t0 = Instant::now();
    let (_directory, mut s) = small();
    start_node_at(&mut s, "sub/", t0);
    let effects = e(s.handle(CoreEvent::StartCancelled, t0 + Duration::from_secs(2)));
    assert_eq!(effects, note(Notice::StartCancelled));
    assert_eq!(s.run().phase, RunPhase::Idle);
    assert!(s.run().cancelled);
    assert_eq!(s.run().elapsed, Duration::from_secs(2));
    assert_eq!(
        s.elapsed(t0 + Duration::from_secs(60)),
        Duration::from_secs(2)
    );
    start_node_at(&mut s, "sub/", t0);
    cmd(&mut s, Command::Quit);
    cmd(&mut s, Command::ConfirmCancel);
    let effects = e(s.handle(CoreEvent::StartCancelled, t0));
    assert_eq!(effects, [E::Notify(Notice::StartCancelled), E::Exit]);
    assert_eq!(s.run().elapsed, Duration::ZERO);
}

#[test]
fn ending_a_run_closes_a_cancel_prompt_reopened_meanwhile() {
    // A cancel is confirmed during the launch, then Quit reopens the prompt before
    // the engine's answer arrives: once the run has ended there is nothing to stop.
    let endings = [
        CoreEvent::StartCancelled,
        CoreEvent::StartLost,
        CoreEvent::RunLost,
    ];
    for ending in endings {
        let (_directory, mut s) = small();
        start_node(&mut s, "sub/");
        cmd(&mut s, Command::RequestCancel);
        cmd(&mut s, Command::ConfirmCancel);
        cmd(&mut s, Command::Quit);
        assert_eq!(s.cancel_prompt(), Some(CancelPrompt { quit: true }));
        let label = format!("{ending:?}");
        ev(&mut s, ending);
        assert_eq!(s.run().phase, RunPhase::Idle, "{label}");
        assert_eq!(s.cancel_prompt(), None, "{label}");
        assert_eq!(cmd(&mut s, Command::Quit), [E::Exit], "{label}");
    }
}

#[test]
fn event_start_lost_and_run_lost_end_the_run_without_exiting() {
    let (_directory, mut s) = small();
    start_node(&mut s, "sub/");
    cmd(&mut s, Command::Quit);
    cmd(&mut s, Command::ConfirmCancel);
    assert_eq!(ev(&mut s, CoreEvent::StartLost), note(Notice::StartLost));
    assert_eq!(s.run().phase, RunPhase::Idle);
    start_node(&mut s, "sub/");
    ev(&mut s, CoreEvent::Launched);
    cmd(&mut s, Command::Quit);
    cmd(&mut s, Command::ConfirmCancel);
    assert_eq!(ev(&mut s, CoreEvent::RunLost), note(Notice::RunLost));
    assert_eq!(s.run().phase, RunPhase::Idle);
    assert!(s.run().quit_after_cancel, "kept, but no exit is requested");
}

#[test]
fn event_finished_reports_changed_statuses_then_ends_then_exits_after_quit() {
    let (_directory, mut s) = small();
    start_node(&mut s, "sub/");
    ev(&mut s, CoreEvent::Launched);
    console(&mut s, false, &SUITE_HEADER);
    console(&mut s, false, &["Test 0                     | PASS |"]);
    cmd(&mut s, Command::Quit);
    cmd(&mut s, Command::ConfirmCancel);
    let effects = ev(
        &mut s,
        CoreEvent::Finished {
            code: Some(253),
            cancelled: true,
            elapsed: Duration::from_secs(4),
            results: results(vec![
                result("Project.Suite.Test 2", Status::Fail),
                result("Project.Suite.Test 0", Status::Pass),
                result("Project.Suite.Missing", Status::Fail),
            ]),
        },
    );
    assert_eq!(
        effects,
        [
            changed("id2", Status::Fail),
            E::RunEnded,
            E::Notify(Notice::RunFinished(RunOutcome::Cancelled)),
            E::Exit
        ],
        "unchanged live statuses and unassociated results do not flash"
    );
}

#[test]
fn verdict_ranks_the_run_and_treats_robot_error_codes_as_execution_errors() {
    let finish = |code: Option<i32>, cancelled: bool, status: Status| {
        let (directory, mut s) = small();
        assert_eq!(s.run().verdict(), Verdict::Idle);
        start_node(&mut s, "sub/");
        assert_eq!(s.run().verdict(), Verdict::Running);
        ev(&mut s, CoreEvent::Launched);
        ev(
            &mut s,
            CoreEvent::Finished {
                code,
                cancelled,
                elapsed: Duration::from_secs(1),
                results: results(vec![
                    result("Project.Suite.Test 0", Status::Pass),
                    result("Project.Suite.Test 1", status),
                    result("Project.Suite.Test 2", Status::Pass),
                ]),
            },
        );
        drop(directory);
        s.run().verdict()
    };
    assert_eq!(finish(Some(0), false, Status::Pass), Verdict::Passed);
    assert_eq!(finish(Some(1), false, Status::Fail), Verdict::Failed);
    assert_eq!(finish(Some(1), true, Status::Fail), Verdict::Cancelled);
    // Robot's error and interruption codes outrank a complete, reconciled result.
    assert_eq!(
        finish(Some(253), false, Status::Fail),
        Verdict::ExecutionError
    );
    assert_eq!(
        finish(Some(252), false, Status::Pass),
        Verdict::ExecutionError
    );
    assert_eq!(finish(None, false, Status::Pass), Verdict::ExecutionError);
    assert_eq!(finish(Some(250), false, Status::Fail), Verdict::Failed);
}

#[test]
fn event_cancel_failed_clears_quit_after_cancel() {
    let (_directory, mut s) = small();
    start_node(&mut s, "sub/");
    cmd(&mut s, Command::Quit);
    cmd(&mut s, Command::ConfirmCancel);
    assert!(s.run().quit_after_cancel);
    assert_eq!(
        ev(
            &mut s,
            CoreEvent::CancelFailed {
                error: "denied".into()
            }
        ),
        note(Notice::CancelFailed {
            error: "denied".into()
        })
    );
    assert!(!s.run().quit_after_cancel);
    assert!(s.run().active());
    let effects = finish(&mut s, results(vec![]));
    assert_eq!(
        effects.last(),
        Some(&E::Notify(Notice::RunFinished(RunOutcome::Passed)))
    );
}

#[test]
fn event_refreshed_with_an_invalid_draft_rebuilds_with_the_last_valid_filter() {
    let (_directory, mut s) = small();
    let field = |field, value: &str| Command::SetFilterField {
        field,
        value: value.into(),
    };
    cmd(&mut s, field(FilterField::Search, "0"));
    cmd(&mut s, field(FilterField::Expression, "smoke AND"));
    assert_eq!(s.matching(), [0]);
    let project = small_project(
        &s.project().root,
        &["Test 0", "Test 1", "Test 2", "Test 10"],
    );
    let generation = s.tree().generation();
    assert_eq!(
        ev(&mut s, CoreEvent::Refreshed(project)),
        note(Notice::Refreshed {
            tests: 4,
            elapsed: Duration::ZERO
        })
    );
    assert!(s.filter_error().is_some(), "the draft stays invalid");
    assert_eq!(s.matching(), [0, 3]);
    assert_ne!(s.tree().generation(), generation);
    assert!(row(&s, "Test 10").is_some());
}

#[test]
fn event_refreshed_during_a_filter_edit_restores_against_the_new_project() {
    let (_directory, mut s) = small();
    cmd(&mut s, Command::BeginFilterEdit);
    let search = Command::SetFilterField {
        field: FilterField::Search,
        value: "2".into(),
    };
    cmd(&mut s, search);
    let project = small_project(&s.project().root, &["Test 0", "Test 2"]);
    ev(&mut s, CoreEvent::Refreshed(project));
    assert_eq!(s.matching(), [1]);
    cmd(&mut s, Command::CancelFilterEdit);
    assert_eq!(s.matching(), [0, 1], "the snapshot matches the new project");
    assert_eq!(s.tree().visible().len(), 4);
}

#[test]
fn event_refresh_failed_ends_the_refresh() {
    let (_directory, mut s) = small();
    cmd(&mut s, Command::Refresh);
    let error = "unreadable".to_owned();
    assert_eq!(
        ev(
            &mut s,
            CoreEvent::RefreshFailed {
                error: error.clone()
            }
        ),
        note(Notice::RefreshFailed { error })
    );
    assert!(!s.refreshing());
}

#[test]
fn elapsed_is_computed_from_the_instants_passed_in() {
    let t0 = Instant::now();
    let (_directory, mut s) = small();
    assert_eq!(s.elapsed(t0), Duration::ZERO);
    start_node_at(&mut s, "sub/", t0);
    assert_eq!(s.elapsed(t0), Duration::ZERO);
    assert_eq!(
        s.elapsed(t0 + Duration::from_secs(5)),
        Duration::from_secs(5)
    );
    ev(&mut s, CoreEvent::Launched);
    assert_eq!(
        s.elapsed(t0 + Duration::from_millis(7500)),
        Duration::from_millis(7500)
    );
    let finished = CoreEvent::Finished {
        code: Some(0),
        cancelled: false,
        elapsed: Duration::from_secs(8),
        results: results(vec![]),
    };
    s.handle(finished, t0 + Duration::from_secs(99));
    assert_eq!(
        s.elapsed(t0 + Duration::from_secs(500)),
        Duration::from_secs(8),
        "the engine's duration"
    );
}

// ---- ADR 0002: a session without `restore` behaves as in ADR 0001 ----

#[test]
fn without_restore_there_is_no_history_state_or_environment() {
    let (_directory, mut s) = small();
    assert!(s.history().is_empty());
    assert!(s.history_entry("run").is_none());
    assert!(s.viewed().is_none());
    assert!(!s.results_reset());
    assert!(s.pending_delete().is_none());
    assert!(s.test_result(0).is_none());
    assert!(s.environments().is_empty());
    assert!(s.active_environment().is_none());
    assert!(s.environment_warning().is_none());
    assert_eq!(s.state(), &ProjectState::default());
    assert_eq!(
        s.environment(),
        &ActiveEnvironment::Command {
            program: "robot".into(),
            python: false,
            reason: EnvReason::Path
        }
    );
    assert_eq!(s.viewed_verdict(), Verdict::Idle);
    // ConfirmRun, Finished and Quit answer exactly as in ADR 0001.
    assert_eq!(
        start_node(&mut s, "sub/"),
        [
            E::RunStarted,
            E::Notify(Notice::Launching),
            E::Start(vec!["id0".into(), "id1".into(), "id2".into()])
        ]
    );
    ev(&mut s, CoreEvent::Launched);
    assert_eq!(
        finish(&mut s, results(vec![])),
        [
            E::RunEnded,
            E::Notify(Notice::RunFinished(RunOutcome::Passed))
        ]
    );
    assert_eq!(cmd(&mut s, Command::Quit), [E::Exit]);
}

#[test]
fn the_cli_executable_is_the_initial_environment() {
    let directory = tempfile::tempdir().unwrap();
    let config = Config {
        python: Some("/venv/bin/python".into()),
        executable_override: true,
        ..Config::default()
    };
    let s = Session::new(small_project(directory.path(), &NAMES), config, true);
    assert_eq!(
        s.environment(),
        &ActiveEnvironment::Command {
            program: "/venv/bin/python".into(),
            python: true,
            reason: EnvReason::Cli
        }
    );
}

#[test]
fn restore_adopts_the_project_state() {
    let (_directory, mut s) = small();
    let state = ProjectState {
        version: 1,
        collapsed: vec!["dir:sub".into()],
        ..ProjectState::default()
    };
    s.restore(
        Restore {
            state_path: Some(PathBuf::from("/state/project.toml")),
            state: state.clone(),
            ..Restore::default()
        },
        Instant::now(),
    );
    assert_eq!(s.state(), &state);
}

// ---- ADR 0002 D5: the viewed run ----

#[test]
fn right_after_finished_the_viewed_run_is_the_session_run() {
    let (_directory, mut s) = small();
    assert!(!s.viewing_active());
    start_node(&mut s, "sub/");
    assert!(s.viewing_active() && s.viewed().is_none());
    ev(&mut s, CoreEvent::Launched);
    console(&mut s, false, &SUITE_HEADER);
    console(&mut s, false, &["Test 1                     | PASS |"]);
    assert_eq!(s.status_of(1), Some(Status::Pass), "live while active");
    finish(
        &mut s,
        results(vec![
            result("Project.Suite.Test 2", Status::Fail),
            result("Project.Suite.Test 0", Status::Pass),
        ]),
    );
    let viewed = s.viewed().expect("the finished run is viewed");
    let plan = s.run().last_plan.as_ref().unwrap();
    assert_eq!(viewed.dir, plan.output_dir);
    assert_eq!(s.history().len(), 1);
    assert!(!s.viewing_active());
    let run = s.run();
    for test in 0..3 {
        let id = &s.project().tests[test].id;
        let expected = run.result_by_id.get(id).map(|&i| run.results[i].status);
        assert_eq!(s.status_of(test), expected, "test {test}");
        assert_eq!(s.test_result(test).map(|r| r.status), expected);
    }
    assert_eq!(s.status_of(1), None, "the console status was provisional");
    for index in 0..3 {
        let expected = run
            .result_by_id
            .iter()
            .find(|(_, i)| **i == index)
            .map(|(id, _)| id.as_str());
        assert_eq!(s.result_test_id(index), expected);
    }
    assert_eq!(s.viewed_verdict(), s.run().verdict());
    assert_eq!(s.progress(), (1, 1, 0, 2));
}

#[test]
fn rerunning_some_tests_keeps_the_others_results_until_a_reset() {
    let (_directory, mut s) = disk(&[(
        "suite.robot",
        "*** Test Cases ***\nFirst\n    No Operation\nSecond\n    Fail    no\nThird\n    Fail    no\n",
    )]);
    let suite = s.project().tests[0].suite_name.clone();
    let name = |test: &str| format!("{suite}.{test}");
    let statuses = |s: &Session| (0..3).map(|test| s.status_of(test)).collect::<Vec<_>>();
    let label = s.project().suites[0].name.clone();
    start_node(&mut s, &label);
    finish(
        &mut s,
        results(vec![
            result(&name("First"), Status::Pass),
            result(&name("Second"), Status::Fail),
            result(&name("Third"), Status::Fail),
        ]),
    );
    // Rerunning the failures keeps First, during the run and after it.
    cmd(&mut s, Command::ReviewFailed);
    cmd(&mut s, Command::ConfirmRun);
    assert_eq!(statuses(&s), [Some(Status::Pass), None, None]);
    assert_eq!(s.test_result(0).unwrap().status, Status::Pass);
    finish(
        &mut s,
        results(vec![
            result(&name("Second"), Status::Pass),
            result(&name("Third"), Status::Fail),
        ]),
    );
    assert_eq!(
        statuses(&s),
        [Some(Status::Pass), Some(Status::Pass), Some(Status::Fail)]
    );
    // Results carry over from run to run, and so do their failures.
    start_node(&mut s, "Second");
    finish(&mut s, results(vec![result(&name("Second"), Status::Pass)]));
    assert_eq!(
        statuses(&s),
        [Some(Status::Pass), Some(Status::Pass), Some(Status::Fail)]
    );
    assert_eq!(
        cmd(&mut s, Command::ReviewFailed),
        note(Notice::Review { tests: 1 })
    );
    assert_eq!(review_names(&s), ["Third"]);
    cmd(&mut s, Command::CloseReview);
    // A reset clears everything, and the next run starts from nothing.
    cmd(&mut s, Command::ResetResults);
    assert_eq!(statuses(&s), [None, None, None]);
    start_node(&mut s, "Third");
    finish(&mut s, results(vec![result(&name("Third"), Status::Pass)]));
    assert_eq!(statuses(&s), [None, None, Some(Status::Pass)]);
}

#[test]
fn a_run_killed_before_its_results_keeps_what_the_console_reported() {
    let (_directory, mut s) = small();
    start_node(&mut s, "sub/");
    console(&mut s, false, &SUITE_HEADER);
    console(
        &mut s,
        false,
        &[
            "Test 0                     | PASS |",
            "Test 1                     | FAIL |",
        ],
    );
    let killed = || CoreEvent::Finished {
        code: Some(137),
        cancelled: false,
        elapsed: Duration::from_secs(1),
        results: Err("Cannot read output.xml".into()),
    };
    ev(&mut s, killed());
    let statuses = |s: &Session| (0..3).map(|test| s.status_of(test)).collect::<Vec<_>>();
    let known = [Some(Status::Pass), Some(Status::Fail), None];
    assert_eq!(s.viewed_verdict(), Verdict::ExecutionError);
    assert_eq!(statuses(&s), known);
    assert_eq!(s.progress(), (1, 1, 0, 3), "2 of the 3 planned tests ended");
    assert_eq!(s.test_result(1).unwrap().status, Status::Fail);
    // The failure can be rerun, and is not lost when another test runs.
    assert_eq!(
        cmd(&mut s, Command::ReviewFailed),
        note(Notice::Review { tests: 1 })
    );
    assert_eq!(review_names(&s), ["Test 1"]);
    cmd(&mut s, Command::CloseReview);
    start_node(&mut s, "Test 0");
    assert_eq!(statuses(&s), [None, Some(Status::Fail), None]);
    // Killed again before any test ended: its own progress is nothing.
    ev(&mut s, killed());
    assert_eq!(statuses(&s), [None, Some(Status::Fail), None]);
    assert_eq!(s.progress(), (0, 0, 0, 1));
    cmd(&mut s, Command::ResetResults);
    assert_eq!(statuses(&s), [None; 3]);
}

// ---- automatic reruns of failures ----

fn three_results(statuses: [Status; 3]) -> Result<RunResults, String> {
    results(
        (NAMES.iter().zip(statuses))
            .map(|(name, status)| result(&format!("Project.Suite.{name}"), status))
            .collect(),
    )
}
fn started_ids(effects: &[E]) -> Option<Vec<String>> {
    effects.iter().find_map(|effect| match effect {
        E::Start(ids) => Some(ids.clone()),
        _ => None,
    })
}

#[test]
fn failures_are_not_rerun_unless_asked() {
    let (_directory, mut s) = small();
    assert_eq!(s.rerun_failed(), 0);
    start_node(&mut s, "sub/");
    let effects = finish(
        &mut s,
        three_results([Status::Pass, Status::Fail, Status::Pass]),
    );
    assert!(started_ids(&effects).is_none(), "{effects:?}");
    assert!(effects.contains(&E::Notify(Notice::RunFinished(RunOutcome::Failures))));
    assert!(!s.run().active());
}

#[test]
fn rerun_failed_is_capped_and_remembered_in_the_project_state() {
    let (_directory, mut s) = small();
    assert_eq!(
        cmd(&mut s, Command::SetRerunFailed { attempts: 9 }),
        note(Notice::RerunFailedSet {
            attempts: Session::MAX_RERUN_FAILED
        })
    );
    assert_eq!(s.rerun_failed(), Session::MAX_RERUN_FAILED);
    assert_eq!(s.state().rerun_failed, Session::MAX_RERUN_FAILED);
    // The same value again changes nothing and says nothing.
    assert_eq!(cmd(&mut s, Command::SetRerunFailed { attempts: 5 }), []);
    cmd(&mut s, Command::SetRerunFailed { attempts: 0 });
    assert_eq!(s.rerun_failed(), 0);
    // An older state file without the key reads as "never".
    let state: ProjectState = toml::from_str("results_reset = false").unwrap();
    assert_eq!(state.rerun_failed, 0);
    let text = toml::to_string(&ProjectState::default()).unwrap();
    assert!(!text.contains("rerun_failed"), "{text}");
}

#[test]
fn failures_rerun_automatically_until_they_pass_or_attempts_run_out() {
    let (_directory, mut s) = small();
    cmd(&mut s, Command::SetRerunFailed { attempts: 2 });
    start_node(&mut s, "sub/");
    assert_eq!(s.rerun_attempt(), 0);

    // The first run fails Test 1: it is rerun at once, without a review.
    let effects = finish(
        &mut s,
        three_results([Status::Pass, Status::Fail, Status::Pass]),
    );
    assert!(
        effects.contains(&E::Notify(Notice::AutoRerun {
            failed: 1,
            attempt: 1,
            attempts: 2
        })),
        "{effects:?}"
    );
    assert!(!effects.contains(&E::Notify(Notice::RunFinished(RunOutcome::Failures))));
    let ended = effects.iter().position(|e| *e == E::RunEnded).unwrap();
    let started = effects.iter().position(|e| *e == E::RunStarted).unwrap();
    assert!(
        ended < started,
        "the first run ends before the rerun starts"
    );
    assert_eq!(started_ids(&effects), Some(vec![id_of(&s, "Test 1")]));
    assert!(s.run().active() && s.review().is_none());
    assert_eq!(s.rerun_attempt(), 1);
    assert_eq!(s.run_label(), "rerun 1 of 2 · 1 failed test");
    // The tests the rerun leaves out keep their results.
    assert_eq!(s.status_of(0), Some(Status::Pass));
    assert_eq!(s.status_of(2), Some(Status::Pass));

    // Still failing: the second and last rerun.
    let rerun = |status| results(vec![result("Project.Suite.Test 1", status)]);
    let effects = finish(&mut s, rerun(Status::Fail));
    assert_eq!(started_ids(&effects), Some(vec![id_of(&s, "Test 1")]));
    assert_eq!(s.rerun_attempt(), 2);

    // No attempts left: the chain is merged into one run (rebot --merge).
    let effects = finish(&mut s, rerun(Status::Fail));
    assert!(
        effects.contains(&E::Notify(Notice::MergingReruns { runs: 3 })),
        "{effects:?}"
    );
    assert!(!effects.contains(&E::Notify(Notice::RunFinished(RunOutcome::Failures))));
    assert_eq!(started_ids(&effects), Some(vec![]), "a merge runs no tests");
    assert!(s.run().active());
    assert_eq!(s.rerun_attempt(), 0);
    assert_eq!(s.run_label(), "run with its reruns merged · 3 runs");
    // The merge's results are every test's last result: it gives the verdict
    // and the counts of the whole run.
    let effects = finish(
        &mut s,
        three_results([Status::Pass, Status::Fail, Status::Pass]),
    );
    assert!(started_ids(&effects).is_none(), "{effects:?}");
    assert!(effects.contains(&E::Notify(Notice::RunFinished(RunOutcome::Failures))));
    assert!(!s.run().active());
    assert_eq!(s.progress(), (2, 1, 0, 3));

    // A new run the user starts gets its attempts again, and a pass ends the chain.
    start_node(&mut s, "sub/");
    assert_eq!(s.rerun_attempt(), 0);
    let effects = finish(
        &mut s,
        three_results([Status::Fail, Status::Pass, Status::Pass]),
    );
    assert_eq!(started_ids(&effects), Some(vec![id_of(&s, "Test 0")]));
    let effects = finish(
        &mut s,
        results(vec![result("Project.Suite.Test 0", Status::Pass)]),
    );
    assert!(
        effects.contains(&E::Notify(Notice::MergingReruns { runs: 2 })),
        "{effects:?}"
    );
    let effects = finish(&mut s, three_results([Status::Pass; 3]));
    assert!(started_ids(&effects).is_none());
    assert!(effects.contains(&E::Notify(Notice::RunFinished(RunOutcome::Passed))));
    assert_eq!(
        (0..3).map(|test| s.status_of(test)).collect::<Vec<_>>(),
        [Some(Status::Pass); 3]
    );
}

#[test]
fn a_failed_merge_of_the_reruns_keeps_their_results() {
    let (_directory, mut s) = small();
    cmd(&mut s, Command::SetRerunFailed { attempts: 1 });
    start_node(&mut s, "sub/");
    finish(
        &mut s,
        three_results([Status::Pass, Status::Fail, Status::Pass]),
    );
    let effects = finish(
        &mut s,
        results(vec![result("Project.Suite.Test 1", Status::Fail)]),
    );
    assert_eq!(started_ids(&effects), Some(vec![]), "the merge");
    finish(&mut s, Err("rebot failed".into()));
    assert_eq!(s.viewed_verdict(), Verdict::ExecutionError);
    assert_eq!(
        (0..3).map(|test| s.status_of(test)).collect::<Vec<_>>(),
        [Some(Status::Pass), Some(Status::Fail), Some(Status::Pass)]
    );
}

#[test]
fn a_cancelled_run_or_a_pending_stop_question_is_not_rerun() {
    let (_directory, mut s) = small();
    cmd(&mut s, Command::SetRerunFailed { attempts: 3 });
    start_node(&mut s, "sub/");
    let effects = ev(
        &mut s,
        CoreEvent::Finished {
            code: Some(1),
            cancelled: true,
            elapsed: Duration::ZERO,
            results: three_results([Status::Fail, Status::Fail, Status::Fail]),
        },
    );
    assert!(started_ids(&effects).is_none(), "{effects:?}");
    // The user is being asked whether to stop: the run ends there.
    start_node(&mut s, "sub/");
    cmd(&mut s, Command::RequestCancel);
    let effects = finish(
        &mut s,
        three_results([Status::Fail, Status::Pass, Status::Pass]),
    );
    assert!(started_ids(&effects).is_none(), "{effects:?}");
    assert!(s.cancel_prompt().is_none());
}

#[test]
fn reviewing_the_whole_project_keeps_the_scope_and_selection() {
    let (_directory, mut s) = small();
    let key = key_of(&s, "Test 1");
    cmd(&mut s, Command::ToggleSelection { key });
    let scope = s.scope();
    assert_eq!(
        cmd(&mut s, Command::ReviewProject),
        note(Notice::Review { tests: 3 })
    );
    let review = s.review().unwrap();
    assert_eq!(review.target.as_ref().unwrap().label, "the whole project");
    assert_eq!(review_plan(&s).scope, Scope::Project);
    // A target's scope is fixed: cycling does not change the plan.
    cmd(&mut s, Command::CycleScope { forward: true });
    assert_eq!(review_plan(&s).scope, Scope::Project);
    let effects = cmd(&mut s, Command::ConfirmRun);
    assert_eq!(started_ids(&effects).map(|ids| ids.len()), Some(3));
    assert_eq!(s.scope(), scope);
    assert_eq!(s.selected().len(), 1);
    assert_eq!(s.run_label(), "Whole project");
}
