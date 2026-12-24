//! The `App` tests of the pre-core TUI, under their old names, now driving the
//! `Session` through keys; product state is read through `app.session`.
use super::*;
use crate::testing::*;
use crossterm::event::{KeyCode, KeyModifiers};
use robotrun_core::execution::results::Status;
use robotrun_core::{
    execution::{
        Scope,
        results::{RunResults, TestResult},
    },
    session::CancelPrompt,
};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

fn key(app: &mut App, code: KeyCode) -> Vec<Effect> {
    press(app, code)
}
fn ids(list: &[&str]) -> HashSet<String> {
    list.iter().map(|id| (*id).to_owned()).collect()
}
fn has_engine(effects: &[Effect], what: fn(&Effect) -> bool) -> bool {
    effects.iter().any(what)
}

#[test]
fn recursive_selection_has_no_duplicates_and_clears() {
    let (_directory, mut app) = small();
    assert_eq!(app.session.tree().nodes()[0].kind, NodeKind::Directory);
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.session.selected().len(), 3);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert!(app.session.selected().is_empty());
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.session.selected().len(), 1);
    let root = &app.session.tree().nodes()[0];
    assert_eq!(app.session.selected_in(root), 1);
}
#[test]
fn family_codes_share_a_column_and_rails_close_each_group() {
    let app = families();
    let tree = app.session.tree();
    let nodes = tree.nodes();
    let labels: Vec<_> = nodes.iter().map(|n| n.label.as_str()).collect();
    assert_eq!(labels[0], "T01 Login", "suites use Robot names, not files");
    let valid = &nodes[1];
    assert_eq!(&valid.label[..valid.code_end], "T01-TC01");
    assert_eq!(&valid.label[valid.title_start..], "Valid");
    assert_eq!(&valid.label[..valid.code_shared], "T01-");
    assert_eq!(valid.code_column, 8);
    let untracked = nodes.iter().find(|n| n.label == "Untracked case").unwrap();
    assert_eq!((untracked.code_end, untracked.code_column), (0, 8));
    assert_eq!(nodes[0].code_column, 3, "suites align among suites");
    // Rows: T01, three tests, T02, two tests.
    let has_next_sibling: Vec<_> = (0..tree.visible().len())
        .map(|row| {
            let depth = nodes[tree.visible()[row]].depth;
            tree.rails()[row] & (1 << depth) != 0
        })
        .collect();
    assert_eq!(
        has_next_sibling,
        [true, true, true, false, false, true, false]
    );
}
#[test]
fn minus_collapses_everything_onto_the_cursor_family_and_plus_restores() {
    let mut app = families();
    app.cursor = 6; // the last test of T02
    key(&mut app, KeyCode::Char('-'));
    assert_eq!(app.session.tree().visible().len(), 2);
    assert_eq!(app.current_node().unwrap().label, "T02 Data");
    key(&mut app, KeyCode::Char('+'));
    assert_eq!(app.session.tree().visible().len(), 7);
    assert_eq!(app.current_node().unwrap().label, "T02 Data");
}
#[test]
fn collapse_navigation_and_search_preserve_selection() {
    let (_directory, mut app) = small();
    key(&mut app, KeyCode::Char('a'));
    key(&mut app, KeyCode::Left);
    assert_eq!(app.session.tree().visible().len(), 1);
    key(&mut app, KeyCode::Right);
    assert_eq!(app.session.tree().visible().len(), 5);
    key(&mut app, KeyCode::Char('/'));
    key(&mut app, KeyCode::Char('q'));
    assert!(app.input.is_some());
    assert_eq!(app.session.filter().search, "q");
    assert_eq!(app.session.selected().len(), 3);
    key(&mut app, KeyCode::Esc);
    assert!(app.input.is_none());
}
#[test]
fn filter_popup_previews_then_applies_or_restores_the_workspace() {
    let (_directory, mut app) = small();
    key(&mut app, KeyCode::Char('a'));
    app.cursor = 3;
    app.tree_offset = 1;
    app.source_scroll = 2;
    app.show_pane(Pane::Output);
    key(&mut app, KeyCode::Char('f'));
    assert_eq!(app.view, View::Filters);
    key(&mut app, KeyCode::Char('/'));
    key(&mut app, KeyCode::Char('0'));
    assert_eq!(app.session.matching().len(), 1);
    assert_eq!(app.source_scroll, 0, "the preview rebuilt the tree");
    key(&mut app, KeyCode::Enter); // finish text, keep popup open
    assert_eq!(app.view, View::Filters);
    key(&mut app, KeyCode::Esc); // cancel draft
    assert_eq!(app.view, View::Explorer);
    assert_eq!(app.pane, Pane::Output);
    assert!(app.detail_focus);
    assert_eq!((app.cursor, app.tree_offset, app.source_scroll), (3, 1, 2));
    assert_eq!(app.session.matching().len(), 3);
    assert_eq!(app.session.selected().len(), 3);
    assert_eq!(app.notice, "Filter changes cancelled");
    key(&mut app, KeyCode::Char('f'));
    key(&mut app, KeyCode::Char('/'));
    key(&mut app, KeyCode::Char('0'));
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Enter); // apply
    assert_eq!(app.view, View::Explorer);
    assert_eq!(app.session.matching().len(), 1);
    assert_eq!(app.session.selected().len(), 3);
    assert_eq!(
        app.notice,
        "Filters applied · 1 matching · 1 selected matches"
    );
}
#[test]
fn invalid_popup_draft_cannot_apply_and_shortcuts_remain_text() {
    let (_directory, mut app) = small();
    key(&mut app, KeyCode::Char('f'));
    key(&mut app, KeyCode::Char('e'));
    typing(&mut app, "smoke AND");
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.view, View::Filters);
    assert!(app.session.filter_error().is_some());
    assert_eq!(app.notice, "Fix the filter expression before applying");
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.view, View::Explorer);
    assert!(app.session.filter().expression.is_empty());
    assert!(app.session.filter_error().is_none());
    key(&mut app, KeyCode::Char('f'));
    key(&mut app, KeyCode::Char('/'));
    typing(&mut app, "q134rf");
    assert_eq!(app.view, View::Filters);
    assert_eq!(app.session.filter().search, "q134rf");
    app.key(
        KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL),
        Instant::now(),
    );
    assert_eq!(app.view, View::Explorer);
    assert!(app.input.is_none());
    assert!(!app.session.editing_filter());
}
#[test]
fn pane_shortcuts_keep_the_tree_and_selection_and_switch_focus() {
    let (_directory, mut app) = small();
    key(&mut app, KeyCode::Char('a'));
    app.cursor = 2;
    for (code, pane) in [
        ('2', Pane::Output),
        ('3', Pane::History),
        ('1', Pane::Source),
        (']', Pane::Output),
        ('[', Pane::Source),
        ('4', Pane::History),
        ('[', Pane::Output),
        (']', Pane::History),
        (']', Pane::Source),
    ] {
        key(&mut app, KeyCode::Char(code));
        assert_eq!(app.view, View::Explorer);
        assert_eq!(app.pane, pane);
        assert!(app.detail_focus);
        assert_eq!(app.cursor, 2);
        assert_eq!(app.session.selected().len(), 3);
    }
    key(&mut app, KeyCode::Tab);
    assert!(!app.detail_focus);
    key(&mut app, KeyCode::Down);
    assert_eq!(app.cursor, 3);
    key(&mut app, KeyCode::Tab);
    assert!(app.detail_focus);
    key(&mut app, KeyCode::Esc);
    assert!(!app.detail_focus, "Esc returns focus to the explorer");
}
#[test]
fn starting_an_execution_opens_output_in_the_same_workspace() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("suite.robot");
    std::fs::write(&path, "*** Test Cases ***\nExample\n    No Operation\n").unwrap();
    let project = robotrun_core::discovery::discover(&path, true).unwrap();
    let mut app = app_for(project);
    key(&mut app, KeyCode::Char('a'));
    key(&mut app, KeyCode::Char('r'));
    let cursor = app.cursor;
    let effects = key(&mut app, KeyCode::Enter);
    let plan = started(effects);
    assert_eq!(plan.test_ids.len(), 1);
    assert_eq!(app.view, View::Explorer);
    assert_eq!(app.pane, Pane::Output);
    assert!(app.detail_focus);
    assert!(app.session.run().active());
    assert_eq!(app.cursor, cursor);
    assert_eq!(app.session.selected().len(), 1);
    assert_eq!(app.notice, "Checking Robot Framework environment…");
    // Tab returns to the persistent tree without changing output content.
    key(&mut app, KeyCode::Tab);
    assert!(!app.detail_focus);
    assert_eq!(app.pane, Pane::Output);
}

#[test]
fn run_this_targets_the_cursor_without_changing_the_selection() {
    let (_directory, mut app) = disk(&[(
        "suite.robot",
        "*** Test Cases ***\nFirst\n    No Operation\nSecond\n    No Operation\n",
    )]);
    key(&mut app, KeyCode::Char('a'));
    app.cursor = row(&app, "Second").unwrap();
    key(&mut app, KeyCode::Char('t'));
    assert!(app.session.review().is_some());
    assert_eq!(preview(&app).test_ids.len(), 1);
    // The target's scope is fixed; arrows cannot widen it to the selection.
    key(&mut app, KeyCode::Right);
    assert_eq!(preview(&app).test_ids.len(), 1);
    assert_eq!(app.session.selected().len(), 2, "selection is untouched");
    key(&mut app, KeyCode::Esc);
    assert!(app.session.review().is_none());
    key(&mut app, KeyCode::Char('r'));
    assert!(app.session.review().unwrap().target.is_none());
    assert_eq!(preview(&app).test_ids.len(), 2);
}

#[test]
fn results_rerun_the_highlighted_test_and_failures_keep_the_selection() {
    let (_directory, mut app) = disk(&[(
        "suite.robot",
        "*** Test Cases ***\nFirst\n    No Operation\nSecond\n    Fail    no\n",
    )]);
    let suite = app.session.project().tests[0].suite_name.clone();
    let label = app.session.project().suites[0].name.clone();
    start(&mut app, &label);
    finish(
        &mut app,
        results(
            ["First", "Second"]
                .into_iter()
                .zip([Status::Pass, Status::Fail])
                .map(|(name, status)| result(&format!("{suite}.{name}"), status))
                .collect(),
        ),
    );
    // The run's tests color the tree; `t` on a test reruns just it.
    key(&mut app, KeyCode::Esc);
    app.cursor = row(&app, "Second").unwrap();
    key(&mut app, KeyCode::Char('t'));
    let target = app.session.review().unwrap().target.as_ref().unwrap();
    assert_eq!(target.label, "Second");
    assert_eq!(preview(&app).test_ids.len(), 1);
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Char('F'));
    let target = app.session.review().unwrap().target.as_ref().unwrap();
    assert_eq!(target.label, "1 failed test");
    assert!(
        app.session.selected().is_empty(),
        "rerunning failures keeps the selection"
    );
}

#[test]
fn a_rerun_of_failures_is_recorded_as_a_rerun() {
    let (_directory, mut app) = small();
    statuses(
        &mut app,
        &[("Test 0", Status::Fail), ("Test 1", Status::Fail)],
    );
    key(&mut app, KeyCode::Char('F'));
    let target = app.session.review().unwrap().target.as_ref().unwrap();
    // The review reads "Run 2 failed tests"; History "rerun of 2 failed tests".
    assert_eq!(target.label, "2 failed tests");
    assert_eq!(target.recorded_label(), "rerun of 2 failed tests");
    key(&mut app, KeyCode::Enter);
    let tests = vec![
        result("Project.Suite.Test 0", Status::Pass),
        result("Project.Suite.Test 1", Status::Pass),
    ];
    finish(&mut app, results(tests));
    let entry = app.session.history().first().expect("the rerun's entry");
    let scope = entry.meta.as_ref().map(|meta| meta.scope.as_str());
    assert_eq!(scope, Some("rerun of 2 failed tests"));
    // Other targets record their own label.
    let (_directory, mut app) = small();
    app.cursor = row(&app, "Test 1").unwrap();
    key(&mut app, KeyCode::Char('t'));
    let target = app.session.review().unwrap().target.as_ref().unwrap();
    assert_eq!(target.recorded_label(), "Test 1");
}

#[test]
fn console_progress_marks_live_status_and_running_test_then_flashes() {
    let (_directory, mut app) = small();
    start(&mut app, "sub/");
    assert!(app.flashes.is_empty());
    let rule = "-".repeat(40);
    console(
        &mut app,
        false,
        &[
            SUITE_HEADER[0],
            SUITE_HEADER[1],
            SUITE_HEADER[2],
            "Test 0 :: something                 | PASS |",
            &rule,
        ],
    );
    assert_eq!(app.session.run().live.get("id0"), Some(&Status::Pass));
    assert_eq!(app.session.status_of(0), Some(Status::Pass));
    assert_eq!(app.session.running_test(), Some(1));
    assert!(app.flash("id0").is_some());
    assert!(app.animating());
    // Final XML results replace provisional statuses.
    event(
        &mut app,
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
    assert!(app.session.run().live.is_empty());
    assert_eq!(app.session.status_of(0), Some(Status::Fail));
    assert_eq!(
        app.flash("id0").map(|(status, _)| status),
        Some(Status::Fail)
    );
    assert_eq!(app.session.running_test(), None);
}

#[test]
fn result_association_requires_a_unique_source_identity() {
    let (_directory, root) = root();
    let mut project = small_project(&root, &["Test 0", "Test 0", "Test 2"]);
    let other = root.join("other/suite.robot");
    project.tests[1].path = other.clone();
    let mut app = app_for(project);
    // Only `Test 2` has a unique Robot selector, so it is the one that runs.
    start(&mut app, "Test 2");
    finish(
        &mut app,
        results(vec![result("Project.Suite.Test 0", Status::Fail)]),
    );
    assert!(
        app.session.run().result_by_id.is_empty(),
        "ambiguous results cannot mark or rerun a source test"
    );
    start(&mut app, "Test 2");
    finish(
        &mut app,
        results(vec![TestResult {
            source: Some(other),
            ..result("Project.Suite.Test 0", Status::Fail)
        }]),
    );
    assert_eq!(app.session.run().result_by_id.get("id1"), Some(&0));
    assert!(!app.session.run().result_by_id.contains_key("id0"));
}

#[test]
fn output_is_bounded_and_cancel_requires_confirmation() {
    let (_directory, mut app) = small();
    for _ in 0..5100 {
        console(&mut app, false, &["line"]);
    }
    assert_eq!(app.session.run().logs.len(), 5000);
    start(&mut app, "sub/");
    assert!(key(&mut app, KeyCode::Char('q')).is_empty());
    assert_eq!(
        app.session.cancel_prompt(),
        Some(CancelPrompt { quit: true })
    );
    let effects = key(&mut app, KeyCode::Enter);
    assert!(
        matches!(effects.as_slice(), [Effect::Cancel]),
        "{effects:?}"
    );
}

// Characterization tests: they pin the pre-core behaviour, now through the
// keymap and the session. Each name starts `characterize_`.

#[test]
fn characterize_refresh_keeps_existing_selection_and_expansion_and_reassociates_results() {
    let (directory, mut app) = disk(&[
        (
            "a/one.robot",
            "*** Test Cases ***\nFirst\n    No Operation\nSecond\n    No Operation\n",
        ),
        (
            "b/two.robot",
            "*** Test Cases ***\nThird\n    No Operation\n",
        ),
    ]);
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.session.selected().len(), 3);
    app.cursor = row(&app, "b/").unwrap();
    key(&mut app, KeyCode::Left);
    assert!(row(&app, "Third").is_none(), "b/ is collapsed");
    let expanded = app.session.tree().expanded().clone();
    let first = id_of(&app, "First");
    let old_third = id_of(&app, "Third");
    let prefix = |app: &App, name: &str| {
        let tests = &app.session.project().tests;
        let test = tests.iter().find(|t| t.name == name).unwrap();
        format!("{}.{}", test.suite_name, test.name)
    };
    let run = vec![
        result(&prefix(&app, "First"), Status::Fail),
        result(&prefix(&app, "Second"), Status::Pass),
        result(&prefix(&app, "Third"), Status::Pass),
        // A test that only exists after the refresh.
        result(
            &prefix(&app, "First").replace(".A.One.First", ".C.Three.Fourth"),
            Status::Skip,
        ),
    ];
    key(&mut app, KeyCode::Char('r'));
    started(key(&mut app, KeyCode::Enter));
    finish(&mut app, results(run));
    assert_eq!(app.session.run().result_by_id.len(), 3);
    let effects = key(&mut app, KeyCode::Char('R'));
    assert!(has_engine(&effects, |e| matches!(
        e,
        Effect::Refresh { .. }
    )));
    assert!(app.session.refreshing());
    assert_eq!(app.notice, "Refreshing project…");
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
    let project = robotrun_core::discovery::discover(directory.path(), true).unwrap();
    event(&mut app, CoreEvent::Refreshed(project));
    let new_third = id_of(&app, "Third");
    assert_eq!(old_third, new_third, "ids do not embed the start line");
    assert_eq!(
        app.session.selected(),
        &HashSet::from([first.clone(), new_third.clone()]),
        "only ids that still exist stay selected"
    );
    let tree = app.session.tree();
    assert_eq!(tree.expanded(), &expanded, "expansion is kept as-is");
    assert!(row(&app, "c/").is_some(), "the new directory is visible");
    assert!(!tree.expanded().contains(&key_of(&app, "c/")));
    assert!(
        row(&app, "Fourth").is_none(),
        "the new directory is collapsed"
    );
    assert!(row(&app, "Third").is_none(), "b/ stays collapsed");
    assert!(row(&app, "First").is_some());
    assert_eq!(app.session.run().results.len(), 4, "results are kept");
    assert_eq!(
        app.session.run().result_by_id,
        HashMap::from([(first, 0), (new_third, 2), (id_of(&app, "Fourth"), 3)]),
        "results re-associate against the new project"
    );
    assert!(!app.session.refreshing());
    assert!(
        app.notice.starts_with("Refreshed 3 tests in "),
        "{}",
        app.notice
    );
}

#[test]
fn characterize_refresh_key_is_blocked_while_refreshing_or_active() {
    let (_directory, mut app) = small();
    let refresh = |effects: &[Effect]| has_engine(effects, |e| matches!(e, Effect::Refresh { .. }));
    assert!(refresh(&key(&mut app, KeyCode::Char('R'))));
    assert!(app.session.refreshing());
    assert_eq!(app.notice, "Refreshing project…");
    app.notice = "unchanged".into();
    assert!(key(&mut app, KeyCode::Char('R')).is_empty());
    assert!(app.session.refreshing());
    assert_eq!(app.notice, "unchanged");
    event(
        &mut app,
        CoreEvent::RefreshFailed {
            error: "gone".into(),
        },
    );
    assert_eq!(app.notice, "Refresh failed: gone");
    start(&mut app, "sub/");
    app.notice = "unchanged".into();
    assert!(key(&mut app, KeyCode::Char('R')).is_empty());
    assert!(!app.session.refreshing());
    assert_eq!(app.notice, "unchanged");
    // Inspector focus does not change the shortcut.
    finish(&mut app, results(vec![]));
    app.show_pane(Pane::History);
    assert!(refresh(&key(&mut app, KeyCode::Char('R'))));
}

#[test]
fn characterize_finish_stores_the_outcome_and_chooses_one_of_four_notices() {
    let fail = || result("Project.Suite.Test 0", Status::Fail);
    let pass = || result("Project.Suite.Test 1", Status::Pass);
    let cases: [(bool, Result<RunResults, String>, &str); 5] = [
        (
            true,
            results(vec![pass()]),
            "Execution cancelled. Partial artifacts may be incomplete.",
        ),
        (
            true,
            Err("broken".into()),
            "Execution cancelled. Partial artifacts may be incomplete.",
        ),
        (
            false,
            Err("broken".into()),
            "Execution ended; result reconciliation failed. See execution output.",
        ),
        (
            false,
            results(vec![pass(), fail()]),
            "1 failed · F reruns failures · H history",
        ),
        (false, results(vec![pass()]), "Run passed · H history"),
    ];
    for (cancelled, outcome, notice) in cases {
        let (_directory, mut app) = small();
        let error = outcome.as_ref().err().cloned();
        let count = outcome.as_ref().map(|r| r.tests.len()).unwrap_or_default();
        start(&mut app, "sub/");
        console(&mut app, false, &SUITE_HEADER);
        console(&mut app, false, &["Test 2                     | PASS |"]);
        key(&mut app, KeyCode::Char('c'));
        assert!(app.session.cancel_prompt().is_some());
        app.history.cursor = 2;
        app.history.detail_scroll = 4;
        event(
            &mut app,
            CoreEvent::Finished {
                code: Some(3),
                cancelled,
                elapsed: Duration::from_millis(1500),
                results: outcome,
            },
        );
        let run = app.session.run();
        assert_eq!(app.notice, notice);
        assert!(!run.active());
        assert!(
            app.session.cancel_prompt().is_none(),
            "an open stop dialog is closed"
        );
        assert!(run.live.is_empty());
        assert_eq!(run.elapsed, Duration::from_millis(1500));
        assert_eq!(run.exit_code, Some(3));
        assert_eq!(run.cancelled, cancelled);
        assert_eq!((app.history.cursor, app.history.detail_scroll), (0, 0));
        assert!(app.finished_at.is_some());
        assert_eq!(run.result_error, error);
        if error.is_some() {
            assert!(run.results.is_empty(), "an error clears the results");
            assert!(run.result_by_id.is_empty());
        } else {
            assert_eq!(run.results.len(), count, "results are replaced");
        }
    }
    // Only the stop dialog is closed; a review stays open.
    let (_directory, mut app) = small();
    key(&mut app, KeyCode::Char('r'));
    assert!(app.session.review().is_some());
    event(
        &mut app,
        CoreEvent::Finished {
            code: None,
            cancelled: false,
            elapsed: Duration::ZERO,
            results: results(vec![]),
        },
    );
    assert!(app.session.review().is_some());
    assert_eq!(app.session.run().exit_code, None);
    assert_eq!(app.notice, "Run passed · H history");
}

#[test]
fn characterize_stop_dialog_and_quit_keys() {
    let (_directory, mut app) = small();
    let exit = |effects: Vec<Effect>| matches!(effects.as_slice(), [Effect::Exit]);
    // Not active: `c` does nothing, `q` and Ctrl+C quit at once.
    app.notice = "unchanged".into();
    assert!(key(&mut app, KeyCode::Char('c')).is_empty());
    assert!(app.session.cancel_prompt().is_none());
    assert_eq!(app.notice, "unchanged");
    assert!(exit(key(&mut app, KeyCode::Char('q'))));
    assert!(exit(ctrl(&mut app, 'c')));
    // Ctrl+C quits from the filter popup too, where `q` only closes it.
    key(&mut app, KeyCode::Char('f'));
    assert!(exit(ctrl(&mut app, 'c')));
    assert!(key(&mut app, KeyCode::Char('q')).is_empty());
    assert_eq!(app.view, View::Explorer);
    // In help, `q` closes help instead of quitting.
    key(&mut app, KeyCode::Char('?'));
    assert!(key(&mut app, KeyCode::Char('q')).is_empty());
    assert_eq!(app.view, View::Explorer);
    // A text field swallows Ctrl+C.
    key(&mut app, KeyCode::Char('/'));
    assert!(ctrl(&mut app, 'c').is_empty());
    assert_eq!(app.input, Some(FilterField::Search));
    key(&mut app, KeyCode::Esc);

    start(&mut app, "sub/");
    for dismiss in [KeyCode::Char('n'), KeyCode::Esc] {
        assert!(key(&mut app, KeyCode::Char('c')).is_empty());
        assert_eq!(
            app.session.cancel_prompt(),
            Some(CancelPrompt { quit: false })
        );
        assert!(key(&mut app, dismiss).is_empty());
        assert!(app.session.cancel_prompt().is_none());
        assert!(app.session.run().active());
    }
    for confirm in [KeyCode::Char('y'), KeyCode::Enter] {
        // A pending quit request is replaced by a plain cancel.
        key(&mut app, KeyCode::Char('q'));
        key(&mut app, KeyCode::Char('y'));
        assert!(app.session.run().quit_after_cancel);
        key(&mut app, KeyCode::Char('c'));
        let effects = key(&mut app, confirm);
        assert!(
            matches!(effects.as_slice(), [Effect::Cancel]),
            "{effects:?}"
        );
        assert!(app.session.cancel_prompt().is_none());
        assert!(!app.session.run().quit_after_cancel);
        assert_eq!(app.notice, "Cancellation requested");
        assert!(
            app.session.run().active(),
            "the run stays active until it finishes"
        );
    }
    // Other keys are ignored while the dialog is open.
    key(&mut app, KeyCode::Char('c'));
    assert!(key(&mut app, KeyCode::Char('q')).is_empty());
    assert_eq!(
        app.session.cancel_prompt(),
        Some(CancelPrompt { quit: false })
    );
    key(&mut app, KeyCode::Esc);
    assert!(ctrl(&mut app, 'c').is_empty());
    assert_eq!(
        app.session.cancel_prompt(),
        Some(CancelPrompt { quit: true })
    );
    let effects = key(&mut app, KeyCode::Char('y'));
    assert!(
        matches!(effects.as_slice(), [Effect::Cancel]),
        "{effects:?}"
    );
    assert!(app.session.run().quit_after_cancel);
    assert_eq!(
        app.notice,
        "Cancelling execution; quit after the process has stopped"
    );
}

#[test]
fn characterize_review_reports_filter_and_plan_errors_but_still_opens() {
    let (_directory, mut app) = small();
    set_field(&mut app, FilterField::Expression, "smoke AND");
    key(&mut app, KeyCode::Char('r'));
    assert!(app.session.review().is_some());
    assert!(app.session.review().unwrap().plan.is_err());
    assert!(
        app.notice
            .starts_with("Fix the filter expression before execution:"),
        "{}",
        app.notice
    );
    // Enter without a preview does nothing.
    assert!(key(&mut app, KeyCode::Enter).is_empty());
    assert!(app.session.review().is_some());
    key(&mut app, KeyCode::Esc);
    assert!(app.session.review().is_none());

    let (_directory, mut app) = small();
    assert_eq!(app.session.scope(), Scope::SelectedMatching);
    key(&mut app, KeyCode::Char('r'));
    assert!(app.session.review().unwrap().plan.is_err());
    assert_eq!(
        app.notice,
        "Execution scope contains zero tests. No process was started"
    );
    // `q` closes the review rather than quitting.
    assert!(key(&mut app, KeyCode::Char('q')).is_empty());
    assert!(app.session.review().is_none());
}

#[test]
fn a_review_is_not_toasted_the_dialog_says_it() {
    let (_directory, mut app) = small();
    command(&mut app, Command::SelectAllMatching);
    key(&mut app, KeyCode::Char('r'));
    assert_eq!(app.notice, "Review 3 tests before starting");
    assert_eq!(app.toast, None, "the dialog counts the tests");
    let screen = screen(&mut app, 120, 35);
    assert!(!screen.contains("before starting"), "{screen}");
}

#[test]
fn characterize_review_scope_cycles_and_updates_the_preview() {
    let (_directory, mut app) = disk(&[("suite.robot", THREE)]);
    for name in ["One", "Two"] {
        app.cursor = row(&app, name).unwrap();
        key(&mut app, KeyCode::Char(' '));
    }
    set_field(&mut app, FilterField::Search, "t");
    key(&mut app, KeyCode::Char('r'));
    assert_eq!(app.session.scope(), Scope::SelectedMatching);
    assert_eq!(preview_names(&app), ["Two"]);
    assert_eq!(app.notice, "Review 1 test before starting");
    let forward = [
        (KeyCode::Right, Scope::Selected, &["One", "Two"][..]),
        (KeyCode::Char('l'), Scope::Matching, &["Three", "Two"][..]),
        (KeyCode::Tab, Scope::Project, &["One", "Three", "Two"][..]),
        (KeyCode::Char('s'), Scope::SelectedMatching, &["Two"][..]),
        (KeyCode::Left, Scope::Project, &["One", "Three", "Two"][..]),
        (KeyCode::Char('h'), Scope::Matching, &["Three", "Two"][..]),
    ];
    for (code, scope, expected) in forward {
        app.dialog_scroll = 5;
        key(&mut app, code);
        assert_eq!(app.session.scope(), scope, "{code:?}");
        assert_eq!(preview_names(&app), expected, "{code:?}");
        assert_eq!(app.dialog_scroll, 0);
    }
    assert_eq!(app.notice, "Review 2 tests before starting");
    // The scope chosen in the review stays after the review closes.
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.session.scope(), Scope::Matching);
    assert!(app.session.review().is_none());
}

#[test]
fn characterize_review_while_active_and_start_clears_review_state() {
    let (_directory, mut app) = disk(&[("suite.robot", THREE)]);
    let suite = app.session.project().suites[0].name.clone();
    start(&mut app, &suite);
    app.show_pane(Pane::Source);
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Char('r'));
    assert_eq!(app.notice, "An execution is already active");
    assert_eq!(app.pane, Pane::Output);
    assert!(app.detail_focus);
    assert!(app.session.review().is_none());
    finish(&mut app, results(vec![]));
    key(&mut app, KeyCode::Tab);
    app.cursor = row(&app, "Two").unwrap();
    key(&mut app, KeyCode::Char('t'));
    assert!(app.session.review().unwrap().target.is_some());
    let plan = started(key(&mut app, KeyCode::Enter));
    assert_eq!(names(&app, &plan.test_ids), ["Two"]);
    assert_eq!(plan.scope, Scope::Selected, "a target runs as a selection");
    assert!(app.session.review().is_none());
    // The session is active once confirmed (ADR 0001 §3), not after launch.
    assert!(app.session.run().active());
    assert!(app.session.selected().is_empty());
}

#[test]
fn characterize_rerun_from_the_output_pane_uses_a_fresh_copy_of_the_last_plan() {
    let (_directory, mut app) = disk(&[("suite.robot", THREE)]);
    app.show_pane(Pane::Output);
    app.notice = "unchanged".into();
    key(&mut app, KeyCode::Char('r'));
    assert_eq!(app.notice, "No previous execution to rerun");
    assert!(app.session.review().is_none());
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Char('a'));
    key(&mut app, KeyCode::Char('r'));
    let last = started(key(&mut app, KeyCode::Enter));
    assert!(app.detail_focus && app.pane == Pane::Output);
    key(&mut app, KeyCode::Char('r'));
    assert_eq!(app.notice, "An execution is already active");
    assert!(app.session.review().is_none());
    finish(&mut app, results(vec![]));
    set_scope(&mut app, Scope::Project);
    app.dialog_scroll = 3;
    let notice = app.notice.clone();
    key(&mut app, KeyCode::Char('r'));
    assert!(app.session.review().is_some());
    let preview = preview(&app);
    assert_ne!(preview.output_dir, last.output_dir);
    assert_eq!(preview.output_dir.parent(), last.output_dir.parent());
    assert_eq!(preview.test_ids, last.test_ids);
    assert_eq!(app.session.scope(), last.scope);
    assert_eq!(app.session.scope(), Scope::SelectedMatching);
    assert_eq!(app.dialog_scroll, 0);
    assert_eq!(app.notice, notice, "the rerun review keeps the notice");
    assert!(app.session.review().unwrap().target.is_none());
    let next = started(key(&mut app, KeyCode::Enter));
    assert_eq!(next.test_ids, last.test_ids);
}

#[test]
fn characterize_rerun_failed_and_run_this_guards() {
    let (_directory, mut app) = small();
    app.notice = "unchanged".into();
    key(&mut app, KeyCode::Char('F'));
    assert_eq!(app.notice, "No uniquely associated failed tests to rerun");
    // One failure is associated, another is not: nothing reruns.
    let failures = || {
        results(vec![
            result("Project.Suite.Test 0", Status::Fail),
            result("Project.Suite.Missing", Status::Fail),
        ])
    };
    start(&mut app, "sub/");
    finish(&mut app, failures());
    assert_eq!(app.session.run().result_by_id.len(), 1);
    app.notice = "unchanged".into();
    key(&mut app, KeyCode::Char('F'));
    assert_eq!(app.notice, "No uniquely associated failed tests to rerun");
    assert!(app.session.review().is_none());
    start(&mut app, "sub/");
    key(&mut app, KeyCode::Char('F'));
    assert_eq!(app.notice, "Wait for the active execution to finish");
    assert!(app.session.review().is_none());
    key(&mut app, KeyCode::Char('t'));
    assert_eq!(app.notice, "Wait for the active execution to finish");
    assert!(app.session.review().is_none());
    finish(&mut app, failures());
    // History has no per-result rerun (ADR 0002 §6): `t` anywhere reviews
    // the explorer's cursor, and Enter in the list views a run.
    app.show_pane(Pane::History);
    app.cursor = row(&app, "Test 0").unwrap();
    key(&mut app, KeyCode::Char('t'));
    let target = app.session.review().unwrap().target.as_ref().unwrap();
    assert_eq!(target.label, "Test 0");
    key(&mut app, KeyCode::Esc);
    start(&mut app, "sub/");
    finish(&mut app, results(vec![]));
    app.show_pane(Pane::History);
    key(&mut app, KeyCode::Enter);
    assert!(app.session.review().is_none());
    assert!(app.session.viewed().is_some());
}

#[test]
fn characterize_run_this_targets_every_test_of_the_node_regardless_of_filters() {
    let (_directory, mut app) = disk(&[("suite.robot", THREE)]);
    set_field(&mut app, FilterField::Search, "t");
    assert_eq!(app.session.matching().len(), 2);
    let suite = app.session.project().suites[0].name.clone();
    app.cursor = row(&app, &suite).unwrap();
    key(&mut app, KeyCode::Char('t'));
    let target = app.session.review().unwrap().target.as_ref().unwrap();
    assert_eq!(target.label, suite);
    assert_eq!(target.ids.len(), 3, "hidden tests of the node are included");
    assert_eq!(preview_names(&app), ["One", "Three", "Two"]);
    key(&mut app, KeyCode::Esc);
    // A filter that hides every row leaves no node to run.
    set_field(&mut app, FilterField::Search, "nothing matches");
    assert!(app.session.tree().visible().is_empty());
    app.notice = "unchanged".into();
    assert_eq!(app.map_key(KeyEvent::from(KeyCode::Char('t'))), []);
    key(&mut app, KeyCode::Char('t'));
    assert!(app.session.review().is_none());
    assert_eq!(app.notice, "unchanged");
    // Directory labels drop their trailing slash.
    let (_directory, mut app) = small();
    app.cursor = 0;
    key(&mut app, KeyCode::Char('t'));
    let target = app.session.review().unwrap().target.as_ref().unwrap();
    assert_eq!(target.label, "sub");
    assert_eq!(target.ids.len(), 3);
}

/// Four tags, the filter popup open.
fn tagged() -> (tempfile::TempDir, App) {
    let (directory, root) = root();
    let mut project = small_project(&root, &NAMES);
    for tag in ["a\"b\\c", "regression", "smoke", "two words"] {
        project.tags.insert(tag.into(), vec![]);
    }
    let mut app = app_for(project);
    key(&mut app, KeyCode::Char('f'));
    (directory, app)
}
#[test]
fn characterize_filter_view_builds_tag_expressions() {
    let (_directory, mut app) = tagged();
    let space = |app: &mut App| {
        key(app, KeyCode::Char(' '));
    };
    let expression = |app: &App| app.session.filter().expression.clone();
    space(&mut app);
    assert_eq!(expression(&app), r#""a\"b\\c""#);
    key(&mut app, KeyCode::Char('&'));
    assert_eq!(expression(&app), r#""a\"b\\c" AND"#);
    key(&mut app, KeyCode::Char('j'));
    space(&mut app);
    assert_eq!(expression(&app), r#""a\"b\\c" AND "regression""#);
    key(&mut app, KeyCode::Char('|'));
    key(&mut app, KeyCode::Char('!'));
    key(&mut app, KeyCode::Char('j'));
    space(&mut app);
    let built = r#""a\"b\\c" AND "regression" OR NOT "smoke""#;
    assert_eq!(expression(&app), built);
    assert!(app.session.filter_error().is_none());
    space(&mut app);
    assert_eq!(expression(&app), format!(r#"{built} AND "smoke""#));
    key(&mut app, KeyCode::Backspace);
    assert_eq!(expression(&app), format!("{built} AND"));
    key(&mut app, KeyCode::Backspace);
    assert_eq!(expression(&app), built);
    key(&mut app, KeyCode::Backspace);
    key(&mut app, KeyCode::Backspace);
    assert_eq!(expression(&app), r#""a\"b\\c" AND "regression" OR"#);
    assert!(app.session.filter_error().is_some());
    key(&mut app, KeyCode::Char('('));
    space(&mut app);
    key(&mut app, KeyCode::Char(')'));
    assert_eq!(
        expression(&app),
        r#""a\"b\\c" AND "regression" OR ( "smoke" )"#
    );
    assert!(app.session.filter_error().is_none());

    // Operators on an empty expression have no leading space.
    set_field(&mut app, FilterField::Expression, "");
    key(&mut app, KeyCode::Char('('));
    assert_eq!(expression(&app), "(");
    space(&mut app);
    assert_eq!(expression(&app), r#"( "smoke""#);
    // Backspace removes the last space-separated word, even inside quotes.
    key(&mut app, KeyCode::Char('j'));
    space(&mut app);
    assert_eq!(expression(&app), r#"( "smoke" AND "two words""#);
    key(&mut app, KeyCode::Backspace);
    assert_eq!(expression(&app), r#"( "smoke" AND "two"#);
    assert!(app.session.filter_error().is_some());
    key(&mut app, KeyCode::Backspace);
    key(&mut app, KeyCode::Backspace);
    key(&mut app, KeyCode::Backspace);
    assert_eq!(expression(&app), "(");
    key(&mut app, KeyCode::Backspace);
    assert_eq!(expression(&app), "");
    key(&mut app, KeyCode::Backspace);
    assert_eq!(expression(&app), "");

    // The operator check is a case-sensitive suffix test on the raw text.
    app.tag_cursor = 2;
    set_field(&mut app, FilterField::Expression, "BRAND");
    space(&mut app);
    assert_eq!(expression(&app), r#"BRAND "smoke""#);
    assert!(app.session.filter_error().is_some());
    set_field(&mut app, FilterField::Expression, "smoke and");
    space(&mut app);
    assert_eq!(expression(&app), r#"smoke and AND "smoke""#);
    assert!(app.session.filter_error().is_some());
    // A cursor past the last tag adds nothing.
    app.tag_cursor = 99;
    set_field(&mut app, FilterField::Expression, "smoke");
    assert_eq!(app.map_key(KeyEvent::from(KeyCode::Char(' '))), []);
    space(&mut app);
    assert_eq!(expression(&app), "smoke");
}

#[test]
fn characterize_filter_view_fields_reset_and_clear() {
    let (_directory, mut app) = tagged();
    for (code, field) in [
        (KeyCode::Tab, Some(FilterField::Search)),
        (KeyCode::Tab, Some(FilterField::Suite)),
        (KeyCode::Tab, Some(FilterField::Directory)),
        (KeyCode::Tab, Some(FilterField::Expression)),
        (KeyCode::Tab, None),
        (KeyCode::BackTab, Some(FilterField::Search)),
    ] {
        key(&mut app, code);
        assert_eq!(app.input, field, "{code:?}");
    }
    // BackTab inside a field is ignored.
    key(&mut app, KeyCode::BackTab);
    assert_eq!(app.input, Some(FilterField::Search));
    key(&mut app, KeyCode::Esc);
    for (open, field, text) in [
        ('/', FilterField::Search, "te"),
        ('s', FilterField::Suite, "su"),
        ('d', FilterField::Directory, "sub"),
        ('e', FilterField::Expression, "x"),
    ] {
        key(&mut app, KeyCode::Char(open));
        assert_eq!(app.input, Some(field));
        typing(&mut app, text);
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.input, None);
        assert_eq!(app.view, View::Filters);
    }
    let fields = |app: &App| {
        let f = app.session.filter();
        [
            f.search.clone(),
            f.suite.clone(),
            f.directory.clone(),
            f.expression.clone(),
        ]
    };
    assert_eq!(fields(&app), ["te", "su", "sub", "x"]);
    // Ctrl+U clears only the focused field.
    key(&mut app, KeyCode::Char('s'));
    assert!(ctrl(&mut app, 'u').is_empty());
    assert_eq!(fields(&app), ["te", "", "sub", "x"]);
    // Backspace inside a field removes one character.
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Char('d'));
    key(&mut app, KeyCode::Backspace);
    assert_eq!(app.session.filter().directory, "su");
    key(&mut app, KeyCode::Esc);
    // `u` outside a field resets all four fields.
    key(&mut app, KeyCode::Char('u'));
    assert_eq!(fields(&app), ["", "", "", ""]);
    assert!(app.session.filter_error().is_none());
    assert_eq!(app.session.matching().len(), 3);
    assert_eq!(app.view, View::Filters);
}

#[test]
fn characterize_output_is_sanitized_truncated_and_bounded() {
    let (_directory, mut app) = small();
    let output = |app: &mut App, stderr, line: String| {
        assert!(event(app, CoreEvent::Output { stderr, line }).is_empty());
    };
    output(&mut app, false, "a\u{1b}[31mb\tc\r\u{7}\u{85}d".into());
    let logs = |app: &App| app.session.run().logs.clone();
    assert_eq!(
        logs(&app).back().unwrap(),
        &(false, "a[31mb\tcd".to_owned())
    );
    output(&mut app, true, "é".repeat(5000));
    let (stderr, line) = logs(&app).back().unwrap().clone();
    assert!(stderr);
    assert_eq!(line.chars().count(), 4096);
    // Two lines are already kept; the newest 5000 of 5005 start at line 3.
    for i in 0..5003 {
        output(&mut app, false, format!("line {i}"));
    }
    assert_eq!(logs(&app).len(), 5000);
    assert_eq!(logs(&app).front().unwrap().1, "line 3");
    assert_eq!(logs(&app).back().unwrap().1, "line 5002");
}

#[test]
fn characterize_only_active_stdout_feeds_live_status() {
    let status_line = "Test 0 :: something                 | PASS |";
    let (_directory, mut app) = small();
    start(&mut app, "sub/");
    console(&mut app, true, &SUITE_HEADER);
    console(&mut app, true, &[status_line]);
    let run = app.session.run();
    assert!(run.live.is_empty(), "stderr never reports progress");
    assert_eq!(app.session.running_test(), None, "stderr opens no suite");
    assert_eq!(run.logs.len(), 4);
    assert!(run.logs.iter().all(|(stderr, _)| *stderr));
    assert!(app.flashes.is_empty());

    let (_directory, mut app) = small();
    console(&mut app, false, &SUITE_HEADER);
    console(&mut app, false, &[status_line]);
    assert!(
        app.session.run().live.is_empty(),
        "inactive output reports no progress"
    );
    assert!(app.flashes.is_empty());
    // Plan only Test 0 and Test 2.
    for key in ["id0", "id2"] {
        let key = key.to_owned();
        command(&mut app, Command::ToggleSelection { key });
    }
    key(&mut app, KeyCode::Char('r'));
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.session.run().planned, ids(&["id0", "id2"]));
    // The tracker saw nothing while inactive, so a later status line has no suite.
    console(&mut app, false, &[status_line]);
    assert!(app.session.run().live.is_empty());
    console(&mut app, false, &SUITE_HEADER);
    console(&mut app, false, &[status_line]);
    assert_eq!(app.session.run().live.get("id0"), Some(&Status::Pass));
    assert!(app.flash("id0").is_some());
    // Unplanned tests are never marked.
    console(
        &mut app,
        false,
        &["Test 1                              | FAIL |"],
    );
    assert!(!app.session.run().live.contains_key("id1"));
    assert!(!app.flashes.contains_key("id1"));
}

#[test]
fn characterize_progress_status_selection_scope_and_running_test() {
    let (_directory, mut app) = small();
    start(&mut app, "sub/");
    console(&mut app, false, &SUITE_HEADER);
    console(
        &mut app,
        false,
        &[
            "Test 0                              | PASS |",
            "Test 1                              | FAIL |",
        ],
    );
    let session = &app.session;
    assert_eq!(
        session.progress(),
        (1, 1, 0, 3),
        "active counts live statuses"
    );
    assert_eq!(session.status_of(0), Some(Status::Pass), "live status");
    assert_eq!(session.status_of(1), Some(Status::Fail));
    assert_eq!(session.status_of(2), None);
    finish(
        &mut app,
        results(vec![result("Project.Suite.Test 2", Status::Skip)]),
    );
    assert_eq!(
        app.session.progress(),
        (0, 0, 1, 1),
        "finished counts results"
    );
    start(&mut app, "sub/");
    finish(
        &mut app,
        results(vec![
            result("Project.Suite.Test 2", Status::Skip),
            result("Project.Suite.Test 0", Status::Pass),
        ]),
    );
    assert_eq!(app.session.progress(), (1, 0, 1, 2));
    start(&mut app, "sub/");
    finish(&mut app, results(vec![]));
    assert_eq!(
        app.session.progress(),
        (0, 0, 0, 3),
        "no results: planned count"
    );

    start(&mut app, "sub/");
    finish(
        &mut app,
        results(vec![result("Project.Suite.Test 0", Status::Fail)]),
    );
    assert_eq!(
        app.session.status_of(0),
        Some(Status::Fail),
        "final result wins"
    );
    assert_eq!(
        app.session.status_of(1),
        None,
        "live statuses end with the run"
    );
    assert_eq!(app.session.status_of(2), None);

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
        set_scope(&mut app, scope);
        key(&mut app, KeyCode::Tab);
        app.detail_focus = false;
        key(&mut app, KeyCode::Char('u'));
        if selected {
            app.cursor = row(&app, "Test 0").unwrap();
            key(&mut app, KeyCode::Char(' '));
        }
        assert_eq!(
            app.session.selection_scoped(),
            expected,
            "{scope:?} {selected}"
        );
    }

    let (_directory, mut app) = small();
    for key in ["id0", "id1"] {
        let key = key.to_owned();
        command(&mut app, Command::ToggleSelection { key });
    }
    assert_eq!(app.session.running_test(), None);
    key(&mut app, KeyCode::Char('r'));
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.session.running_test(), None, "no suite seen yet");
    console(&mut app, false, &SUITE_HEADER);
    assert_eq!(app.session.running_test(), Some(0));
    event(&mut app, CoreEvent::RunLost);
    assert_eq!(app.notice, "Execution task ended unexpectedly");
    assert_eq!(app.session.running_test(), None, "never while inactive");
    command(&mut app, Command::ReviewSelection);
    command(&mut app, Command::ConfirmRun);
    console(&mut app, false, &SUITE_HEADER);
    console(
        &mut app,
        false,
        &[
            "Test 0                              | PASS |",
            "Test 1                              | PASS |",
        ],
    );
    assert_eq!(
        app.session.running_test(),
        None,
        "every planned test reported"
    );
}

#[test]
fn characterize_ambiguous_console_names_mark_tests_in_run_order() {
    // Robot refuses to plan duplicate names, so they arrive by a refresh
    // that lands during the run.
    let duplicate =
        |app: &App| small_project(&app.session.project().root, &["Test 0", "Test 0", "Test 2"]);
    let line = "Test 0                              | PASS |";
    let (_directory, mut app) = small();
    start(&mut app, "sub/");
    let project = duplicate(&app);
    event(&mut app, CoreEvent::Refreshed(project));
    console(&mut app, false, &SUITE_HEADER);
    assert_eq!(app.session.running_test(), Some(0));
    // Robot runs a suite's tests in order: the first unmarked one ended.
    console(&mut app, false, &[line]);
    assert_eq!(
        app.session.run().live,
        HashMap::from([("id0".into(), Status::Pass)])
    );
    assert!(app.flash("id0").is_some());
    assert_eq!(app.session.running_test(), Some(1));
    // With only one of them planned the name is unique again.
    let (_directory, mut app) = small();
    start(&mut app, "Test 1");
    let project = duplicate(&app);
    event(&mut app, CoreEvent::Refreshed(project));
    console(&mut app, false, &SUITE_HEADER);
    console(&mut app, false, &[line]);
    assert_eq!(
        app.session.run().live,
        HashMap::from([("id1".into(), Status::Pass)])
    );
    assert!(app.flash("id1").is_some());
}

#[test]
fn characterize_start_state_resets_the_previous_run() {
    let (_directory, mut app) = small();
    command(&mut app, Command::ToggleSelection { key: "id1".into() });
    set_scope(&mut app, Scope::Matching);
    start(&mut app, "sub/");
    console(&mut app, false, &["old"]);
    key(&mut app, KeyCode::Char('q'));
    key(&mut app, KeyCode::Enter);
    let effects = event(
        &mut app,
        CoreEvent::Finished {
            code: Some(1),
            cancelled: true,
            elapsed: Duration::from_secs(9),
            results: results(vec![result("Project.Suite.Test 0", Status::Fail)]),
        },
    );
    assert!(matches!(effects.as_slice(), [Effect::Exit]), "{effects:?}");
    assert_eq!(app.session.run().result_by_id.len(), 1);
    app.history.cursor = 1;
    app.history.detail_scroll = 2;
    app.log_scroll = 3;
    app.follow_output = false;
    app.flashes
        .insert("id0".into(), (Status::Pass, Instant::now()));
    app.finished_at = Some(Instant::now());
    command(&mut app, Command::ReviewNode { key: "id0".into() });
    assert!(app.session.review().unwrap().target.is_some());
    app.view = View::Help;
    app.pane = Pane::History;
    app.detail_focus = false;
    let plan = started(key(&mut app, KeyCode::Enter));
    let run = app.session.run();
    assert!(run.results.is_empty() && run.result_by_id.is_empty());
    assert_eq!(run.result_error, None);
    assert_eq!((app.history.cursor, app.history.detail_scroll), (0, 0));
    assert!(run.logs.is_empty());
    assert_eq!(app.log_scroll, 0);
    assert!(app.follow_output);
    assert!(run.live.is_empty() && app.flashes.is_empty());
    assert_eq!(run.exit_code, None);
    assert!(!run.cancelled && !run.quit_after_cancel);
    assert!(app.session.review().is_none() && app.finished_at.is_none());
    assert_eq!(run.elapsed, Duration::ZERO);
    assert!(run.started.is_some());
    assert_eq!(run.planned, ids(&["id0"]));
    assert!(run.active());
    assert_eq!(run.last_plan.as_ref().unwrap().output_dir, plan.output_dir);
    assert_eq!(app.view, View::Explorer);
    assert_eq!(app.pane, Pane::Output);
    assert!(app.detail_focus);
    assert!(app.session.cancel_prompt().is_none());
    // The start notice is replaced at once by the launch notice.
    assert_eq!(app.notice, "Checking Robot Framework environment…");
    // The selection and browsing scope are not touched.
    assert_eq!(app.session.selected(), &ids(&["id1"]));
    assert_eq!(app.session.scope(), Scope::Matching);
    assert_eq!(app.session.progress(), (0, 0, 0, 1));
}

#[test]
fn characterize_tree_navigation_expansion_and_selection() {
    let mut app = families();
    let visible = |app: &App| app.session.tree().visible().len();
    // Rows: T01, three tests, T02, two tests.
    app.cursor = 2;
    key(&mut app, KeyCode::Char('h'));
    assert_eq!(app.cursor, 0, "h on a test moves to its parent");
    key(&mut app, KeyCode::Left);
    assert_eq!(visible(&app), 4, "Left collapses an expanded group");
    assert_eq!(app.cursor, 0);
    key(&mut app, KeyCode::Left);
    assert_eq!(app.cursor, 0, "a collapsed root has no parent row");
    key(&mut app, KeyCode::Enter);
    assert_eq!(visible(&app), 7, "Enter expands a group");
    key(&mut app, KeyCode::Enter);
    assert_eq!(visible(&app), 4, "Enter collapses it again");
    key(&mut app, KeyCode::Char('l'));
    assert_eq!(visible(&app), 7);
    key(&mut app, KeyCode::Char('G'));
    assert_eq!(app.cursor, 6);
    key(&mut app, KeyCode::Char('g'));
    assert_eq!(app.cursor, 0);
    key(&mut app, KeyCode::End);
    assert_eq!(app.cursor, 6);
    key(&mut app, KeyCode::Home);
    assert_eq!(app.cursor, 0);
    app.cursor = 1;
    app.show_pane(Pane::Output);
    key(&mut app, KeyCode::Esc);
    assert!(!app.detail_focus);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pane, Pane::Source, "Enter on a test shows its source");
    assert!(app.detail_focus);
    assert_eq!(visible(&app), 7);
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.notice, "1 selected · 1 selected matching filters");

    let (_directory, mut app) = small();
    set_field(&mut app, FilterField::Search, "0");
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.session.selected(), &ids(&["id0"]));
    key(&mut app, KeyCode::Char('u'));
    assert!(app.session.selected().is_empty());
    // Space on a group selects its hidden, non-matching tests as well.
    app.cursor = 0;
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.session.selected().len(), 3);
    assert_eq!(app.notice, "3 selected · 1 selected matching filters");
    key(&mut app, KeyCode::Char(' '));
    assert!(app.session.selected().is_empty());
    assert_eq!(app.notice, "0 selected · 0 selected matching filters");
}

#[test]
fn characterize_initial_filter_narrows_the_tree_and_invalid_keeps_matches() {
    let (_directory, root) = root();
    let mut project = small_project(&root, &NAMES);
    project.tests[1].tags = vec!["smoke".into()];
    project.tests[2].tags = vec!["smoke".into()];
    let app = app_for(project.clone());
    assert_eq!(app.session.tree().visible().len(), 5);
    // `run_with_filter` opens the session with the command-line filter.
    let filter = Filter {
        search: "test".into(),
        expression: "smoke".into(),
        ..Filter::default()
    };
    let mut app = App::new(Session::with_filter(
        project,
        Config::default(),
        true,
        filter,
    ));
    assert_eq!(app.session.matching(), [1, 2]);
    assert_eq!(app.session.filter_error(), None);
    assert_eq!(app.session.tree().visible().len(), 4);
    assert_eq!(app.cursor, 0);
    set_field(&mut app, FilterField::Search, "2");
    assert_eq!(app.session.matching(), [2]);
    let visible = app.session.tree().visible().to_vec();
    set_field(&mut app, FilterField::Expression, "smoke AND");
    assert!(app.session.filter_error().is_some());
    assert_eq!(
        app.session.matching(),
        [2],
        "the last valid matches are kept"
    );
    assert_eq!(app.session.tree().visible(), visible);
    assert_eq!(app.session.filter().expression, "smoke AND");
    // The stale compiled filter still drives planning-related counts.
    assert_eq!(app.session.compiled().expression_source(), "smoke");
}

// ---- front-end only (ADR 0001 §4 view state; Gate 3 "CLI keymap" items) ----

#[test]
fn notice_text_words_every_notice_like_the_pre_core_tui() {
    let cases = [
        (
            Notice::SelectionChanged {
                selected: 3,
                selected_matching: 1,
            },
            "3 selected · 1 selected matching filters",
        ),
        (
            Notice::CollapsedAll,
            "Collapsed every group · + expands them again",
        ),
        (Notice::ExpandedAll, "Expanded every group"),
        (
            Notice::FiltersApplied {
                matching: 4,
                selected_matching: 2,
            },
            "Filters applied · 4 matching · 2 selected matches",
        ),
        (Notice::FiltersCancelled, "Filter changes cancelled"),
        (
            Notice::FilterInvalidForApply,
            "Fix the filter expression before applying",
        ),
        (Notice::Review { tests: 1 }, "Review 1 test before starting"),
        (
            Notice::Review { tests: 2 },
            "Review 2 tests before starting",
        ),
        (
            Notice::FilterInvalidForRun {
                error: "bad".into(),
            },
            "Fix the filter expression before execution: bad",
        ),
        (
            Notice::PlanFailed {
                error: "Execution scope contains zero tests. No process was started".into(),
            },
            "Execution scope contains zero tests. No process was started",
        ),
        (Notice::RunAlreadyActive, "An execution is already active"),
        (
            Notice::WaitForActiveRun,
            "Wait for the active execution to finish",
        ),
        (
            Notice::NothingToRun {
                label: "Suite".into(),
            },
            "Nothing to run for Suite",
        ),
        (Notice::NoResultToRerun, "No result to rerun"),
        (
            Notice::ResultNotAssociated {
                label: "Missing".into(),
            },
            "Missing is not uniquely associated with a source test",
        ),
        (
            Notice::NoFailuresToRerun,
            "No uniquely associated failed tests to rerun",
        ),
        (Notice::NoPreviousRun, "No previous execution to rerun"),
        (Notice::Launching, "Checking Robot Framework environment…"),
        (
            Notice::Cancelling { quit: true },
            "Cancelling execution; quit after the process has stopped",
        ),
        (Notice::Cancelling { quit: false }, "Cancellation requested"),
        (
            Notice::CancelFailed {
                error: "no group".into(),
            },
            "Cancellation failed: no group",
        ),
        (
            Notice::StartFailed {
                error: "robot: not found".into(),
            },
            "Cannot start execution: robot: not found",
        ),
        (Notice::StartCancelled, "Execution startup cancelled"),
        (
            Notice::StartLost,
            "Execution startup task ended unexpectedly",
        ),
        (Notice::RunLost, "Execution task ended unexpectedly"),
        (
            Notice::RunFinished(RunOutcome::Cancelled),
            "Execution cancelled. Partial artifacts may be incomplete.",
        ),
        (
            Notice::RunFinished(RunOutcome::ReconciliationFailed),
            "Execution ended; result reconciliation failed. See execution output.",
        ),
        (
            Notice::RunFinished(RunOutcome::Failures),
            "Run failed · F reruns failures · H history",
        ),
        (
            Notice::RunFinished(RunOutcome::Passed),
            "Run passed · H history",
        ),
        (Notice::Refreshing, "Refreshing project…"),
        (
            Notice::Refreshed {
                tests: 11,
                elapsed: Duration::from_micros(2_400),
            },
            "Refreshed 11 tests in 2ms",
        ),
        (
            Notice::Refreshed {
                tests: 3,
                elapsed: Duration::from_millis(1_500),
            },
            "Refreshed 3 tests in 2s",
        ),
        (
            Notice::RefreshFailed {
                error: "gone: No such file".into(),
            },
            "Refresh failed: gone: No such file",
        ),
    ];
    for (notice, text) in cases {
        assert_eq!(notice_text(&notice), text, "{notice:?}");
    }
    let (_directory, app) = small();
    assert_eq!(
        app.notice,
        "Select tests with Space · r reviews a run · ? shows help"
    );
}

#[test]
fn apply_returns_only_engine_work_and_exit() {
    let (_directory, mut app) = small();
    // R refreshes the project and rescans the run history.
    let effects = key(&mut app, KeyCode::Char('R'));
    assert!(
        matches!(
            effects.as_slice(),
            [Effect::Refresh { .. }, Effect::ScanHistory { .. }]
        ),
        "{effects:?}"
    );
    key(&mut app, KeyCode::Char('a'));
    key(&mut app, KeyCode::Char('r'));
    // RunStarted and Notify(Launching) are handled here, Start goes on.
    let effects = key(&mut app, KeyCode::Enter);
    assert!(
        matches!(effects.as_slice(), [Effect::Start(_)]),
        "{effects:?}"
    );
    let effects = key(&mut app, KeyCode::Char('c'));
    assert!(effects.is_empty());
    assert!(matches!(
        key(&mut app, KeyCode::Enter).as_slice(),
        [Effect::Cancel]
    ));
    // A run that cannot start ends with a notice, not RunEnded.
    let effects = event(
        &mut app,
        CoreEvent::StartFailed {
            error: "boom".into(),
        },
    );
    assert!(effects.is_empty());
    assert_eq!(app.notice, "Cannot start execution: boom");
    assert!(app.finished_at.is_none());
    assert!(matches!(
        key(&mut app, KeyCode::Char('q')).as_slice(),
        [Effect::Exit]
    ));
}

#[test]
fn run_effects_reset_per_run_view_state_and_show_the_output() {
    let (_directory, mut app) = small();
    // A review while a run is active shows its output instead.
    start(&mut app, "sub/");
    app.show_pane(Pane::History);
    app.detail_focus = false;
    app.view = View::Help;
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Char('r'));
    assert_eq!((app.pane, app.detail_focus), (Pane::Output, true));
    assert_eq!(app.notice, "An execution is already active");
    // RunEnded resets result navigation and marks the verdict as fresh.
    app.history.cursor = 2;
    app.history.detail_scroll = 3;
    let before = Instant::now();
    finish(&mut app, results(vec![]));
    assert_eq!((app.history.cursor, app.history.detail_scroll), (0, 0));
    assert!(app.finished_at.is_some_and(|at| at >= before));
    // A new run clears it; a lost run ends without a verdict.
    start(&mut app, "sub/");
    assert_eq!(app.finished_at, None);
    event(&mut app, CoreEvent::RunLost);
    assert_eq!(app.finished_at, None);
    assert!(!app.animating());
}

#[test]
fn release_events_are_ignored() {
    let (_directory, mut app) = small();
    let mut release = KeyEvent::from(KeyCode::Char('a'));
    release.kind = KeyEventKind::Release;
    assert_eq!(app.map_key(release), []);
    release.code = KeyCode::Char('q');
    assert_eq!(app.map_key(release), []);
}

#[test]
fn expansion_keys_reset_the_inspector_even_when_nothing_is_rebuilt() {
    let mut app = families();
    let generation = |app: &App| app.session.tree().generation();
    // `l` on a group that is already open (ADR 0001 §11).
    app.cursor = 0;
    app.source_scroll = 4;
    let before = generation(&app);
    key(&mut app, KeyCode::Char('l'));
    assert_eq!(generation(&app), before, "nothing was rebuilt");
    assert_eq!(app.source_scroll, 0);
    // `+` with everything expanded, `-` with everything collapsed.
    app.source_scroll = 4;
    key(&mut app, KeyCode::Char('+'));
    assert_eq!(app.source_scroll, 0);
    key(&mut app, KeyCode::Char('-'));
    let before = generation(&app);
    app.source_scroll = 4;
    key(&mut app, KeyCode::Char('-'));
    assert_eq!(generation(&app), before);
    assert_eq!(app.source_scroll, 0);
    assert_eq!(app.notice, "Collapsed every group · + expands them again");
    // Enter on a group rebuilds; on a test it only shows the source.
    app.source_scroll = 4;
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.source_scroll, 0);
    app.cursor = 1;
    app.detail_focus = false;
    app.source_scroll = 4;
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.pane, Pane::Source);
    assert_eq!(app.source_scroll, 4);
    // `h` on a test moves to its parent and resets the inspector.
    app.detail_focus = false;
    key(&mut app, KeyCode::Char('h'));
    assert_eq!((app.cursor, app.source_scroll), (0, 0));
}

#[test]
fn rebuilds_keep_the_focused_row_and_reset_the_inspector() {
    let (_directory, mut app) = small();
    app.cursor = row(&app, "Test 2").unwrap();
    app.source_scroll = 5;
    // Filtering keeps the cursor on the same test at its new row.
    set_field(&mut app, FilterField::Search, "2");
    assert_eq!(app.current_node().unwrap().label, "Test 2");
    assert_eq!(app.cursor, 2);
    assert_eq!(app.source_scroll, 0);
    // A test that disappears leaves the cursor clamped to the rows.
    app.source_scroll = 5;
    set_field(&mut app, FilterField::Search, "nothing");
    assert_eq!(app.cursor, 0);
    assert_eq!(app.source_scroll, 0);
    // An invalid draft rebuilds nothing, so the inspector keeps its place.
    set_field(&mut app, FilterField::Search, "");
    app.source_scroll = 5;
    set_field(&mut app, FilterField::Expression, "a AND");
    assert_eq!(app.source_scroll, 5);
    // A refresh rebuilds as well.
    app.cursor = row(&app, "Test 1").unwrap();
    let project = small_project(&app.session.project().root.clone(), &["Test 1"]);
    set_field(&mut app, FilterField::Expression, "");
    event(&mut app, CoreEvent::Refreshed(project));
    assert_eq!(app.current_node().unwrap().label, "Test 1");
    assert_eq!(app.source_scroll, 0);
}

#[test]
fn dialog_scroll_moves_in_a_review_and_resets_when_one_opens() {
    let (_directory, mut app) = small();
    key(&mut app, KeyCode::Char('a'));
    app.dialog_scroll = 7;
    key(&mut app, KeyCode::Char('r'));
    assert_eq!(app.dialog_scroll, 0, "a new review starts at the top");
    for (code, scroll) in [
        (KeyCode::Char('j'), 1),
        (KeyCode::Down, 2),
        (KeyCode::PageDown, 17),
        (KeyCode::Char('k'), 16),
        (KeyCode::Up, 15),
        (KeyCode::PageUp, 0),
        (KeyCode::PageUp, 0),
    ] {
        assert!(key(&mut app, code).is_empty());
        assert_eq!(app.dialog_scroll, scroll, "{code:?}");
    }
    // A target review keeps its scroll on scope keys: the scope is fixed.
    key(&mut app, KeyCode::Esc);
    app.cursor = row(&app, "Test 1").unwrap();
    key(&mut app, KeyCode::Char('t'));
    app.dialog_scroll = 3;
    for code in [
        KeyCode::Left,
        KeyCode::Right,
        KeyCode::Tab,
        KeyCode::Char('s'),
    ] {
        assert_eq!(app.map_key(KeyEvent::from(code)), []);
    }
    assert_eq!(app.dialog_scroll, 3);
    for (code, pane) in [
        ('F', Pane::Source),
        ('t', Pane::Source),
        ('r', Pane::Output),
    ] {
        key(&mut app, KeyCode::Esc);
        app.show_pane(pane);
        app.dialog_scroll = 9;
        key(&mut app, KeyCode::Char(code));
        assert_eq!(app.dialog_scroll, 0, "{code}");
    }
}

#[test]
fn pane_keys_scroll_the_focused_pane() {
    let (_directory, mut app) = small();
    // Source: line scrolling, Home/End.
    app.cursor = row(&app, "Test 0").unwrap();
    app.show_pane(Pane::Source);
    for (code, scroll) in [
        (KeyCode::Char('j'), 1),
        (KeyCode::PageDown, 13),
        (KeyCode::Char('k'), 12),
        (KeyCode::PageUp, 0),
        // The bottom; drawing clamps it to the last screenful.
        (KeyCode::End, 65535),
        (KeyCode::Char('g'), 0),
        (KeyCode::Char('G'), 65535),
        (KeyCode::Home, 0),
    ] {
        key(&mut app, code);
        assert_eq!(app.source_scroll, scroll, "{code:?}");
    }
    assert_eq!(app.cursor, row(&app, "Test 0").unwrap(), "the tree stays");
    // Output: scrolling back pauses following, End follows again.
    for i in 0..30 {
        console(&mut app, false, &[&format!("line {i}")]);
    }
    app.show_pane(Pane::Output);
    for (code, scroll, follow) in [
        (KeyCode::Char('k'), 1, false),
        (KeyCode::PageUp, 13, false),
        (KeyCode::Char('j'), 12, false),
        (KeyCode::PageDown, 0, true),
        (KeyCode::Home, 29, false),
        (KeyCode::Up, 29, false),
        (KeyCode::End, 0, true),
        (KeyCode::Char('g'), 29, false),
        (KeyCode::Char('G'), 0, true),
    ] {
        key(&mut app, code);
        assert_eq!(
            (app.log_scroll, app.follow_output),
            (scroll, follow),
            "{code:?}"
        );
    }
    // History: the list moves over runs, the detail scrolls.
    for _ in 0..3 {
        start(&mut app, "sub/");
        finish(
            &mut app,
            results(
                NAMES
                    .iter()
                    .map(|name| result(&format!("Project.Suite.{name}"), Status::Pass))
                    .collect(),
            ),
        );
    }
    app.show_pane(Pane::History);
    for (code, cursor, scroll) in [
        (KeyCode::PageDown, 0, 0),
        (KeyCode::Char('j'), 1, 0),
        (KeyCode::Down, 2, 0),
        (KeyCode::Down, 2, 0),
        (KeyCode::Home, 0, 0),
        (KeyCode::End, 2, 0),
        (KeyCode::Char('k'), 1, 0),
        (KeyCode::Up, 0, 0),
        (KeyCode::Char('l'), 0, 0),
        (KeyCode::PageDown, 0, 12),
        (KeyCode::Char('j'), 0, 13),
        (KeyCode::PageUp, 0, 1),
        (KeyCode::Up, 0, 0),
        (KeyCode::Char('h'), 0, 0),
        (KeyCode::Char('j'), 1, 0),
    ] {
        key(&mut app, code);
        assert_eq!(
            (app.history.cursor, app.history.detail_scroll),
            (cursor, scroll),
            "{code:?}"
        );
    }
}

#[test]
fn help_scrolls_and_closes_and_tree_paging_clamps() {
    let (_directory, mut app) = small();
    key(&mut app, KeyCode::Char('?'));
    assert_eq!((app.view, app.help_scroll), (View::Help, 0));
    for (code, scroll) in [
        (KeyCode::Char('j'), 1),
        (KeyCode::Down, 2),
        (KeyCode::PageDown, 14),
        (KeyCode::Char('k'), 13),
        (KeyCode::PageUp, 1),
        (KeyCode::Up, 0),
        // The bottom; drawing clamps it to the last screenful.
        (KeyCode::End, 65535),
        (KeyCode::Home, 0),
        (KeyCode::Char('G'), 65535),
        (KeyCode::Char('g'), 0),
    ] {
        key(&mut app, code);
        assert_eq!(app.help_scroll, scroll, "{code:?}");
    }
    key(&mut app, KeyCode::Esc);
    for close in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('?')] {
        app.help_scroll = 3;
        key(&mut app, KeyCode::Char('?'));
        assert_eq!(app.help_scroll, 0, "help opens at the top");
        key(&mut app, close);
        assert_eq!(app.view, View::Explorer, "{close:?}");
    }
    app.source_scroll = 2;
    key(&mut app, KeyCode::PageDown);
    assert_eq!((app.cursor, app.source_scroll), (4, 0));
    key(&mut app, KeyCode::PageUp);
    assert_eq!(app.cursor, 0);
    key(&mut app, KeyCode::Char('k'));
    assert_eq!(app.cursor, 0);
}

#[test]
fn search_field_edits_the_applied_filter_without_a_draft() {
    let (_directory, mut app) = small();
    assert_eq!(
        app.map_key(KeyEvent::from(KeyCode::Char('/'))),
        [],
        "focusing the field sends nothing"
    );
    assert_eq!(app.input, Some(FilterField::Search));
    let typed = app.map_key(KeyEvent::from(KeyCode::Char('2')));
    assert_eq!(
        typed,
        [Command::SetFilterField {
            field: FilterField::Search,
            value: "2".into()
        }]
    );
    app.apply(typed, Instant::now());
    // Control and Alt chords are not text; Tab only cycles inside the popup.
    for chord in [
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT),
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL),
        KeyEvent::from(KeyCode::Tab),
    ] {
        assert_eq!(app.map_key(chord), []);
        assert_eq!(app.input, Some(FilterField::Search));
    }
    assert!(!app.session.editing_filter());
    assert_eq!(app.session.matching().len(), 1);
    // Outside the popup Ctrl+Enter only finishes the field, like Enter.
    let apply = KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL);
    assert_eq!(app.map_key(apply), []);
    assert_eq!((app.input, app.view), (None, View::Explorer));
    key(&mut app, KeyCode::Char('/'));
    key(&mut app, KeyCode::Enter);
    assert_eq!((app.input, app.view), (None, View::Explorer));
    assert_eq!(app.session.filter().search, "2");
}

// ---- escape sequences: notification and clipboard ----

/// The bytes the event loop writes for the queued sequences.
fn written(app: &mut App) -> Vec<u8> {
    let mut out = vec![];
    crate::ui::write_escapes(&mut out, &mut app.escapes).unwrap();
    assert!(app.escapes.is_empty(), "written once");
    out
}
/// Run `sub/` to the end with these statuses for Test 0, 1, 2.
fn finish_with(app: &mut App, statuses: [Status; 3]) {
    start(app, "sub/");
    let tests = (NAMES.iter().zip(statuses))
        .map(|(name, status)| result(&format!("Project.Suite.{name}"), status))
        .collect();
    finish(app, results(tests));
}

#[test]
fn a_finished_run_rings_or_notifies_only_as_configured() {
    use crate::config::Notify;
    let (pass, fail) = (Status::Pass, Status::Fail);
    for (notify, statuses, bytes) in [
        (Notify::Off, [pass, fail, pass], &b""[..]),
        (Notify::Bell, [pass, fail, pass], b"\x07"),
        (
            Notify::Osc,
            [pass, fail, pass],
            "\x1b]9;robotrun: FAILED · ✓2 ✗1\x07".as_bytes(),
        ),
        (
            Notify::Osc,
            [pass, pass, pass],
            "\x1b]9;robotrun: PASSED · ✓3\x07".as_bytes(),
        ),
    ] {
        let (_directory, mut app) = small();
        app.tui.notify = notify;
        start(&mut app, "sub/");
        assert!(app.escapes.is_empty(), "a start says nothing");
        let tests = (NAMES.iter().zip(statuses))
            .map(|(name, status)| result(&format!("Project.Suite.{name}"), status))
            .collect();
        finish(&mut app, results(tests));
        assert_eq!(written(&mut app), bytes, "{notify:?}");
    }
    // A cancelled run says so.
    let (_directory, mut app) = small();
    app.tui.notify = Notify::Osc;
    start(&mut app, "sub/");
    event(
        &mut app,
        CoreEvent::Finished {
            code: None,
            cancelled: true,
            elapsed: Duration::ZERO,
            results: results(vec![result("Project.Suite.Test 0", Status::Pass)]),
        },
    );
    assert_eq!(
        String::from_utf8(written(&mut app)).unwrap(),
        "\x1b]9;robotrun: CANCELLED · ✓1\x07"
    );
}

#[test]
fn y_copies_the_long_name_or_the_run_directory_over_osc_52() {
    let (_directory, mut app) = small();
    let copied = |app: &mut App, text: &str| {
        assert_eq!(app.escapes, vec![crate::ui::osc::copy(text).0]);
        app.escapes.clear();
    };
    // Rows: sub/, Suite, Test 0, Test 1, Test 2.
    app.cursor = 2;
    key(&mut app, KeyCode::Char('y'));
    copied(&mut app, "Project.Suite.Test 0");
    let toast = app.toast.clone().unwrap();
    assert_eq!(toast.text, "Copied the test name · Project.Suite.Test 0");
    assert!(!toast.error);
    app.cursor = 1;
    key(&mut app, KeyCode::Char('y'));
    copied(&mut app, "Project.Suite");
    let toast = app.toast.clone().unwrap().text;
    assert!(toast.starts_with("Copied the suite name"), "{toast}");
    // A directory has no Robot name of its own here.
    app.cursor = 0;
    key(&mut app, KeyCode::Char('y'));
    assert!(app.escapes.is_empty());
    let toast = app.toast.clone().unwrap().text;
    assert!(toast.starts_with("Move to a test"), "{toast}");
    // From Source (and Output) it is the cursor's test too.
    app.cursor = 3;
    app.show_pane(Pane::Source);
    key(&mut app, KeyCode::Char('y'));
    copied(&mut app, "Project.Suite.Test 1");
    // History: the run's directory.
    finish_with(&mut app, [Status::Pass, Status::Fail, Status::Pass]);
    app.escapes.clear();
    app.show_pane(Pane::History);
    key(&mut app, KeyCode::Char('y'));
    let dir = app.session.history()[0].dir.clone();
    copied(&mut app, &dir.to_string_lossy());
    let toast = app.toast.clone().unwrap().text;
    assert!(toast.starts_with("Copied the run directory · "), "{toast}");
}

#[test]
fn shift_y_in_source_copies_the_result_message() {
    let (_directory, mut app) = small();
    app.cursor = 3;
    app.show_pane(Pane::Source);
    key(&mut app, KeyCode::Char('Y'));
    assert!(app.escapes.is_empty());
    assert_eq!(
        app.toast.as_ref().unwrap().text,
        "No result message to copy"
    );
    start(&mut app, "sub/");
    let mut failed = result("Project.Suite.Test 1", Status::Fail);
    failed.message = "Expected 1 but got 2\n\tsee log".into();
    finish(&mut app, results(vec![failed]));
    app.show_pane(Pane::Source);
    app.escapes.clear();
    key(&mut app, KeyCode::Char('Y'));
    assert_eq!(
        app.escapes,
        vec![crate::ui::osc::copy("Expected 1 but got 2\n\tsee log").0]
    );
    assert_eq!(
        app.toast.as_ref().unwrap().text,
        "Copied the result message"
    );
    // Outside Source, `Y` is not bound.
    app.escapes.clear();
    app.detail_focus = false;
    key(&mut app, KeyCode::Char('Y'));
    assert!(app.escapes.is_empty());
}

/// Standard base64 back to bytes (the tests' side of `osc::base64`).
fn unbase64(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut bits, mut count, mut out) = (0u32, 0, vec![]);
    for byte in text.bytes().filter(|&byte| byte != b'=') {
        let value = ALPHABET.iter().position(|&a| a == byte).unwrap();
        bits = (bits << 6) | u32::try_from(value).unwrap();
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push(u8::try_from((bits >> count) & 0xff).unwrap());
        }
    }
    out
}
/// What the last queued OSC 52 sequence puts on the clipboard.
fn clipboard(app: &App) -> String {
    let sequence = app.escapes.last().expect("a clipboard sequence");
    let payload = (sequence.strip_prefix("\x1b]52;c;"))
        .and_then(|rest| rest.strip_suffix('\x07'))
        .expect("OSC 52");
    String::from_utf8(unbase64(payload)).unwrap()
}

#[test]
fn y_never_puts_control_characters_on_the_clipboard() {
    // A name that would end a bracketed paste in the user's shell and run a command.
    let robot = "*** Test Cases ***\nName \x1b[201~\rtouch /tmp/pwned\r end\n    No Operation\n";
    let (_directory, mut app) = disk(&[("suite.robot", robot)]);
    assert!(app.session.project().tests[0].name.contains('\x1b'));
    app.cursor = 1;
    key(&mut app, KeyCode::Char('y'));
    let copied = clipboard(&app);
    assert!(!copied.chars().any(char::is_control), "{copied:?}");
    assert!(
        copied.ends_with("Name [201~touch /tmp/pwned end"),
        "{copied:?}"
    );
    let toast = &app.toast.as_ref().unwrap().text;
    assert!(!toast.chars().any(char::is_control), "{toast:?}");
    // A result message keeps its lines and tabs, nothing else.
    let test = app.session.project().tests[0].clone();
    let long_name = format!("{}.{}", test.suite_name, test.name);
    let mut failed = result(&long_name, Status::Fail);
    failed.message = "first\n\tsecond\x1b]0;title\x07\r\u{9b}2J".into();
    finish(&mut app, results(vec![failed]));
    app.cursor = 1;
    app.show_pane(Pane::Source);
    key(&mut app, KeyCode::Char('Y'));
    assert_eq!(clipboard(&app), "first\n\tsecond]0;title2J");
}

#[test]
fn a_paste_reaches_a_text_field_only_and_never_acts_as_keys() {
    let (_directory, mut app) = small();
    for _ in 0..2 {
        start(&mut app, "sub/");
        finish(&mut app, results(vec![]));
    }
    // History has the keys: a paste of `dy` would have deleted a run.
    app.show_pane(Pane::History);
    for text in ["dy", "d\r", "q"] {
        let effects = app.paste(text, Instant::now());
        assert!(effects.is_empty(), "{effects:?}");
        assert!(app.session.pending_delete().is_none());
        assert_eq!(app.contexts()[0], crate::ui::keymap::Context::HistoryList);
    }
    // The explorer's search takes it as one line.
    app.detail_focus = false;
    key(&mut app, KeyCode::Char('/'));
    typing(&mut app, "Te");
    app.paste("st 1\r\nmore\tx\x1b[1m\n", Instant::now());
    assert_eq!(app.session.filter().search, "Test 1 more x[1m");
    assert_eq!(app.input, Some(FilterField::Search));
    // So does a field of the filter popup.
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Char('f'));
    key(&mut app, KeyCode::Char('e'));
    app.paste("smoke", Instant::now());
    assert_eq!(app.session.filter().expression, "smoke");
    // The popup itself (no field in edit) ignores it.
    key(&mut app, KeyCode::Enter);
    app.paste("u", Instant::now());
    assert_eq!(app.session.filter().expression, "smoke");
}

#[test]
fn the_delete_confirmation_answers_y_only_and_not_right_after_it_opens() {
    let (_directory, mut app) = small();
    start(&mut app, "sub/");
    finish(&mut app, results(vec![]));
    app.show_pane(Pane::History);
    let opened = Instant::now();
    app.clock.instant = Some(opened);
    key(&mut app, KeyCode::Char('d'));
    assert!(app.session.pending_delete().is_some());
    // Typed ahead (or pasted without bracketed paste): ignored, `n` too.
    for code in [KeyCode::Char('y'), KeyCode::Char('n'), KeyCode::Esc] {
        assert_eq!(app.map_key(KeyEvent::from(code)), []);
    }
    app.clock.instant = Some(opened + DELETE_PAUSE - Duration::from_millis(1));
    assert_eq!(app.map_key(KeyEvent::from(KeyCode::Char('y'))), []);
    app.clock.instant = Some(opened + DELETE_PAUSE);
    // Enter never deletes.
    assert_eq!(app.map_key(KeyEvent::from(KeyCode::Enter)), []);
    assert_eq!(
        app.map_key(KeyEvent::from(KeyCode::Char('y'))),
        [Command::ConfirmDelete]
    );
}

#[test]
fn the_delete_pause_starts_when_the_confirmation_is_first_drawn() {
    let (_directory, mut app) = small();
    start(&mut app, "sub/");
    finish(&mut app, results(vec![]));
    app.show_pane(Pane::History);
    let opened = Instant::now();
    app.clock.instant = Some(opened);
    key(&mut app, KeyCode::Char('d'));
    // A frame slower than the pause: the key typed with `d` arrives after it.
    let drawn = opened + DELETE_PAUSE * 3;
    app.clock.instant = Some(drawn);
    app.drawn();
    assert_eq!(app.map_key(KeyEvent::from(KeyCode::Char('y'))), []);
    // Later frames do not restart it.
    app.clock.instant = Some(drawn + DELETE_PAUSE);
    app.drawn();
    assert_eq!(
        app.map_key(KeyEvent::from(KeyCode::Char('y'))),
        [Command::ConfirmDelete]
    );
}

// ---- automatic reruns of failures ----

#[test]
fn capital_a_cycles_the_automatic_reruns_off_one_two_three() {
    let (_directory, mut app) = small();
    assert_eq!(app.session.rerun_failed(), 0);
    let mut seen = vec![];
    for _ in 0..4 {
        let commands = app.map_key(KeyEvent::from(KeyCode::Char('A')));
        let [Command::SetRerunFailed { attempts }] = commands[..] else {
            panic!("{commands:?}");
        };
        seen.push(attempts);
        app.apply(commands, Instant::now());
        assert_eq!(app.session.rerun_failed(), attempts);
    }
    assert_eq!(seen, [1, 2, 3, 0]);
    // The toast states the setting.
    assert_eq!(
        app.toast.as_ref().map(|toast| toast.text.as_str()),
        Some("Failed tests are not rerun automatically")
    );
    command(&mut app, Command::SetRerunFailed { attempts: 2 });
    assert_eq!(
        app.toast.as_ref().map(|toast| toast.text.as_str()),
        Some("Failures rerun automatically, up to 2 times")
    );
    // Set from elsewhere (the desktop app allows up to 5): the next is off.
    command(&mut app, Command::SetRerunFailed { attempts: 5 });
    let commands = app.map_key(KeyEvent::from(KeyCode::Char('A')));
    assert_eq!(commands, [Command::SetRerunFailed { attempts: 0 }]);
}

#[test]
fn only_the_end_of_an_automatic_rerun_chain_rings() {
    use crate::config::Notify;
    let (_directory, mut app) = small();
    app.tui.notify = Notify::Bell;
    command(&mut app, Command::SetRerunFailed { attempts: 1 });
    let failing = || {
        results(
            (NAMES.iter().zip([Status::Pass, Status::Fail, Status::Pass]))
                .map(|(name, status)| result(&format!("Project.Suite.{name}"), status))
                .collect(),
        )
    };
    start(&mut app, "sub/");
    let effects = finish(&mut app, failing());
    // The failures are rerun at once, in the same batch: no bell yet.
    assert!(app.session.run().active(), "{effects:?}");
    assert!(
        effects.iter().any(|e| matches!(e, Effect::Start(_))),
        "{effects:?}"
    );
    assert!(app.escapes.is_empty(), "{:?}", app.escapes);
    assert_eq!(app.session.rerun_attempt(), 1);
    // Its toast outlives the start of the rerun.
    assert_eq!(
        app.toast.as_ref().map(|toast| toast.text.as_str()),
        Some("1 failed · rerunning them (1 of 1)")
    );
    let header = rows(&draw(&mut app, 120, 35)).remove(0);
    assert!(header.contains("rerun 1/1"), "{header}");
    // The rerun (and a merge of the runs, if one follows) ends the chain:
    // one bell at its very end.
    for _ in 0..3 {
        if !app.session.run().active() {
            break;
        }
        assert!(app.escapes.is_empty(), "{:?}", app.escapes);
        finish(&mut app, failing());
    }
    assert!(!app.session.run().active());
    assert_eq!(written(&mut app), b"\x07");
}

#[test]
fn the_monitor_stays_open_while_runs_start_and_help_returns_to_it() {
    let (_directory, mut app) = small();
    key(&mut app, KeyCode::Char('M'));
    assert_eq!(app.view, View::Monitor);
    assert_eq!(app.mode(), "MONITOR");
    start(&mut app, "sub/");
    assert_eq!(app.view, View::Monitor, "a run starting keeps the monitor");
    key(&mut app, KeyCode::Char('?'));
    assert_eq!(app.view, View::Help);
    assert!(app.monitor_open());
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.view, View::Monitor);
    // `q` closes it; the workspace is where the run left it.
    key(&mut app, KeyCode::Char('q'));
    assert_eq!(app.view, View::Explorer);
    assert_eq!(app.pane, Pane::Output);
    // From the workspace the help returns to the workspace.
    key(&mut app, KeyCode::Char('?'));
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.view, View::Explorer);
}

#[test]
fn a_run_is_not_started_while_the_terminal_is_too_small_to_review_it() {
    let (_directory, mut app) = small();
    command(&mut app, Command::ReviewProject);
    let text = screen(&mut app, 30, 8);
    assert!(text.contains("Review needs a larger"), "{text}");
    press(&mut app, KeyCode::Enter);
    assert!(!app.session.run().active());
    assert!(app.session.review().is_some(), "the review waits");

    screen(&mut app, 80, 24);
    press(&mut app, KeyCode::Enter);
    assert!(app.session.run().active());
}
