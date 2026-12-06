//! Palette, glyphs and small styling helpers shared by every view.
use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::BorderType,
};
use robotrun_core::{
    config::{Accent, IconStyle},
    execution::results::Status,
};
use std::sync::atomic::{AtomicU8, Ordering};

// Every color is a slot of the terminal's own palette, so RobotRun follows
// the user's theme (light or dark) instead of imposing one. `Reset` is the
// terminal's default foreground; `DarkGray` is ANSI "bright black", which
// themes reserve for secondary text. No color here is fixed RGB.
//
// Hues carry meaning (green passes, red fails, yellow skips), so the chrome
// (focus, cursor, keys) defaults to the terminal's own foreground. A theme
// such as gruvbox keeps its character instead of being painted in one slot.
pub const FG: Color = Color::Reset;
pub const SUBTLE: Color = Color::Reset;
pub const MUTED: Color = Color::DarkGray;
pub const DIM: Color = Color::DarkGray;
pub const GREEN: Color = Color::Green;
pub const YELLOW: Color = Color::Yellow;
pub const RED: Color = Color::Red;
pub const BLUE: Color = Color::Blue;
pub const AQUA: Color = Color::Cyan;
pub const PURPLE: Color = Color::Magenta;

static ACCENT: AtomicU8 = AtomicU8::new(Accent::Default as u8);
const ACCENTS: [Accent; 7] = [
    Accent::Default,
    Accent::Red,
    Accent::Green,
    Accent::Yellow,
    Accent::Blue,
    Accent::Magenta,
    Accent::Cyan,
];
/// Choose the accent once at startup; every view reads it while drawing.
pub fn set_accent(accent: Accent) {
    ACCENT.store(accent as u8, Ordering::Relaxed);
}
pub fn accent_slot(accent: Accent) -> Color {
    match accent {
        Accent::Default => Color::Reset,
        Accent::Red => RED,
        Accent::Green => GREEN,
        Accent::Yellow => YELLOW,
        Accent::Blue => BLUE,
        Accent::Magenta => PURPLE,
        Accent::Cyan => AQUA,
    }
}
/// The configured accent color: the terminal foreground unless chosen.
pub fn accent_color() -> Color {
    let index = ACCENT.load(Ordering::Relaxed) as usize;
    accent_slot(ACCENTS.get(index).copied().unwrap_or_default())
}

pub fn text() -> Style {
    Style::default().fg(FG)
}
pub fn muted() -> Style {
    Style::default().fg(MUTED)
}
pub fn subtle() -> Style {
    Style::default().fg(SUBTLE)
}
pub fn dim() -> Style {
    Style::default().fg(DIM)
}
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
pub fn border(focused: bool) -> Style {
    Style::default().fg(if focused { accent_color() } else { DIM })
}
pub fn title(focused: bool) -> Style {
    if focused { accent() } else { muted() }
}
/// Focus reads through shape as well as color: the focused card is drawn
/// heavy, the other thin and rounded. This holds on themes whose foreground
/// and "bright black" are close, and with `NO_COLOR`.
pub fn border_type(focused: bool) -> BorderType {
    if focused {
        BorderType::Thick
    } else {
        BorderType::Rounded
    }
}

/// Keys read as keys through color and weight alone, on any background.
pub fn key_style() -> Style {
    accent()
}
pub fn keycap(key: &str) -> Span<'static> {
    Span::styled(format!(" {key} "), key_style())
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
        Status::Pass => GREEN,
        Status::Fail => RED,
        Status::Skip => YELLOW,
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

/// The focused cursor row: a reversed band of the accent, which by default
/// is the terminal's own foreground on its own background. A gray fill is
/// not safe here, since some themes make "bright black" their background.
pub fn cursor() -> Style {
    chip(accent_color())
}

/// Style a full-width row. The cursor is a solid band; a fresh flash tints
/// the row's text, or colors the band when it lands on the cursor row.
/// Every span takes the same style so the row reads as one surface.
pub fn row<'a>(mut line: Line<'a>, width: usize, cursor: bool, flash: Option<Style>) -> Line<'a> {
    let style = match (cursor, flash) {
        (false, None) => return line,
        (false, Some(tint)) => tint,
        (true, None) => self::cursor(),
        (true, Some(tint)) => self::cursor().patch(Style {
            fg: tint.fg,
            ..Style::default()
        }),
    };
    if cursor {
        let pad = width.saturating_sub(line.width());
        line.spans.push(Span::raw(" ".repeat(pad)));
    }
    for span in &mut line.spans {
        let mut modifiers = span.style.add_modifier;
        // The cursor band stays solid even on a row drawn faint.
        if cursor {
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

/// Explorer and status glyphs. Every glyph is one terminal cell, or empty
/// when a set has no equivalent and the renderer should omit it.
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
    pub checked: &'static str,
    pub partial: &'static str,
    pub unchecked: &'static str,
    pub tag: &'static str,
    pub file: &'static str,
    pub logo: &'static str,
}
const UNICODE: Icons = Icons {
    expanded: "▾",
    collapsed: "▸",
    // The chevron alone marks a directory; boxes are reserved for selection.
    folder: "",
    folder_open: "",
    suite: "≡",
    pass: "✓",
    fail: "✗",
    skip: "↷",
    idle: "·",
    queued: "◦",
    checked: "■",
    partial: "◧",
    unchecked: "□",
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
    checked: "\u{f14a}",
    partial: "\u{f146}",
    unchecked: "\u{f096}",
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

#[cfg(test)]
mod tests {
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
                set.checked,
                set.partial,
                set.unchecked,
                set.tag,
                set.file,
                set.logo,
            ]
            .into_iter()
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
            FG, SUBTLE, MUTED, DIM, GREEN, YELLOW, RED, BLUE, AQUA, PURPLE,
        ]
        .into_iter()
        .chain(accents)
        {
            assert!(
                !matches!(color, Color::Rgb(..) | Color::Indexed(..)),
                "{color:?}"
            );
        }
    }
    #[test]
    fn accent_defaults_to_the_terminal_foreground() {
        assert_eq!(accent_slot(Accent::default()), Color::Reset);
        for (index, accent) in ACCENTS.into_iter().enumerate() {
            assert_eq!(accent as usize, index, "{accent:?}");
        }
    }
    #[test]
    fn flashes_tint_then_settle_and_the_cursor_band_covers_the_row() {
        assert!(flash_band(Some((Status::Pass, 0.9))).is_some());
        assert!(flash_band(Some((Status::Pass, 0.2))).is_none());
        let line = row(Line::from(vec![Span::styled("·", dim())]), 4, true, None);
        assert_eq!(line.width(), 4);
        for span in &line.spans {
            assert_eq!(span.style.fg, Some(accent_color()));
            assert!(span.style.add_modifier.contains(Modifier::REVERSED));
        }
        let failed = flash_band(Some((Status::Fail, 1.0)));
        let line = row(Line::raw("x"), 4, false, failed);
        assert_eq!(line.width(), 1, "a flash off the cursor adds no fill");
        assert_eq!(line.spans[0].style.fg, Some(RED));
        assert!(
            !line.spans[0]
                .style
                .add_modifier
                .contains(Modifier::REVERSED)
        );
        let line = row(Line::raw("x"), 2, true, failed);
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
    }
}
