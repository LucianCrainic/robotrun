//! Export the real Ratatui buffer as a portable SVG for documentation.
use anyhow::Context as _;
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{Terminal, backend::TestBackend, style::Color};
use robotrun::{
    app::{App, Pane},
    ui,
};
use robotrun_core::{
    config::Config,
    discovery,
    engine::Engine,
    protocol::{Command, FilterField},
    session::Session,
};
use std::{fmt::Write as _, path::Path, time::Instant};
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
/// A terminal theme: background, default foreground and the 16 ANSI slots.
struct Palette {
    background: &'static str,
    foreground: &'static str,
    ansi: [&'static str; 16],
}
const TOKYO_NIGHT: Palette = Palette {
    background: "#1a1b26",
    foreground: "#c0caf5",
    ansi: [
        "#15161e", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#a9b1d6",
        "#565f89", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#c0caf5",
    ],
};
const GRUVBOX_DARK: Palette = Palette {
    background: "#282828",
    foreground: "#ebdbb2",
    ansi: [
        "#282828", "#cc241d", "#98971a", "#d79921", "#458588", "#b16286", "#689d6a", "#a89984",
        "#928374", "#fb4934", "#b8bb26", "#fabd2f", "#83a598", "#d3869b", "#8ec07c", "#ebdbb2",
    ],
};
const SOLARIZED_LIGHT: Palette = Palette {
    background: "#fdf6e3",
    foreground: "#657b83",
    ansi: [
        "#073642", "#dc322f", "#859900", "#b58900", "#268bd2", "#d33682", "#2aa198", "#eee8d5",
        "#002b36", "#cb4b16", "#586e75", "#657b83", "#839496", "#6c71c4", "#93a1a1", "#fdf6e3",
    ],
};
/// RobotRun draws with the terminal's own palette, so documentation renders
/// it through a representative theme. `ROBOTRUN_SNAPSHOT_PALETTE` picks one
/// (`tokyonight`, `gruvbox`, `solarized-light`) to review other themes.
fn palette() -> Result<&'static Palette> {
    match std::env::var("ROBOTRUN_SNAPSHOT_PALETTE").as_deref() {
        Err(_) | Ok("tokyonight") => Ok(&TOKYO_NIGHT),
        Ok("gruvbox") => Ok(&GRUVBOX_DARK),
        Ok("solarized-light") => Ok(&SOLARIZED_LIGHT),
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
#[tokio::main]
async fn main() -> Result<()> {
    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "docs/explorer.svg".into());
    let mode = std::env::args().nth(2).unwrap_or_else(|| "source".into());
    if !matches!(mode.as_str(), "source" | "filters" | "output" | "results") {
        anyhow::bail!("Unknown snapshot mode {mode}; choose source, filters, output or results");
    }
    let executes = matches!(mode.as_str(), "output" | "results");
    // The demo lives at the workspace root; canonical so its grandparent is that root.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/demo")
        .canonicalize()?;
    let mut project = discovery::discover(&root, true)?;
    let artifacts = tempfile::tempdir()?;
    let mut config = Config::default();
    if executes {
        config.python = Some(std::env::var("ROBOTRUN_TEST_PYTHON").map_err(|_| anyhow::anyhow!("Output/results snapshots execute the demo. Set ROBOTRUN_TEST_PYTHON to a Robot 7.x Python executable."))?);
        config.output_dir = artifacts.path().join("results");
        config.extra_args = vec!["--consolewidth".into(), "58".into()];
    } else {
        // Use project-relative paths for a portable documentation screenshot.
        // Only the Source pane shows test paths; a run needs the real ones.
        let base = root.parent().unwrap().parent().unwrap();
        for test in &mut project.tests {
            test.path = test.path.strip_prefix(base)?.to_owned();
        }
    }
    let mut app = App::new(Session::new(project, config, true));
    let select = |app: &mut App, id: &str| {
        if !app.session.selected().contains(id) {
            let key = id.to_owned();
            app.apply(vec![Command::ToggleSelection { key }], Instant::now());
        }
    };
    let id_of = |app: &App, name: &str| {
        let tests = &app.session.project().tests;
        tests
            .iter()
            .find(|test| test.name == name)
            .unwrap()
            .id
            .clone()
    };
    if executes {
        // Run one family by selection, as a user picking tests would.
        let family: Vec<_> = (app.session.project().tests.iter())
            .filter(|test| test.name.starts_with("T01-"))
            .map(|test| test.id.clone())
            .collect();
        for id in &family {
            select(&mut app, id);
        }
        let (engine, mut events) = Engine::spawn();
        let mut effects = app.apply(
            vec![Command::ReviewSelection, Command::ConfirmRun],
            Instant::now(),
        );
        while app.session.run().active() {
            for effect in effects.drain(..) {
                engine.execute(effect);
            }
            let event = events.recv().await.context("the engine stopped")?;
            effects = app.handle(event, Instant::now());
        }
        engine.shutdown().await;
        anyhow::ensure!(app.session.run().exit_code.is_some(), "{}", app.notice);
        // Document the settled screen, not the transient status flashes.
        app.flashes.clear();
        app.finished_at = None;
        if mode == "results" {
            app.show_pane(Pane::History);
        } else {
            // Show the actual demo's PASS/FAIL/SKIP lines rather than long artifact paths.
            app.follow_output = false;
            app.log_scroll = app.session.run().logs.len().saturating_sub(20);
        }
    }
    let first = id_of(&app, "T01-TC01 Valid Login");
    select(&mut app, &first);
    app.cursor = app.session.tree().row_of(&first).unwrap();
    if !executes {
        // A chosen pair: the rest of the tree recedes as outside the run.
        let pair = id_of(&app, "T01-TC03 Account Locks After Three Attempts");
        select(&mut app, &pair);
        app.notice = "Choose tests · Space selects · r reviews a run".into();
    }
    if mode == "filters" {
        app.key(KeyEvent::from(KeyCode::Char('f')), Instant::now());
        let filter = Command::SetFilterField {
            field: FilterField::Expression,
            value: "(smoke OR integration) AND NOT unstable".into(),
        };
        app.apply(vec![filter], Instant::now());
    }
    let mut terminal = Terminal::new(TestBackend::new(122, 35))?;
    terminal.draw(|frame| ui::render(frame, &mut app))?;
    let buffer = terminal.backend().buffer();
    // A `.txt` target writes the plain cell symbols, handy for quick review.
    if output.ends_with(".txt") {
        let mut text = String::new();
        for y in 0..35u16 {
            for x in 0..122u16 {
                text.push_str(buffer[(x, y)].symbol());
            }
            text.push('\n');
        }
        std::fs::write(&output, text)?;
        println!("{output}");
        return Ok(());
    }
    let palette = palette()?;
    let (background, foreground) = (palette.background, palette.foreground);
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1240\" height=\"650\" viewBox=\"0 0 1240 650\"><rect width=\"1240\" height=\"650\" rx=\"12\" fill=\"{background}\"/><g font-family=\"DejaVu Sans Mono,monospace\" font-size=\"14\" xml:space=\"preserve\">",
    );
    for y in 0..35u16 {
        for x in 0..122u16 {
            let cell = &buffer[(x, y)];
            let px = 10 + x as usize * 10;
            let py = 10 + y as usize * 18;
            let (mut fg, mut bg) = (
                color(palette, cell.fg, foreground),
                color(palette, cell.bg, background),
            );
            if cell.modifier.contains(ratatui::style::Modifier::REVERSED) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if bg != background {
                write!(
                    svg,
                    "<rect x=\"{px}\" y=\"{py}\" width=\"10\" height=\"18\" fill=\"{bg}\"/>"
                )?;
            }
            if cell.symbol() != " " {
                use ratatui::style::Modifier;
                let mut weight = String::new();
                if cell.modifier.contains(Modifier::BOLD) {
                    weight.push_str(" font-weight=\"bold\"");
                }
                // Terminals draw SGR dim (faint) at reduced intensity.
                if cell.modifier.contains(Modifier::DIM) {
                    weight.push_str(" fill-opacity=\"0.45\"");
                }
                if cell.modifier.contains(Modifier::UNDERLINED) {
                    weight.push_str(" text-decoration=\"underline\"");
                }
                write!(
                    svg,
                    "<text x=\"{px}\" y=\"{}\" fill=\"{}\"{weight}>{}</text>",
                    py + 14,
                    fg,
                    escape(cell.symbol())
                )?;
            }
        }
    }
    svg.push_str("</g></svg>\n");
    std::fs::write(&output, svg)?;
    println!("{output}");
    Ok(())
}
