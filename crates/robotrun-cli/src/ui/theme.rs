//! Design tokens (docs/design/tui-v2.md "Tokens"), glyphs and small styling
//! helpers shared by every view.
//!
//! Every color is a slot of the terminal's own ANSI palette, so RobotRun
//! follows the user's theme (gruvbox, tokyonight, solarized…, light or dark).
//! `Reset` is the terminal's default foreground; `DarkGray` is ANSI "bright
//! black", which themes reserve for secondary text. No color here is fixed RGB.
//!
//! Each hue has a role, as in the TUIs people keep open all day:
//! - green, red, yellow: test status (rows, pills, counts, gauge);
//! - the accent (blue unless chosen): focus, cursor, the active tab;
//! - yellow, bold: keys, wherever they are named;
//! - cyan: numbers and time, the environment, locations;
//! - magenta: identity — the logo, run ids, headings, tags.
use crate::config::{Colors, Rgb};
use ratatui::{
    buffer::Buffer,
    style::{Color, Modifier, Style},
    text::{Line, Span},
};
use robotrun_core::{
    config::{Accent, IconStyle},
    execution::results::Status,
};
#[cfg(not(test))]
use std::sync::atomic::{AtomicU8, Ordering};

/// `fg`: text.
pub const FG: Color = Color::Reset;
/// `muted`: unfocused borders, secondary text, guides.
pub const MUTED: Color = Color::DarkGray;
/// `pass` / `fail` / `skip`: test status (rows, pills, counts, gauge segments).
pub const PASS: Color = Color::Green;
pub const FAIL: Color = Color::Red;
pub const SKIP: Color = Color::Yellow;
/// `info`: counts, durations and ages, the environment, file locations.
pub const INFO: Color = Color::Cyan;
/// `special`: identity — the logo, run ids, headings, tags.
pub const SPECIAL: Color = Color::Magenta;
/// `key`: a key's name in the footer, the help and dialogs.
pub const KEY: Color = Color::Yellow;
/// Directories in the tree and links between places.
pub const BLUE: Color = Color::Blue;
/// Syntax hues.
pub const CYAN: Color = Color::Cyan;
pub const MAGENTA: Color = Color::Magenta;
/// Older names, kept for the views that still use them.
pub const GREEN: Color = PASS;
pub const RED: Color = FAIL;
pub const YELLOW: Color = SKIP;

#[cfg(not(test))]
static ACCENT: AtomicU8 = AtomicU8::new(Accent::Default as u8);
const ACCENTS: [Accent; 8] = [
    Accent::Default,
    Accent::Red,
    Accent::Green,
    Accent::Yellow,
    Accent::Blue,
    Accent::Magenta,
    Accent::Cyan,
    Accent::Mono,
];
// Unit tests run in parallel threads: a test that picks an accent must not
// recolor the frames another test is checking, so there it is per thread.
#[cfg(test)]
thread_local! {
    static TEST_ACCENT: std::cell::Cell<u8> = const { std::cell::Cell::new(Accent::Default as u8) };
}
/// Choose the accent once at startup; every view reads it while drawing.
pub fn set_accent(accent: Accent) {
    #[cfg(test)]
    TEST_ACCENT.with(|cell| cell.set(accent as u8));
    #[cfg(not(test))]
    ACCENT.store(accent as u8, Ordering::Relaxed);
}
fn accent_index() -> usize {
    #[cfg(test)]
    let index = TEST_ACCENT.with(std::cell::Cell::get);
    #[cfg(not(test))]
    let index = ACCENT.load(Ordering::Relaxed);
    usize::from(index)
}
pub fn accent_slot(accent: Accent) -> Color {
    match accent {
        Accent::Default | Accent::Blue => Color::Blue,
        Accent::Red => Color::Red,
        Accent::Green => Color::Green,
        Accent::Yellow => Color::Yellow,
        Accent::Magenta => Color::Magenta,
        Accent::Cyan => Color::Cyan,
        Accent::Mono => Color::Reset,
    }
}
/// The configured accent color: the palette's blue unless chosen.
pub fn accent_color() -> Color {
    accent_slot(ACCENTS.get(accent_index()).copied().unwrap_or_default())
}
/// Variables in source.
pub fn variable_color() -> Color {
    Color::Yellow
}

/// `fg`
pub fn text() -> Style {
    Style::default().fg(FG)
}
/// `muted`
pub fn muted() -> Style {
    Style::default().fg(MUTED)
}
/// `dim`: idle statuses, faded rows, empty states.
pub fn dim() -> Style {
    Style::default().fg(MUTED).add_modifier(Modifier::DIM)
}
/// `accent`: focus, cursor marker, selection, keys, running row.
pub fn accent() -> Style {
    Style::default()
        .fg(accent_color())
        .add_modifier(Modifier::BOLD)
}
pub fn fg(color: Color) -> Style {
    Style::default().fg(color)
}
pub fn bold(color: Color) -> Style {
    fg(color).add_modifier(Modifier::BOLD)
}
/// The focused pane's border is the accent; every other border is muted.
pub fn border(focused: bool) -> Style {
    if focused { fg(accent_color()) } else { muted() }
}
/// The focused pane's title is bold accent; others muted.
pub fn title(focused: bool) -> Style {
    if focused { accent() } else { muted() }
}

/// Keys read as keys through color and weight alone, on any background.
pub fn key_style() -> Style {
    bold(KEY)
}
/// `info`: numbers, durations, the environment, locations.
pub fn info() -> Style {
    fg(INFO)
}
/// `special`: the logo, run ids, headings.
pub fn special() -> Style {
    bold(SPECIAL)
}
pub fn keycap(key: &str) -> Span<'static> {
    Span::styled(key.to_owned(), key_style())
}
/// A filled badge. Reversing a palette color draws the text in the
/// terminal's own background color, so it stays legible on light and dark themes.
pub fn chip(color: Color) -> Style {
    Style::default()
        .fg(color)
        .add_modifier(Modifier::REVERSED | Modifier::BOLD)
}
pub fn pill(text: impl Into<String>, color: Color) -> Span<'static> {
    Span::styled(format!(" {} ", text.into()), chip(color))
}

pub fn status_color(status: Status) -> Color {
    match status {
        Status::Pass => PASS,
        Status::Fail => FAIL,
        Status::Skip => SKIP,
    }
}
pub fn status_label(status: Status) -> &'static str {
    match status {
        Status::Pass => "PASS",
        Status::Fail => "FAIL",
        Status::Skip => "SKIP",
    }
}

/// A fresh status change tints its row in the status color for the first
/// part of the flash, then settles. Text only: a run that finishes many tests
/// at once must not turn the tree into a wall of solid color.
pub fn flash_band(flash: Option<(Status, f32)>) -> Option<Style> {
    flash
        .filter(|(_, strength)| *strength > 0.4)
        .map(|(status, _)| bold(status_color(status)))
}

/// `cursor`, focused: the row text reversed, a band of the accent (by default
/// the terminal's own foreground on its own background). A gray fill is not
/// safe here, since some themes make "bright black" their background.
pub fn cursor() -> Style {
    chip(accent_color())
}
/// The unfocused cursor: a muted bar at the row's left edge.
pub const CURSOR_BAR: &str = "▌";

/// Style a full-width row. `cursor` is `Some(focused)` on the cursor row: a
/// focused cursor is a solid band over the whole width; an unfocused one
/// replaces the row's first cell (its gutter) with a muted bar. A fresh flash
/// tints the row's text, or colors the band when it lands on the cursor row.
pub fn row<'a>(
    mut line: Line<'a>,
    width: usize,
    cursor: Option<bool>,
    flash: Option<Style>,
) -> Line<'a> {
    if cursor == Some(false) {
        if let Some(first) = line.spans.first_mut()
            && first.content.starts_with(' ')
        {
            let rest = first.content[1..].to_owned();
            let style = first.style;
            line.spans.remove(0);
            if !rest.is_empty() {
                line.spans.insert(0, Span::styled(rest, style));
            }
            line.spans.insert(0, Span::styled(CURSOR_BAR, muted()));
        }
        if let Some(tint) = flash {
            for span in line.spans.iter_mut().skip(1) {
                span.style = span.style.patch(tint);
            }
        }
        return line;
    }
    let style = match (cursor == Some(true), flash) {
        (false, None) => return line,
        (false, Some(tint)) => tint,
        (true, None) => self::cursor(),
        (true, Some(tint)) => self::cursor().patch(Style {
            fg: tint.fg,
            ..Style::default()
        }),
    };
    if cursor == Some(true) {
        let pad = width.saturating_sub(line.width());
        line.spans.push(Span::raw(" ".repeat(pad)));
    }
    for span in &mut line.spans {
        let mut modifiers = span.style.add_modifier;
        // The cursor band stays solid even on a row drawn faint.
        if cursor == Some(true) {
            modifiers.remove(Modifier::DIM);
        }
        span.style = Style::default().add_modifier(modifiers).patch(style);
    }
    line
}

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
/// Frame of a braille spinner, advancing every 80 ms of `elapsed`.
pub fn spinner(elapsed: std::time::Duration) -> &'static str {
    SPINNER[(elapsed.as_millis() / 80) as usize % SPINNER.len()]
}

/// Glyphs (docs/design/tui-v2.md "Glyphs"). Every glyph is one terminal cell,
/// or empty when a set has no equivalent and the renderer should omit it.
pub struct Icons {
    pub expanded: &'static str,
    pub collapsed: &'static str,
    pub folder: &'static str,
    pub folder_open: &'static str,
    pub suite: &'static str,
    pub pass: &'static str,
    pub fail: &'static str,
    pub skip: &'static str,
    pub idle: &'static str,
    pub queued: &'static str,
    /// Selection marker; only selected rows carry it.
    pub selected: &'static str,
    /// A half-filled `selected`: some of a group's tests are selected.
    pub partial: &'static str,
    /// The running row's marker at the status column's left.
    pub running: &'static str,
    pub merge: &'static str,
    pub pin: &'static str,
    pub viewed: &'static str,
    pub environment: &'static str,
    pub warning: &'static str,
    pub tag: &'static str,
    pub file: &'static str,
    pub logo: &'static str,
}
const UNICODE: Icons = Icons {
    expanded: "▾",
    collapsed: "▸",
    // The chevron alone marks a directory.
    folder: "",
    folder_open: "",
    suite: "≡",
    pass: "✓",
    fail: "✗",
    skip: "↷",
    idle: "·",
    queued: "◌",
    selected: "●",
    partial: "◐",
    running: "▐",
    merge: "⋈",
    pin: "⚑",
    viewed: "»",
    environment: "⬢",
    warning: "!",
    tag: "#",
    file: "§",
    logo: "◆",
};
const NERD: Icons = Icons {
    expanded: "\u{f107}",
    collapsed: "\u{f105}",
    folder: "\u{f07b}",
    folder_open: "\u{f07c}",
    suite: "\u{f15c}",
    pass: "\u{f058}",
    fail: "\u{f057}",
    skip: "\u{f05e}",
    idle: "\u{f10c}",
    queued: "\u{f017}",
    selected: "\u{f111}",
    partial: "\u{f042}",
    running: "▐",
    merge: "\u{f126}",
    pin: "\u{f08d}",
    viewed: "\u{f054}",
    environment: "\u{e73c}",
    warning: "\u{f071}",
    tag: "\u{f02b}",
    file: "\u{f15b}",
    logo: "\u{f06a9}",
};
pub fn icons(style: IconStyle) -> &'static Icons {
    match style {
        IconStyle::Unicode => &UNICODE,
        IconStyle::Nerd => &NERD,
    }
}
impl Icons {
    pub fn status(&self, status: Status) -> &'static str {
        match status {
            Status::Pass => self.pass,
            Status::Fail => self.fail,
            Status::Skip => self.skip,
        }
    }
}

/// `[tui.colors]` resolved: the colors that replace terminal palette slots.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Palette {
    foreground: Option<Color>,
    background: Option<Color>,
    /// ANSI 0 to 15.
    ansi: [Option<Color>; 16],
}
impl Palette {
    pub fn new(colors: &Colors) -> Self {
        let rgb = |color: Option<Rgb>| color.map(|Rgb(r, g, b)| Color::Rgb(r, g, b));
        let mut ansi = [None; 16];
        for (slot, color) in (ansi.iter_mut()).zip(
            colors
                .normal
                .slots()
                .into_iter()
                .chain(colors.bright.slots()),
        ) {
            *slot = rgb(color);
        }
        Self {
            foreground: rgb(colors.primary.foreground),
            background: rgb(colors.primary.background),
            ansi,
        }
    }
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
    /// `color` as drawn: a configured slot's RGB, else the terminal's own.
    fn map(&self, color: Color, background: bool) -> Color {
        let slot = match color {
            Color::Reset if background => return self.background.unwrap_or(color),
            Color::Reset => return self.foreground.unwrap_or(color),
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
            Color::Indexed(index) if index < 16 => usize::from(index),
            _ => return color,
        };
        self.ansi[slot].unwrap_or(color)
    }
    /// Recolor a drawn frame: the views name palette slots only, so one pass
    /// over the cells applies the theme everywhere.
    pub fn apply(&self, buffer: &mut Buffer) {
        if self.is_empty() {
            return;
        }
        for cell in &mut buffer.content {
            cell.fg = self.map(cell.fg, false);
            cell.bg = self.map(cell.bg, true);
            // The default underline follows the text, whatever its color.
            if cell.underline_color != Color::Reset {
                cell.underline_color = self.map(cell.underline_color, false);
            }
        }
    }
}

static PALETTE: std::sync::OnceLock<Palette> = std::sync::OnceLock::new();
/// Choose the palette once at startup (`tui.colors`).
pub fn set_colors(colors: &Colors) {
    let _ = PALETTE.set(Palette::new(colors));
}
/// Apply the configured palette, if any, to a drawn frame.
pub fn recolor(buffer: &mut Buffer) {
    if let Some(palette) = PALETTE.get() {
        palette.apply(buffer);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn configured_colors_replace_their_palette_slots_and_nothing_else() {
        let colors: crate::config::Colors = toml::from_str(
            "[primary]\nforeground = \"#ebdbb2\"\nbackground = \"0x282828\"\n[normal]\nred = \"#cc241d\"\n[bright]\nblack = \"#928374\"\n",
        )
        .unwrap();
        let palette = Palette::new(&colors);
        let mut buffer = Buffer::empty(ratatui::layout::Rect::new(0, 0, 5, 1));
        let cells = [
            (Color::Reset, Color::Reset),
            (FAIL, Color::Reset),
            (MUTED, Color::Indexed(1)),
            (PASS, Color::Rgb(1, 2, 3)),
            (Color::Indexed(9), Color::Indexed(200)),
        ];
        for (x, (fg, bg)) in cells.into_iter().enumerate() {
            buffer.content[x].fg = fg;
            buffer.content[x].bg = bg;
        }
        palette.apply(&mut buffer);
        let drawn: Vec<_> = buffer
            .content
            .iter()
            .map(|cell| (cell.fg, cell.bg))
            .collect();
        assert_eq!(
            drawn,
            [
                (Color::Rgb(0xeb, 0xdb, 0xb2), Color::Rgb(0x28, 0x28, 0x28)),
                (Color::Rgb(0xcc, 0x24, 0x1d), Color::Rgb(0x28, 0x28, 0x28)),
                (Color::Rgb(0x92, 0x83, 0x74), Color::Rgb(0xcc, 0x24, 0x1d)),
                // Unset slots and fixed colors stay as they are.
                (PASS, Color::Rgb(1, 2, 3)),
                (Color::Indexed(9), Color::Indexed(200)),
            ]
        );
        // Nothing configured: the terminal's own palette, untouched.
        assert!(Palette::new(&Default::default()).is_empty());
    }

    #[test]
    fn colors_are_hex_as_in_alacritty() {
        assert_eq!("#FF8000".parse(), Ok(Rgb(255, 128, 0)));
        assert_eq!("0x0a0b0c".parse(), Ok(Rgb(10, 11, 12)));
        for bad in ["red", "#fff", "ff8000", "#gg0000", "0x12345678"] {
            assert!(bad.parse::<Rgb>().is_err(), "{bad}");
        }
    }

    use super::*;
    #[test]
    fn every_glyph_is_one_cell_wide() {
        for set in [&UNICODE, &NERD] {
            for glyph in [
                set.expanded,
                set.collapsed,
                set.folder,
                set.folder_open,
                set.suite,
                set.pass,
                set.fail,
                set.skip,
                set.idle,
                set.queued,
                set.selected,
                set.partial,
                set.running,
                set.merge,
                set.pin,
                set.viewed,
                set.environment,
                set.warning,
                set.tag,
                set.file,
                set.logo,
            ]
            .into_iter()
            .chain(SPINNER)
            .filter(|glyph| !glyph.is_empty())
            {
                assert_eq!(Span::raw(glyph).width(), 1, "{glyph:?}");
            }
        }
    }
    #[test]
    fn colors_come_from_the_terminal_palette() {
        let accents = ACCENTS.map(accent_slot);
        for color in [
            FG, MUTED, PASS, FAIL, SKIP, INFO, SPECIAL, KEY, BLUE, CYAN, MAGENTA,
        ]
        .into_iter()
        .chain(accents)
        {
            assert!(
                !matches!(color, Color::Rgb(..) | Color::Indexed(..)),
                "{color:?}"
            );
        }
        // The token table: dim is muted and faint; accent is bold.
        assert_eq!(dim().fg, Some(MUTED));
        assert!(dim().add_modifier.contains(Modifier::DIM));
        assert!(accent().add_modifier.contains(Modifier::BOLD));
    }
    #[test]
    fn accent_defaults_to_the_palettes_blue_and_mono_is_the_foreground() {
        assert_eq!(accent_slot(Accent::default()), Color::Blue);
        assert_eq!(accent_slot(Accent::Mono), Color::Reset);
        for (index, accent) in ACCENTS.into_iter().enumerate() {
            assert_eq!(accent as usize, index, "{accent:?}");
        }
    }
    #[test]
    fn flashes_tint_then_settle_and_the_cursor_band_covers_the_row() {
        assert!(flash_band(Some((Status::Pass, 0.9))).is_some());
        assert!(flash_band(Some((Status::Pass, 0.2))).is_none());
        let line = row(
            Line::from(vec![Span::styled("·", dim())]),
            4,
            Some(true),
            None,
        );
        assert_eq!(line.width(), 4);
        for span in &line.spans {
            assert_eq!(span.style.fg, Some(accent_color()));
            assert!(span.style.add_modifier.contains(Modifier::REVERSED));
            assert!(!span.style.add_modifier.contains(Modifier::DIM));
        }
        let failed = flash_band(Some((Status::Fail, 1.0)));
        let line = row(Line::raw("x"), 4, None, failed);
        assert_eq!(line.width(), 1, "a flash off the cursor adds no fill");
        assert_eq!(line.spans[0].style.fg, Some(RED));
        assert!(
            !line.spans[0]
                .style
                .add_modifier
                .contains(Modifier::REVERSED)
        );
        let line = row(Line::raw("x"), 2, Some(true), failed);
        assert_eq!(
            line.spans[0].style.fg,
            Some(RED),
            "a flash colors the cursor band"
        );
        assert!(
            line.spans[0]
                .style
                .add_modifier
                .contains(Modifier::REVERSED)
        );
        // Unfocused: the gutter becomes a muted bar, nothing else changes.
        let line = row(Line::raw(" x"), 6, Some(false), None);
        assert_eq!(line.to_string(), "▌x");
        assert_eq!(line.spans[0].style.fg, Some(MUTED));
        assert!(
            !line.spans[1]
                .style
                .add_modifier
                .contains(Modifier::REVERSED)
        );
    }
}
