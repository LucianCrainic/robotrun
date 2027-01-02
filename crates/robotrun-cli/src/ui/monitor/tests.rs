use super::*;
use crate::{
    app::View,
    testing::{
        SUITE_HEADER, app_for, console, draw, finish, press, result, results, root, rows, screen,
        start,
    },
    ui::render_tests::{SIZES, State, state},
};
use crossterm::event::KeyCode;
use robotrun_core::{
    model::{Project, Suite, Test},
    protocol::Command,
};

/// `suites` suite files of `tests` tests each.
fn many(suites: usize, tests: usize) -> (tempfile::TempDir, App) {
    let (directory, root) = root();
    let mut project = Project {
        root: root.clone(),
        ..Project::default()
    };
    for suite in 0..suites {
        let path = root.join(format!("suite_{suite}.robot"));
        let first = project.tests.len();
        for test in 0..tests {
            project.tests.push(Test {
                id: format!("s{suite}t{test}"),
                name: format!("Case {suite}.{test}"),
                suite_name: format!("Project.Suite {suite}"),
                path: path.clone(),
                ..Test::default()
            });
        }
        project.suites.push(Suite {
            name: format!("Suite {suite}"),
            long_name: format!("Project.Suite {suite}"),
            path,
            tests: (first..project.tests.len()).collect(),
        });
    }
    (directory, app_for(project))
}

#[test]
fn the_monitor_shows_the_run_at_a_glance_when_wide() {
    let (_directory, mut app) = state(State::MonitorRunning);
    let text = screen(&mut app, 120, 35);
    for expected in [
        "Running · 1 failure",
        "2 of 3 tests",
        "Passed 1",
        "Failed 1",
        "Remaining 1",
        "Test 2",
        "Failures 1",
        "Pace",
        "Slowest",
        "Latest results",
        "Suite ■ ✗ ▣",
        "c cancel run",
    ] {
        assert!(text.contains(expected), "{expected:?}\n{text}");
    }
    // The big percentage: 2 of 3 is 66%.
    assert!(text.contains("█▄▄█ █▄▄█ %"), "{text}");
    assert!(!text.contains("ETA"), "no estimate during a run\n{text}");
    let (_directory, mut app) = state(State::MonitorFinished);
    let text = screen(&mut app, 120, 35);
    for expected in [
        "1 test failed",
        "3 of 3 tests",
        "F rerun failed",
        "Duration",
    ] {
        assert!(text.contains(expected), "{expected:?}\n{text}");
    }
    assert!(!text.contains("ETA"), "no estimate once finished\n{text}");
}

#[test]
fn the_running_cell_blinks_with_the_clock() {
    let (_directory, mut app) = state(State::MonitorRunning);
    let started = app.session.run().started.unwrap();
    let style_at = |app: &mut App| {
        let buffer = draw(app, 120, 35);
        let screen = rows(&buffer);
        let y = screen.iter().position(|row| row.contains('▣')).unwrap();
        let x = screen[y].chars().position(|c| c == '▣').unwrap();
        buffer[(x as u16, y as u16)].modifier
    };
    app.clock.instant = Some(started);
    let on = style_at(&mut app);
    app.clock.instant = Some(started + Duration::from_millis(400));
    let off = style_at(&mut app);
    assert_ne!(on, off);
}

#[test]
fn a_large_suite_fits_the_map_at_every_size() {
    let (_directory, mut app) = many(24, 40);
    press(&mut app, KeyCode::Char('M'));
    start(&mut app, "Suite 3");
    let lines: Vec<String> = (0..20)
        .map(|test| format!("Case 3.{test}                 | PASS |"))
        .collect();
    console(
        &mut app,
        false,
        &["=====", "Project.Suite 3 :: docs", "====="],
    );
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    console(&mut app, false, &lines);
    for (width, height) in SIZES.into_iter().chain([(200, 60), (60, 40), (40, 14)]) {
        let text = screen(&mut app, width, height);
        if width >= 38 && height >= 12 {
            assert!(text.contains("MONITOR"), "{width}×{height}\n{text}");
            assert!(text.contains("Tests 40"), "{width}×{height}\n{text}");
        }
    }
    // Every planned test of the project, the whole project planned.
    command_all(&mut app);
    for (width, height) in [(120, 35), (80, 24), (38, 12)] {
        let text = screen(&mut app, width, height);
        assert!(text.contains("Tests 960"), "{width}×{height}\n{text}");
        // What does not fit scrolls: a zoomed map reaches the last test.
    }
    press(&mut app, KeyCode::Char('z'));
    screen(&mut app, 80, 24);
    press(&mut app, KeyCode::Char('G'));
    let text = screen(&mut app, 80, 24);
    assert!(text.contains("Case 23.39"), "{text}");
    assert!(text.contains("Suite 23 "), "names its suites\n{text}");
}
fn command_all(app: &mut App) {
    app.apply(vec![Command::ConfirmCancel], std::time::Instant::now());
    finish(app, results(vec![]));
    let commands = vec![Command::ReviewProject, Command::ConfirmRun];
    app.apply(commands, std::time::Instant::now());
    assert!(app.session.run().active());
    assert_eq!(app.session.run().planned.len(), 960);
}

#[test]
fn an_automatic_rerun_says_which_one_it_is() {
    let (_directory, mut app) = crate::testing::small();
    app.apply(
        vec![Command::SetRerunFailed { attempts: 2 }],
        std::time::Instant::now(),
    );
    press(&mut app, KeyCode::Char('M'));
    start(&mut app, "sub/");
    console(&mut app, false, &SUITE_HEADER);
    let text = screen(&mut app, 120, 35);
    assert!(
        text.contains("failures rerun automatically up to 2×"),
        "{text}"
    );
    finish(
        &mut app,
        results(vec![
            result("Project.Suite.Test 0", Status::Pass),
            result("Project.Suite.Test 1", Status::Fail),
            result("Project.Suite.Test 2", Status::Pass),
        ]),
    );
    assert_eq!(app.view, View::Monitor);
    assert_eq!(app.session.rerun_attempt(), 1);
    let text = screen(&mut app, 120, 35);
    assert!(text.contains("rerun 1 of 2 of the failures"), "{text}");
    assert!(text.contains("rerun 1/2"), "{text}");
    // The rerun plans the failure alone.
    assert!(text.contains("Tests 1"), "{text}");
}

/// The monitor over `many`, every test planned, the first `done` finished:
/// every tenth fails.
fn progressed(app: &mut App, tests: usize, done: std::ops::Range<usize>) {
    for at in done {
        let (suite, test) = (at / tests, at % tests);
        if test == 0 {
            let header = format!("Project.Suite {suite} :: docs");
            console(app, false, &[SUITE_HEADER[0], &header, SUITE_HEADER[0]]);
        }
        let status = if at % 10 == 9 { "FAIL" } else { "PASS" };
        console(
            app,
            false,
            &[&format!("Case {suite}.{test}      | {status} |")],
        );
        assert!(app.session.status_of(at).is_some(), "{suite}.{test}");
    }
}
fn run_all(suites: usize, tests: usize) -> (tempfile::TempDir, App) {
    let (directory, mut app) = many(suites, tests);
    press(&mut app, KeyCode::Char('M'));
    let commands = vec![Command::ReviewProject, Command::ConfirmRun];
    app.apply(commands, std::time::Instant::now());
    (directory, app)
}
fn cards(app: &App) -> Vec<(Card, Rect)> {
    (app.regions.monitor.iter())
        .map(|region| (region.card, region.area))
        .collect()
}
const TERMINALS: [(u16, u16); 12] = [
    (38, 12),
    (38, 40),
    (60, 24),
    (71, 30),
    (72, 20),
    (80, 24),
    (80, 50),
    (100, 20),
    (100, 30),
    (120, 35),
    (140, 45),
    (220, 60),
];

#[test]
fn big_digits_are_three_rows_of_equal_width_and_fill_them() {
    for percent in [0, 7, 11, 42, 100] {
        let rows = summary::big(percent);
        let digits = percent.to_string().len();
        for row in &rows {
            assert_eq!(
                Span::raw(row.as_str()).width(),
                summary::big_width(digits),
                "{rows:?}"
            );
        }
        // Down to the bottom of the last row, level with the sign.
        assert!(!rows[2].contains('▀'), "{rows:?}");
        assert!(rows[2].ends_with('%'), "{rows:?}");
    }
}

#[test]
fn nothing_moves_while_a_run_goes_on() {
    for (width, height) in TERMINALS {
        let (_directory, mut app) = run_all(6, 20);
        let mut seen = vec![];
        for done in [0..0, 0..3, 3..25, 25..119, 119..120] {
            progressed(&mut app, 20, done);
            let text = screen(&mut app, width, height);
            let band: Vec<&str> = text.lines().skip(1).take(5).collect();
            let at = |label: &str| band.iter().find_map(|row| row.find(label));
            seen.push((
                cards(&app),
                ["Passed", "Failed", "Skipped", "Remaining"]
                    .map(at)
                    .to_vec(),
            ));
            // The percentage ends where the gauge does, one column in.
            let sign = band.iter().find(|row| row.contains('%')).unwrap();
            assert!(sign.ends_with("% "), "{width}×{height}\n{text}");
        }
        assert!(
            seen.windows(2).all(|pair| pair[0] == pair[1]),
            "{width}×{height}: {seen:#?}"
        );
    }
}

#[test]
fn cards_fill_the_body_and_none_is_too_small_to_read() {
    for (suites, tests) in [(1, 3), (6, 20), (40, 30)] {
        let (_directory, mut app) = run_all(suites, tests);
        for (width, height) in TERMINALS {
            screen(&mut app, width, height);
            let cards = cards(&app);
            let what = format!("{suites}×{tests} at {width}×{height}: {cards:?}");
            let body = Rect::new(0, 1, width, height - 2);
            let (_, _, rest) = layout::bands(body);
            let area: u32 = cards.iter().map(|(_, area)| area.area()).sum();
            assert_eq!(area, rest.area(), "{what}");
            for (at, (card, area)) in cards.iter().enumerate() {
                assert_eq!(area.intersection(rest), *area, "{what}");
                assert!(
                    (cards[at + 1..].iter()).all(|(_, other)| !area.intersects(*other)),
                    "{what}"
                );
                let least = match card {
                    Card::Map => 3,
                    Card::Pace => 7,
                    _ => 4,
                };
                assert!(area.height >= least, "{card:?} in {what}");
            }
        }
    }
}

#[test]
fn a_long_name_never_pushes_a_duration_out() {
    let (_directory, mut app) = crate::testing::small();
    let name = "Test 1";
    press(&mut app, KeyCode::Char('M'));
    start(&mut app, "sub/");
    console(&mut app, false, &SUITE_HEADER);
    let mut failed = result(&format!("Project.Suite.{name}"), Status::Fail);
    failed.elapsed = Some(Duration::from_millis(3400));
    failed.message = "Expected status 200 but got 502 from the gateway, again ".repeat(4);
    finish(&mut app, results(vec![failed]));
    for (width, height) in [(38, 30), (60, 24), (80, 24), (120, 35)] {
        let text = screen(&mut app, width, height);
        let row = text.lines().find(|row| row.contains("✗ Test 1")).unwrap();
        let cut = row.split("✗ Test 1").nth(1).unwrap();
        let cut = cut.split('│').next().unwrap();
        assert!(cut.ends_with("3.4s "), "{width}×{height}\n{text}");
    }
}

#[test]
fn an_unfinished_run_never_fills_its_gauge() {
    let (_directory, mut app) = run_all(20, 30);
    progressed(&mut app, 30, 0..599);
    let text = screen(&mut app, 80, 24);
    let gauge = text.lines().find(|row| row.starts_with(" ━")).unwrap();
    assert!(gauge.contains("━╸"), "{text}");
    assert!(text.contains("█▀▀█ █▀▀█"), "99%\n{text}");
}

#[test]
fn the_gauge_keeps_a_failure_where_it_happened() {
    let (_directory, mut app) = run_all(1, 20);
    // The tenth test fails, the next five pass.
    progressed(&mut app, 20, 0..15);
    let buffer = draw(&mut app, 82, 24);
    let row = (0..24).find(|&y| buffer[(1, y)].symbol() == "━").unwrap();
    let failed: Vec<u16> = (1..81)
        .filter(|&x| buffer[(x, row)].fg == theme::FAIL)
        .collect();
    assert_eq!(failed, [37, 38, 39, 40]);
    assert_eq!(buffer[(41, row)].fg, theme::PASS);
}

#[test]
fn the_map_follows_the_running_test_and_reads_without_color() {
    let (_directory, mut app) = run_all(40, 30);
    progressed(&mut app, 30, 0..1000);
    for (width, height) in [(38, 12), (60, 24), (80, 24), (100, 20)] {
        let text = screen(&mut app, width, height);
        assert!(text.contains('▣'), "{width}×{height}\n{text}");
        assert!(text.contains('✗'), "{width}×{height}\n{text}");
    }
}

#[test]
fn the_bars_already_drawn_stay_when_the_run_goes_on() {
    let start = std::time::Instant::now();
    let (_directory, mut app) = run_all(2, 60);
    let chart = |app: &mut App| {
        screen(app, 120, 35);
        let region = (app.regions.monitor.iter())
            .find(|region| region.card == Card::Pace)
            .unwrap();
        let content = region.content;
        let rows = rows(&draw(app, 120, 35));
        let row = &rows[usize::from(content.bottom() - 2)];
        row.chars()
            .skip(usize::from(content.x))
            .take(usize::from(content.width))
            .collect::<String>()
    };
    let begun = app.session.run().started.unwrap_or(start);
    let finish = |app: &mut App, tests: std::ops::Range<usize>| {
        for test in tests {
            let at = begun + Duration::from_millis(500 * test as u64 + 100);
            let id = format!("s{}t{}", test / 60, test % 60);
            app.monitor.record(&id, Status::Pass, at);
        }
    };
    finish(&mut app, 0..50);
    app.clock.instant = Some(begun + Duration::from_secs(25));
    let before = chart(&mut app);
    finish(&mut app, 50..60);
    app.clock.instant = Some(begun + Duration::from_secs(30));
    let after = chart(&mut app);
    let (before, after) = (before.trim_end(), after.trim_end());
    assert!(before.chars().count() > 10, "{before:?}");
    assert!(after.starts_with(before), "{before:?}\n{after:?}");
    assert!(after.len() > before.len());
}

#[test]
fn a_failure_is_picked_followed_and_opened() {
    let (_directory, mut app) = run_all(4, 20);
    progressed(&mut app, 20, 0..25);
    screen(&mut app, 120, 35);
    // The failures take the keys; the newest is first.
    press(&mut app, KeyCode::Char('j'));
    assert_eq!(app.monitor.focus, Some(Card::Failures));
    assert_eq!(app.monitor.selected.as_deref(), Some("s0t19"));
    // It stays selected when a newer failure pushes its row down, and the
    // map shows the same test.
    progressed(&mut app, 20, 25..35);
    screen(&mut app, 120, 35);
    let region = |app: &App, card| {
        (app.regions.monitor.iter())
            .find(|region| region.card == card)
            .unwrap()
            .clone()
    };
    assert_eq!(region(&app, Card::Failures).current, Some(1));
    assert_eq!(region(&app, Card::Map).current, Some(19));
    press(&mut app, KeyCode::Char('k'));
    assert_eq!(app.monitor.selected.as_deref(), Some("s1t9"));
    // Enter opens it in the workspace, its collapsed groups too.
    app.apply(vec![Command::CollapseAll], std::time::Instant::now());
    screen(&mut app, 120, 35);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.view, View::Explorer);
    assert_eq!(app.pane, crate::app::Pane::Source);
    assert_eq!(app.current_test().unwrap().id, "s1t9");
    // Back in the monitor the same test is selected.
    press(&mut app, KeyCode::Char('M'));
    assert_eq!(app.monitor.selected.as_deref(), Some("s1t9"));
}

#[test]
fn a_test_the_filter_hides_is_not_opened() {
    let (_directory, mut app) = run_all(2, 20);
    progressed(&mut app, 20, 0..15);
    crate::testing::set_field(
        &mut app,
        robotrun_core::protocol::FilterField::Search,
        "Case 1",
    );
    screen(&mut app, 120, 35);
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.view, View::Monitor);
    let text = screen(&mut app, 200, 35);
    assert!(text.contains("The filter hides Case 0.9"), "{text}");
}

#[test]
fn a_zoomed_card_fills_the_cards_area_and_tab_reaches_every_card() {
    for (width, height) in TERMINALS {
        let (_directory, mut app) = run_all(6, 20);
        progressed(&mut app, 20, 0..50);
        screen(&mut app, width, height);
        press(&mut app, KeyCode::Char('z'));
        for card in Card::ALL {
            screen(&mut app, width, height);
            let body = Rect::new(0, 1, width, height - 2);
            let (_, _, rest) = layout::bands(body);
            assert_eq!(cards(&app), [(card, rest)], "{width}×{height}");
            press(&mut app, KeyCode::Tab);
        }
        // One step back at a time.
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.view, View::Monitor);
        assert!(!app.monitor.zoomed);
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.view, View::Explorer);
    }
}

#[test]
fn a_click_selects_a_test_and_the_wheel_moves_through_a_card() {
    use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    let (_directory, mut app) = run_all(4, 20);
    app.tui.mouse = true;
    progressed(&mut app, 20, 0..40);
    let screen = rows(&draw(&mut app, 120, 35));
    let mouse = |app: &mut App, kind, (column, row): (usize, usize)| {
        let event = MouseEvent {
            kind,
            column: column as u16,
            row: row as u16,
            modifiers: KeyModifiers::NONE,
        };
        app.mouse(event, std::time::Instant::now());
    };
    let find = |text: &str| {
        let y = screen.iter().position(|row| row.contains(text)).unwrap();
        let before = screen[y].split(text).next().unwrap();
        (before.chars().count(), y)
    };
    let click = MouseEventKind::Down(MouseButton::Left);
    // The first failing cell of the map: the tenth test.
    let row = find("Suite 0 ");
    let x = screen[row.1].chars().position(|c| c == '✗').unwrap();
    mouse(&mut app, click, (x, row.1));
    assert_eq!(app.monitor.focus, Some(Card::Map));
    assert_eq!(app.monitor.selected.as_deref(), Some("s0t9"));
    // The wheel over another card moves there.
    mouse(&mut app, MouseEventKind::ScrollDown, find("Latest results"));
    assert_eq!(app.monitor.focus, Some(Card::Latest));
}

#[test]
fn a_run_from_history_shows_its_own_duration() {
    let (_directory, mut app) = state(State::MonitorFinished);
    // Nothing recorded for it says how long it took: no made-up number.
    let viewed = app.session.viewed().cloned();
    let text = screen(&mut app, 120, 35);
    let expected = viewed.and_then(|entry| entry.meta?.elapsed_ms);
    assert_eq!(text.contains("Duration"), expected.is_some(), "{text}");
}
