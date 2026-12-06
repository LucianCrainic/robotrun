//! Terminal ownership, asynchronous event loop, and rendering.
//!
//! The frame (design §Frame): a header row, the body in the current layout
//! mode, a footer row. Overlays (help, filters) and modals (picker, review,
//! delete, stop) draw over the body; the footer keeps the keys that drive them.
pub mod chrome;
mod dialogs;
mod filters;
mod help;
pub mod history;
#[cfg(test)]
mod invariant_tests;
pub mod keymap;
#[cfg(test)]
mod keymap_tests;
pub mod layout;
pub mod mouse;
pub mod osc;
mod output;
pub mod picker;
#[cfg(test)]
mod render_tests;
pub mod source;
pub mod theme;
pub mod tree;

use crate::app::{App, View};
use crate::config::TuiConfig;
use anyhow::{Context, Result};
use crossterm::{
    event::{DisableMouseCapture, EnableMouseCapture, Event, EventStream, MouseEventKind},
    execute,
};
use futures_util::StreamExt;
use ratatui::{
    DefaultTerminal, Frame,
    layout::Rect,
    text::Line,
    widgets::{Block, Paragraph, Wrap},
};
use robotrun_core::{
    config::Config,
    dirs::Dirs,
    engine::Engine,
    filter::Filter,
    model::Project,
    protocol::{CoreEvent, Effect},
    session::Session,
    startup,
};
use std::{
    io::Write,
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Receiver;

/// Gives the terminal back however the session ends: mouse capture off
/// (when `tui.mouse` turned it on), then ratatui's restore.
struct TerminalGuard {
    mouse: bool,
}
impl Drop for TerminalGuard {
    fn drop(&mut self) {
        if self.mouse {
            let _ = execute!(std::io::stdout(), DisableMouseCapture);
        }
        ratatui::restore();
    }
}

/// `tui.mouse`: capture the mouse, and release it before ratatui's panic
/// hook restores the terminal, so a panic never leaves the shell capturing.
fn capture_mouse(terminal: &mut DefaultTerminal) -> Result<()> {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(std::io::stdout(), DisableMouseCapture);
        hook(info);
    }));
    execute!(terminal.backend_mut(), EnableMouseCapture).context("enabling mouse capture")
}

/// Write the queued escape sequences (clipboard, notification) after a
/// frame, through the terminal's own writer.
pub fn write_escapes(out: &mut impl Write, escapes: &mut Vec<String>) -> std::io::Result<()> {
    if escapes.is_empty() {
        return Ok(());
    }
    for sequence in escapes.drain(..) {
        out.write_all(sequence.as_bytes())?;
    }
    out.flush()
}

pub async fn run(project: Project, config: Config, respect_gitignore: bool) -> Result<()> {
    let tui = TuiConfig::from_config(&config)?;
    run_with_filter(project, config, tui, respect_gitignore, Filter::default()).await
}

pub async fn run_with_filter(
    project: Project,
    config: Config,
    tui: TuiConfig,
    respect_gitignore: bool,
    filter: Filter,
) -> Result<()> {
    // Reading the project state is the last fallible step before the terminal.
    let mut restore = startup::restore(&project, &config, &Dirs::from_env());
    if startup::discovery_picks_environment(&config) {
        restore.command_warning = startup::command_warning(&config).await;
    }
    theme::set_accent(tui.accent);
    let mut terminal = ratatui::try_init().context("initializing the terminal")?;
    let _guard = TerminalGuard { mouse: tui.mouse };
    if tui.mouse {
        capture_mouse(&mut terminal)?;
    }
    let session = Session::with_filter(project, config, respect_gitignore, filter);
    let mut app = App::with_config(session, tui);
    let (engine, mut events) = Engine::spawn();
    // Before the first frame, routed like every other effect.
    for effect in app.restore(restore, Instant::now()) {
        if effect.is_engine() {
            engine.execute(effect);
        }
    }
    let result = event_loop(&mut terminal, &mut app, &engine, &mut events).await;
    // Reap the process before the Tokio runtime and terminal ownership are released.
    engine.shutdown().await;
    result
}

/// Terminal input, engine events and the animation clock, until the session
/// exits. The clock ticks only while something animates (a run, a probe, a
/// fading toast or highlight); otherwise the screen redraws only on change.
async fn event_loop(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    engine: &Engine,
    events: &mut Receiver<CoreEvent>,
) -> Result<()> {
    let mut input = EventStream::new();
    let mut clock = tokio::time::interval(Duration::from_millis(80));
    clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut dirty = true;
    loop {
        if dirty {
            terminal
                .draw(|frame| render(frame, app))
                .context("drawing the terminal")?;
            dirty = false;
        }
        write_escapes(terminal.backend_mut(), &mut app.escapes)
            .context("writing to the terminal")?;
        let effects = tokio::select! {
            event = input.next() => match event {
                Some(Ok(Event::Key(key))) => {
                    dirty = true;
                    app.key(key, Instant::now())
                }
                Some(Ok(Event::Resize(_, _))) => {
                    dirty = true;
                    vec![]
                }
                // Capture reports every motion too; only clicks and the wheel act.
                Some(Ok(Event::Mouse(mouse))) => {
                    dirty |= matches!(
                        mouse.kind,
                        MouseEventKind::Down(_)
                            | MouseEventKind::ScrollDown
                            | MouseEventKind::ScrollUp
                    );
                    app.mouse(mouse, Instant::now())
                }
                Some(Ok(_)) => vec![],
                Some(Err(err)) => return Err(err).context("reading terminal input"),
                // Unreachable with crossterm 0.29 (ADR 0001 §9a); shutdown cancels the run.
                None => return Ok(()),
            },
            Some(event) = events.recv() => {
                dirty = true;
                app.handle(event, Instant::now())
            }
            _ = clock.tick(), if app.animating() => {
                app.tick();
                dirty = true;
                vec![]
            }
        };
        let mut exit = false;
        for effect in effects {
            if effect.is_engine() {
                engine.execute(effect);
            } else if matches!(effect, Effect::Exit) {
                exit = true;
            }
        }
        if exit {
            return Ok(());
        }
    }
}

pub fn render(frame: &mut Frame<'_>, app: &mut App) {
    let area = frame.area();
    // Filled in by the views below; a click reads what this frame drew.
    app.regions = mouse::Regions::default();
    frame.render_widget(Block::default().style(theme::text()), area);
    app.layout.width = Some(area.width);
    if area.width < layout::MIN_WIDTH || area.height < layout::MIN_HEIGHT {
        tiny(frame, app, area);
        return;
    }
    let areas = layout::areas(app, area);
    chrome::header(frame, app, areas.header);
    if let Some(explorer) = areas.explorer {
        chrome::explorer(frame, app, explorer);
    }
    if let Some(detail) = areas.detail {
        chrome::detail(frame, app, detail);
    }
    // Header and body; the footer stays lit, since it drives the modal.
    let screen = Rect {
        height: areas.footer.y - area.y,
        ..area
    };
    match app.view {
        View::Help => help::render(frame, areas.body, &mut app.help_scroll),
        View::Filters => filters_popup(frame, app, screen),
        View::Explorer => {}
    }
    dialogs::render(frame, app, screen);
    chrome::footer(frame, app, areas.footer);
}

/// Below the smallest workspace: what to do, and any modal on top.
fn tiny(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let lines = vec![
        Line::styled("robotrun", theme::accent()),
        Line::raw(""),
        Line::styled(
            format!(
                "Enlarge the terminal to at least {} × {}.",
                layout::MIN_WIDTH,
                layout::MIN_HEIGHT
            ),
            theme::text(),
        ),
        Line::styled("? help · q quits", theme::muted()),
    ];
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
    if dialogs::open(app) {
        dialogs::render(frame, app, area);
    }
}

fn filters_popup(frame: &mut Frame<'_>, app: &App, screen: Rect) {
    let title = if screen.width >= 75 {
        "Filters · preview changes, Enter applies"
    } else {
        "Filters"
    };
    let height = screen.height.saturating_sub(4).clamp(8, 28);
    let block = chrome::modal_block(title).padding(ratatui::widgets::Padding::new(2, 2, 1, 0));
    let inner = chrome::modal(frame, screen, 100, height, block);
    filters::render(frame, app, inner);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Pane;
    use crate::testing::{app_for, demo, event, set_field, small, start};
    use crossterm::event::{KeyCode, KeyEvent};
    use ratatui::{Terminal, backend::TestBackend};
    use robotrun_core::{
        execution::results::{RunResults, Status, TestResult},
        protocol::{Command, FilterField},
    };
    use std::time::{Duration, Instant};
    #[test]
    fn explorer_and_invalid_filter_explain_current_state() {
        let mut app = app_for(Project::default());
        set_field(&mut app, FilterField::Expression, "smoke AND");
        let mut terminal = Terminal::new(TestBackend::new(120, 35)).unwrap();
        terminal.draw(|frame| render(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let text: String = buffer.content().iter().map(|cell| cell.symbol()).collect();
        assert!(text.contains("robotrun"));
        assert!(text.contains("Explorer"));
        assert!(text.contains("Invalid filter:"));
        assert!(text.contains("previous valid matches"));
    }

    fn demo_app() -> App {
        demo()
    }
    fn screen(app: &mut App) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(122, 35)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..35)
            .map(|y| (0..122).map(|x| buffer[(x, y)].symbol()).collect())
            .collect()
    }

    #[test]
    fn run_counts_appear_once_and_imply_the_verdict() {
        let mut app = demo_app();
        let tests = [Status::Pass, Status::Fail, Status::Skip]
            .into_iter()
            .map(|status| TestResult {
                name: format!("{status:?} test"),
                long_name: format!("Demo.{status:?} test"),
                source: None,
                line: None,
                status,
                message: String::new(),
                start: None,
                elapsed: None,
            })
            .collect();
        let results = Ok(RunResults {
            tests,
            ..Default::default()
        });
        let (code, cancelled, elapsed) = (Some(0), false, Duration::ZERO);
        event(
            &mut app,
            CoreEvent::Finished {
                code,
                cancelled,
                elapsed,
                results,
            },
        );
        for pane in Pane::ALL {
            app.show_pane(pane);
            let rows = screen(&mut app);
            let text = rows.join("\n");
            // The header's counts and verdict pill are the run's one home.
            assert!(rows[0].contains("✓1 ✗1 ↷1"), "{}", rows[0]);
            assert!(rows[0].contains("FAILED"), "{}", rows[0]);
            assert_eq!(text.matches("✓1 ✗1 ↷1").count(), 1, "{pane:?}\n{text}");
            assert_eq!(text.matches("FAILED").count(), 1, "{pane:?}\n{text}");
            assert!(!text.contains("1 passed"), "no second count line\n{text}");
        }
    }

    #[test]
    fn focus_reads_through_border_shape() {
        // Every frame is rounded; focus is the accent border and a bold title.
        let mut app = demo_app();
        theme::set_accent(robotrun_core::config::Accent::Cyan);
        for detail_focus in [false, true] {
            app.detail_focus = detail_focus;
            let mut terminal = Terminal::new(TestBackend::new(122, 35)).unwrap();
            terminal.draw(|frame| render(frame, &mut app)).unwrap();
            let buffer = terminal.backend().buffer();
            let row: String = (0..122).map(|x| buffer[(x, 1)].symbol()).collect();
            let corners: Vec<u16> = (0..122)
                .filter(|&x| buffer[(x, 1)].symbol() == "╭")
                .collect();
            assert_eq!(corners.len(), 2, "{row}");
            assert!(!row.contains('┏'), "{row}");
            let colors: Vec<_> = corners.iter().map(|&x| buffer[(x, 1)].fg).collect();
            let expected = if detail_focus {
                [theme::MUTED, theme::accent_color()]
            } else {
                [theme::accent_color(), theme::MUTED]
            };
            assert_eq!(colors, expected, "{row}");
        }
        theme::set_accent(robotrun_core::config::Accent::Default);
    }

    #[test]
    fn workspace_preserves_explorer_for_output_and_results() {
        let mut app = demo();
        let mut terminal = Terminal::new(TestBackend::new(122, 35)).unwrap();
        // The mode pill names the focused pane; the body shows its content.
        for (pane, label, body) in [
            (Pane::Source, "SOURCE", "T01-TC01 Valid Login"),
            (Pane::Output, "OUTPUT", "No output yet"),
            (Pane::History, "HISTORY", "No runs yet"),
        ] {
            app.show_pane(pane);
            terminal.draw(|frame| render(frame, &mut app)).unwrap();
            let text: String = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect();
            assert!(text.contains("Explorer"));
            assert!(text.contains("T01 Authentication"));
            assert!(text.contains(label));
            assert!(text.contains(body), "{label} pane omitted {body:?}");
        }
        app.key(KeyEvent::from(KeyCode::Esc), Instant::now());
        app.key(KeyEvent::from(KeyCode::Char('f')), Instant::now());
        terminal.draw(|frame| render(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let text: String = buffer.content().iter().map(|cell| cell.symbol()).collect();
        assert!(
            text.contains("Explorer"),
            "popup retains visible workspace context"
        );
        assert!(text.contains("Filters · preview changes"));
        assert!(text.contains("Apply"));
        assert!(text.contains("Cancel"));
    }
    #[test]
    fn shortcut_keys_have_contrasting_badges_at_wide_and_narrow_widths() {
        let mut app = app_for(Project::default());
        for width in [122, 70, 38] {
            let mut terminal = Terminal::new(TestBackend::new(width, 24)).unwrap();
            terminal.draw(|frame| render(frame, &mut app)).unwrap();
            let buffer = terminal.backend().buffer();
            let footer: String = (0..width).map(|x| buffer[(x, 23)].symbol()).collect();
            assert!(footer.contains("Space"), "{footer}");
            assert!(
                footer.contains("help"),
                "essential actions remain visible on small terminals: {footer}"
            );
            let mut checked = false;
            for x in 0..width.saturating_sub(5) {
                let word: String = (x..x + 5).map(|x| buffer[(x, 23)].symbol()).collect();
                let cell = &buffer[(x, 23)];
                if word == "Space" && cell.fg == theme::accent_color() {
                    assert!(cell.modifier.contains(ratatui::style::Modifier::BOLD));
                    checked = true;
                }
            }
            assert!(checked);
        }
    }

    #[test]
    fn all_panes_overlays_and_tiny_terminal_render() {
        let (_directory, mut app) = small();
        start(&mut app, "sub/");
        for (width, height) in [(120, 35), (100, 30), (80, 24), (70, 20), (38, 12), (15, 5)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            for pane in Pane::ALL {
                app.pane = pane;
                for view in [View::Explorer, View::Filters, View::Help] {
                    app.view = view;
                    terminal.draw(|frame| render(frame, &mut app)).unwrap();
                }
            }
            app.view = View::Explorer;
            app.apply(vec![Command::RequestCancel], Instant::now());
            terminal.draw(|frame| render(frame, &mut app)).unwrap();
            app.apply(vec![Command::DismissCancel], Instant::now());
        }
    }
}
