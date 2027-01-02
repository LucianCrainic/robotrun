//! Every view, pane, overlay, dialog and layout mode drawn at six terminal sizes.
use crate::{
    app::{App, Pane},
    config::Layout,
    testing::{
        NAMES, SUITE_HEADER, console, finish, press, result, results, screen, set_field, small,
        start, typing,
    },
};
use crossterm::event::KeyCode;
use robotrun_core::{execution::results::Status, protocol::FilterField};
use tempfile::TempDir;

pub const SIZES: [(u16, u16); 6] = [(120, 35), (100, 30), (80, 24), (70, 20), (38, 12), (15, 5)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Explorer,
    Source,
    Output,
    Results,
    HistoryDetail,
    Running,
    Filters,
    FilterInput,
    Search,
    Help,
    ConfirmOk,
    ConfirmBlocked,
    CancelQuit,
    Cancel,
    Picker,
    Delete,
    Merge,
    Reset,
    Stacked,
    ExplorerOnly,
    DetailOnly,
    Zoomed,
    /// Monitor mode before any run.
    MonitorIdle,
    /// Monitor mode during a run with a failure, the third test running.
    MonitorRunning,
    /// Monitor mode after a run with a failure.
    MonitorFinished,
    /// The run environment editor with a next-run override.
    Overrides,
    /// Its text field, typing a secret.
    OverrideInput,
    /// The list of other runs in progress.
    Attach,
}
pub const STATES: [State; 28] = [
    State::Explorer,
    State::Source,
    State::Output,
    State::Results,
    State::HistoryDetail,
    State::Running,
    State::Filters,
    State::FilterInput,
    State::Search,
    State::Help,
    State::ConfirmOk,
    State::ConfirmBlocked,
    State::CancelQuit,
    State::Cancel,
    State::Picker,
    State::Delete,
    State::Merge,
    State::Reset,
    State::Stacked,
    State::ExplorerOnly,
    State::DetailOnly,
    State::Zoomed,
    State::MonitorIdle,
    State::MonitorRunning,
    State::MonitorFinished,
    State::Overrides,
    State::OverrideInput,
    State::Attach,
];

fn key(app: &mut App, code: KeyCode) {
    press(app, code);
}
/// A finished run: Test 0 passed, Test 1 failed, Test 2 skipped.
fn finished(app: &mut App) {
    start(app, "sub/");
    console(app, false, &SUITE_HEADER);
    let statuses = [Status::Pass, Status::Fail, Status::Skip];
    let tests = (NAMES.iter().zip(statuses))
        .map(|(name, status)| result(&format!("Project.Suite.{name}"), status))
        .collect();
    finish(app, results(tests));
}
pub fn state(state: State) -> (TempDir, App) {
    let (directory, mut app) = small();
    app.cursor = 2;
    match state {
        State::Explorer => {}
        State::Source => key(&mut app, KeyCode::Enter),
        State::Output => {
            console(&mut app, false, &["Idle line | PASS |"]);
            app.show_pane(Pane::Output);
        }
        State::Results | State::HistoryDetail | State::Delete | State::Merge => {
            finished(&mut app);
            finished(&mut app);
            key(&mut app, KeyCode::Char('3'));
            match state {
                State::HistoryDetail => key(&mut app, KeyCode::Char('l')),
                State::Delete => key(&mut app, KeyCode::Char('d')),
                State::Merge => {
                    key(&mut app, KeyCode::Char(' '));
                    key(&mut app, KeyCode::Char('j'));
                    key(&mut app, KeyCode::Char(' '));
                    key(&mut app, KeyCode::Char('m'));
                }
                _ => {}
            }
        }
        State::Running | State::Cancel | State::CancelQuit => {
            start(&mut app, "sub/");
            console(&mut app, false, &SUITE_HEADER);
            console(&mut app, false, &["Test 0                     | PASS |"]);
            match state {
                State::Cancel => key(&mut app, KeyCode::Char('c')),
                State::CancelQuit => key(&mut app, KeyCode::Char('q')),
                _ => {}
            }
        }
        State::Filters => key(&mut app, KeyCode::Char('f')),
        State::FilterInput => {
            key(&mut app, KeyCode::Char('f'));
            key(&mut app, KeyCode::Char('e'));
            typing(&mut app, "smoke AND");
        }
        State::Search => {
            key(&mut app, KeyCode::Char('/'));
            typing(&mut app, "Test");
        }
        State::Help => key(&mut app, KeyCode::Char('?')),
        State::ConfirmOk => {
            key(&mut app, KeyCode::Char('a'));
            key(&mut app, KeyCode::Char('r'));
            assert!(app.session.review().unwrap().plan.is_ok());
        }
        State::ConfirmBlocked => {
            set_field(&mut app, FilterField::Expression, "smoke AND");
            key(&mut app, KeyCode::Char('r'));
            assert!(app.session.review().unwrap().plan.is_err());
        }
        State::Picker => key(&mut app, KeyCode::Char('e')),
        State::Reset => {
            finished(&mut app);
            key(&mut app, KeyCode::Esc);
            key(&mut app, KeyCode::Char('X'));
        }
        State::Stacked => app.layout.chosen = Some(Layout::Stacked),
        State::ExplorerOnly => app.layout.chosen = Some(Layout::Explorer),
        State::DetailOnly => {
            app.layout.chosen = Some(Layout::Detail);
            app.detail_focus = true;
        }
        State::Zoomed => {
            key(&mut app, KeyCode::Enter);
            key(&mut app, KeyCode::Char('z'));
        }
        State::MonitorIdle => key(&mut app, KeyCode::Char('M')),
        State::MonitorRunning => {
            start(&mut app, "sub/");
            console(&mut app, false, &SUITE_HEADER);
            console(
                &mut app,
                false,
                &[
                    "Test 0                     | PASS |",
                    "Test 1                     | FAIL |",
                ],
            );
            key(&mut app, KeyCode::Char('M'));
        }
        State::MonitorFinished => {
            key(&mut app, KeyCode::Char('M'));
            finished(&mut app);
        }
        State::Overrides | State::OverrideInput => {
            key(&mut app, KeyCode::Char('E'));
            key(&mut app, KeyCode::Char('/'));
            typing(&mut app, "--logtitle");
            key(&mut app, KeyCode::Enter);
            key(&mut app, KeyCode::Enter);
            typing(&mut app, "My log");
            key(&mut app, KeyCode::Enter);
            if state == State::OverrideInput {
                key(&mut app, KeyCode::Char('a'));
                typing(&mut app, "API_TOKEN=s3cret");
            }
        }
        State::Attach => {
            crate::testing::live_runs(&mut app, 2);
            key(&mut app, KeyCode::Char('3'));
            key(&mut app, KeyCode::Char('a'));
        }
    }
    (directory, app)
}

/// Text each state shows at a size: below 38×12 only a resize hint (and an
/// open dialog's frame); from 38×12 the whole frame.
fn expected(state: State, width: u16, height: u16) -> Vec<&'static str> {
    if width < 38 || height < 12 {
        let mut texts = vec!["robotrun", "least 38 × 12."];
        texts.extend(match state {
            State::ConfirmOk | State::ConfirmBlocked => &["Review"][..],
            State::Cancel | State::CancelQuit => &["Stop the"],
            State::Picker => &["Environ"],
            State::Delete => &["Delete"],
            State::Attach => &["Runs in"],
            _ => &[],
        });
        return texts;
    }
    let mut texts = vec!["robotrun"];
    texts.extend(match state {
        State::Explorer => &["EXPLORER", "Explorer", "sub/", "Suite", "Test 0", "help"][..],
        State::Source => &["SOURCE", "Source", "Test 0", "Project › Suite"],
        State::Output => &["OUTPUT", "Output", "Idle line", "PASS"],
        State::Results => &["HISTORY", "History", "FAILED"],
        State::HistoryDetail => &["HISTORY", "Project › Suite"],
        State::Running => &["OUTPUT", "cancel", "1/3"],
        State::Filters => &["Filters", "3 matches", "Apply", "Cancel"],
        State::FilterInput => &["Filters", "Apply", "Ctrl+Enter"],
        State::Search => &["SEARCH", "search: Test▏"],
        State::Help => &["Keys", "HELP", "Run"],
        State::ConfirmOk => &["Review run", "REVIEW"],
        State::ConfirmBlocked => &["Review run", "REVIEW"],
        State::Cancel | State::CancelQuit => {
            &["Stop the run?", "Terminate the active Robot", "CANCEL"]
        }
        State::Picker => &["Environment", "ENVIRONMENT", "›"],
        State::Delete => &["Delete 1 run?", "DELETE"],
        State::Merge => &["Merge 2 runs with rebot", "REVIEW"],
        State::Reset => &["EXPLORER"],
        State::Stacked => &["Explorer", "1 Source", "Test 0"],
        State::ExplorerOnly => &["Explorer", "Test 0", "EXPLORER"],
        State::DetailOnly => &["Source", "SOURCE"],
        State::Zoomed => &["SOURCE", "Test 0"],
        State::MonitorIdle => &["MONITOR", "Waiting for a run", "Esc"],
        State::MonitorRunning => &["MONITOR", "Running · 1 failure", "Tests"],
        State::MonitorFinished => &["MONITOR", "1 test failed", "Tests"],
        State::Overrides => &["RUN ENV", "Run environment", "My log"],
        State::OverrideInput => &["RUN ENV", "API_TOKEN=••••••"],
        State::Attach => &["ATTACH", "Runs in progress", "attach"],
    });
    let (wide, whole) = (width >= 70, width >= 96 && height >= 21);
    if wide {
        texts.extend(match state {
            State::Explorer => &["3 tests", "no runs yet"][..],
            State::Results => &["2 runs", "✓ 1  ✗ 1  ↷ 1"],
            State::HistoryDetail => &["Test 0", "Test 1", "Test 2"],
            State::Help => &["cancel the running tests", "rerun what failed"],
            State::ConfirmOk => &["3 in 1 suite", "selected matching", "Engine", "robot"],
            State::ConfirmBlocked => &["Choose a scope", "Fix the filter expression"],
            State::Cancel => &["stop", "keep running"],
            State::Picker => &["Enter", "use", "PATH"],
            State::Delete => &["y", "delete", "keep"],
            State::Merge => &["rebot merges in this order", "merge"],
            State::Stacked | State::Source => &["Explorer"],
            State::Reset => &["results cleared · H history"],
            State::Overrides => &["ROBOT SETTINGS", "Log title", "next run"],
            State::Attach => &["Selected tests · run 1", "started"],
            _ => &[],
        });
    }
    if whole {
        texts.extend(match state {
            State::Filters => &["Filters · preview changes"][..],
            State::FilterInput => &["Filters · preview changes", "smoke AND"],
            State::ConfirmBlocked => &["REVIEW", "Invalid filter"],
            State::Running => &["Test 2", "Explorer"],
            State::HistoryDetail => &["report"],
            State::Help => &["Move", "first · last", "Anywhere"],
            _ => &[],
        });
    }
    texts
}

#[test]
fn every_view_pane_overlay_and_dialog_renders_its_key_text_at_every_size() {
    let mut missing = vec![];
    for which in STATES {
        for (width, height) in SIZES {
            let (_directory, mut app) = state(which);
            let text = screen(&mut app, width, height);
            for expected in expected(which, width, height) {
                if !text.contains(expected) {
                    missing.push(format!(
                        "{which:?} {width}×{height} omits {expected:?}:\n{text}"
                    ));
                }
            }
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n\n"));
}

#[test]
fn the_header_names_the_build_a_dev_build_even_when_narrow() {
    use robotrun_core::build;
    let (_directory, mut app) = crate::testing::small();
    let wide = screen(&mut app, 120, 35);
    let header = wide.lines().next().unwrap();
    assert!(
        header.contains(&format!("v{}", build::VERSION_LABEL)),
        "{header}"
    );
    assert_eq!(header.contains(" DEV "), build::is_dev(), "{header}");
    // The version goes before the project name; the dev badge stays.
    let narrow = screen(&mut app, 38, 12);
    let header = narrow.lines().next().unwrap();
    assert!(!header.contains(build::VERSION_LABEL), "{header}");
    assert_eq!(header.contains(" DEV "), build::is_dev(), "{header}");
}
