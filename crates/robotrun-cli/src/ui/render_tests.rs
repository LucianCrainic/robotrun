//! Every view, pane, overlay and dialog drawn at four terminal sizes.
use crate::{
    app::{App, Pane},
    testing::{
        NAMES, SUITE_HEADER, console, finish, press, result, results, screen, set_field, small,
        start, typing,
    },
};
use crossterm::event::KeyCode;
use robotrun_core::{execution::results::Status, protocol::FilterField};
use tempfile::TempDir;

const SIZES: [(u16, u16); 4] = [(120, 35), (70, 20), (38, 12), (15, 5)];

#[derive(Clone, Copy, Debug)]
enum State {
    Explorer,
    Source,
    Output,
    Results,
    Running,
    Filters,
    FilterInput,
    Search,
    Help,
    ConfirmOk,
    ConfirmBlocked,
    CancelQuit,
    Cancel,
}
const STATES: [State; 13] = [
    State::Explorer,
    State::Source,
    State::Output,
    State::Results,
    State::Running,
    State::Filters,
    State::FilterInput,
    State::Search,
    State::Help,
    State::ConfirmOk,
    State::ConfirmBlocked,
    State::CancelQuit,
    State::Cancel,
];

fn key(app: &mut App, code: KeyCode) {
    press(app, code);
}
fn state(state: State) -> (TempDir, App) {
    let (directory, mut app) = small();
    app.cursor = 2;
    match state {
        State::Explorer => {}
        State::Source => key(&mut app, KeyCode::Enter),
        State::Output => {
            console(&mut app, false, &["Idle line | PASS |"]);
            app.show_pane(Pane::Execution);
        }
        State::Results => {
            start(&mut app, "sub/");
            let statuses = [Status::Pass, Status::Fail, Status::Skip];
            let tests = (NAMES.iter().zip(statuses))
                .map(|(name, status)| result(&format!("Project.Suite.{name}"), status))
                .collect();
            finish(&mut app, results(tests));
            app.show_pane(Pane::Results);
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
    }
    (directory, app)
}

/// Text each state shows at a size: below 38×12 only a resize hint (and an
/// open dialog's frame), the explorer beside the pane from 78 columns, the
/// whole review and filter popup at 120×35.
fn expected(state: State, width: u16, height: u16) -> Vec<&'static str> {
    if width < 38 || height < 12 {
        let mut texts = vec!["ROBOTRUN", "least 38 × 12."];
        texts.extend(match state {
            State::ConfirmOk | State::ConfirmBlocked => &["Review"][..],
            State::Cancel | State::CancelQuit => &["Stop the"],
            _ => &[],
        });
        return texts;
    }
    let mut texts = vec!["ROBOTRUN"];
    texts.extend(match state {
        State::Explorer => &["EXPLORER", "Explorer", "sub/", "Suite", "Test 0", "quit"][..],
        State::Source => &["SOURCE", "Test 0", "Project.Suite", "run test"],
        State::Output => &["OUTPUT", "Idle line", "PASS", "rerun"],
        State::Results => &["RESULTS", "Test 0"],
        State::Running => &["OUTPUT", "cancel"],
        State::Filters => &["Filters", "3 matches", "Apply", "Cancel", "expression"],
        State::FilterInput => &["Filters", "Apply", "Ctrl+Enter"],
        State::Search => &["INPUT", "Test", "stop editing"],
        State::Help => &["Keyboard guide", "Esc / ?", "Close"],
        State::ConfirmOk => &["Review run", "3 in 1 suite"],
        State::ConfirmBlocked => &["Review run", "Fix the filter expression"],
        State::Cancel | State::CancelQuit => &["Stop the run?", "Terminate the active Robot"],
    });
    let (wide, split, whole) = (width >= 70, width >= 78, width >= 96 && height >= 21);
    if wide {
        texts.extend(match state {
            State::Results => &["Test 1", "Test 2", "FAIL", "SKIP", "rerun test"][..],
            State::Filters => &["FILTERS"],
            State::FilterInput => &["INPUT"],
            State::Help => &["HELP", "WORKSPACE", "Move in the focused pane"],
            State::Running => &["Final counts pending output.xml"],
            State::ConfirmOk => &[
                "selected matching",
                "Engine",
                "robot",
                "Review 3 tests before starting",
            ],
            State::ConfirmBlocked => &["Choose a scope"],
            State::Cancel => &["STOP?", "stop run", "Keep running"],
            State::CancelQuit => &["STOP?", "stop run", "quit"],
            _ => &[],
        });
    }
    if split {
        texts.extend(match state {
            State::Source | State::Output | State::Results | State::Running | State::Search => {
                &["Explorer", "Test 2"][..]
            }
            _ => &[],
        });
    }
    if whole {
        texts.extend(match state {
            State::Filters => &["Filters · preview changes"][..],
            State::FilterInput => &["Filters · preview changes", "smoke AND"],
            State::ConfirmOk => &["REVIEW"],
            State::ConfirmBlocked => &["REVIEW", "Invalid filter"],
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
