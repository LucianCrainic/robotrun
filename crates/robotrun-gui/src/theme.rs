//! Light and dark appearance. `Palette` holds RobotRun's semantic colours
//! (surfaces, text, status roles); `apply` installs it and recolours the
//! gpui-component `Theme` to match, so kit widgets and our own views agree.
use crate::view_model::Role;
use gpui::{App, Global, Hsla, Window, WindowAppearance, rgb};
use gpui_component::{Theme, ThemeMode};
use robotrun_core::config::Accent;

/// What the user chose; `System` follows the OS appearance live.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePreference {
    /// Accepted `--theme` spellings, in declaration order.
    pub const NAMES: [&'static str; 3] = ["system", "light", "dark"];

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "system" | "auto" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }

    /// Whether this preference draws dark, given the system appearance.
    pub fn is_dark(self, appearance: WindowAppearance) -> bool {
        match self {
            Self::System => matches!(
                appearance,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
            Self::Light => false,
            Self::Dark => true,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

/// RobotRun's colours for one appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// Window background, behind the panels.
    pub canvas: Hsla,
    /// Panels.
    pub surface: Hsla,
    /// Cards and sheets on a panel.
    pub raised: Hsla,
    /// Inset areas: console, code, inputs.
    pub sunken: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub subtle: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub on_accent: Hsla,
    pub hover: Hsla,
    pub pass: Hsla,
    pub fail: Hsla,
    pub skip: Hsla,
    pub idle: Hsla,
    pub shadow: Hsla,
}

impl Global for Palette {}

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

fn alpha(color: Hsla, a: f32) -> Hsla {
    Hsla { a, ..color }
}

/// The accent hue for each configured accent (Default is RobotRun indigo).
fn accent_hex(accent: Accent, dark: bool) -> u32 {
    match (accent, dark) {
        (Accent::Default, true) => 0x8b93ff,
        (Accent::Default, false) => 0x4f5bd5,
        (Accent::Red, true) => 0xff7b72,
        (Accent::Red, false) => 0xcf222e,
        (Accent::Green, true) => 0x56d364,
        (Accent::Green, false) => 0x1a7f37,
        (Accent::Yellow, true) => 0xe3b341,
        (Accent::Yellow, false) => 0x9a6700,
        (Accent::Blue, true) => 0x58a6ff,
        (Accent::Blue, false) => 0x0969da,
        (Accent::Magenta, true) => 0xd2a8ff,
        (Accent::Magenta, false) => 0x8250df,
        (Accent::Cyan, true) => 0x56d4dd,
        (Accent::Cyan, false) => 0x1b7c83,
        // Mono follows the text colour, like the TUI's terminal foreground.
        (Accent::Mono, true) => 0xd0d7e2,
        (Accent::Mono, false) => 0x2b313a,
    }
}

impl Palette {
    pub fn light(accent: Accent) -> Self {
        let accent = hex(accent_hex(accent, false));
        Self {
            dark: false,
            canvas: hex(0xeef0f4),
            surface: hex(0xf8f9fb),
            raised: hex(0xffffff),
            sunken: hex(0xf1f3f6),
            border: hex(0xe1e4ea),
            border_strong: hex(0xc9ced8),
            text: hex(0x1b1f24),
            muted: hex(0x5b6573),
            subtle: hex(0x8a93a1),
            accent,
            accent_soft: alpha(accent, 0.12),
            on_accent: hex(0xffffff),
            hover: alpha(hex(0x1b1f24), 0.05),
            pass: hex(0x1a7f37),
            fail: hex(0xcf222e),
            skip: hex(0xbf8700),
            idle: hex(0xb4bcc8),
            shadow: alpha(hex(0x1b1f24), 0.10),
        }
    }

    pub fn dark(accent: Accent) -> Self {
        let accent = hex(accent_hex(accent, true));
        Self {
            dark: true,
            canvas: hex(0x0b0e13),
            surface: hex(0x11151c),
            raised: hex(0x171c24),
            sunken: hex(0x0d1117),
            border: hex(0x232a35),
            border_strong: hex(0x313a47),
            text: hex(0xe6eaf0),
            muted: hex(0x98a2b3),
            subtle: hex(0x667085),
            accent,
            accent_soft: alpha(accent, 0.16),
            on_accent: hex(0x0b0e13),
            hover: alpha(hex(0xffffff), 0.05),
            pass: hex(0x3fb950),
            fail: hex(0xf85149),
            skip: hex(0xd29922),
            idle: hex(0x3a4350),
            shadow: alpha(hex(0x000000), 0.45),
        }
    }

    pub fn new(dark: bool, accent: Accent) -> Self {
        if dark {
            Self::dark(accent)
        } else {
            Self::light(accent)
        }
    }

    /// The installed palette; light before `apply` ran (e.g. in unit tests).
    pub fn get(cx: &App) -> Self {
        cx.try_global::<Self>()
            .copied()
            .unwrap_or_else(|| Self::light(Accent::Default))
    }

    pub fn role(&self, role: Role) -> Hsla {
        match role {
            Role::Pass => self.pass,
            Role::Fail => self.fail,
            Role::Skip => self.skip,
            Role::Running => self.accent,
            Role::Idle => self.idle,
        }
    }

    /// A translucent wash of a role's colour, for badges and tiles.
    pub fn role_soft(&self, role: Role) -> Hsla {
        match role {
            Role::Idle => alpha(self.idle, 0.35),
            role => alpha(self.role(role), if self.dark { 0.18 } else { 0.12 }),
        }
    }
}

/// Install the palette for `preference` and recolour the component theme.
pub fn apply(
    preference: ThemePreference,
    accent: Accent,
    window: Option<&mut Window>,
    cx: &mut App,
) {
    let appearance = window
        .as_ref()
        .map(|window| window.appearance())
        .unwrap_or_else(|| cx.window_appearance());
    let dark = preference.is_dark(appearance);
    let palette = Palette::new(dark, accent);
    Theme::change(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        cx,
    );
    recolour(Theme::global_mut(cx), &palette);
    cx.set_global(palette);
    if let Some(window) = window {
        window.refresh();
    }
}

/// Map the palette onto the kit's colour slots.
fn recolour(theme: &mut Theme, p: &Palette) {
    theme.radius = gpui::px(7.);
    theme.radius_lg = gpui::px(10.);
    let c = &mut theme.colors;
    c.background = p.surface;
    c.foreground = p.text;
    c.border = p.border;
    c.input = p.border_strong;
    c.ring = p.accent;
    c.caret = p.accent;
    c.selection = alpha(p.accent, 0.28);
    c.muted = p.sunken;
    c.muted_foreground = p.muted;
    c.primary = p.accent;
    c.primary_hover = alpha(p.accent, 0.88);
    c.primary_active = alpha(p.accent, 0.78);
    c.primary_foreground = p.on_accent;
    c.secondary = p.raised;
    c.secondary_hover = p.sunken;
    c.secondary_active = p.border;
    c.secondary_foreground = p.text;
    c.accent = p.hover;
    c.accent_foreground = p.text;
    c.danger = p.fail;
    c.danger_hover = alpha(p.fail, 0.88);
    c.danger_active = alpha(p.fail, 0.78);
    c.danger_foreground = if p.dark { p.canvas } else { hex(0xffffff) };
    c.success = p.pass;
    c.warning = p.skip;
    c.popover = p.raised;
    c.popover_foreground = p.text;
    c.title_bar = p.canvas;
    c.title_bar_border = p.border;
    c.tab_bar = p.surface;
    c.tab_bar_segmented = p.sunken;
    c.tab = p.surface;
    c.tab_active = p.raised;
    c.tab_active_foreground = p.text;
    c.tab_foreground = p.muted;
    c.list_active = p.accent_soft;
    c.list_active_border = p.accent;
    c.list_hover = p.hover;
    c.scrollbar = alpha(p.canvas, 0.0);
    c.scrollbar_thumb = alpha(p.muted, 0.35);
    c.scrollbar_thumb_hover = alpha(p.muted, 0.55);
    c.progress_bar = p.accent;
    c.overlay = alpha(hex(0x000000), if p.dark { 0.55 } else { 0.28 });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_parse_and_resolve() {
        for (index, name) in ThemePreference::NAMES.iter().enumerate() {
            let preference = ThemePreference::parse(name).unwrap();
            assert_eq!(preference.label().to_ascii_lowercase(), *name, "{index}");
        }
        assert_eq!(
            ThemePreference::parse(" AUTO "),
            Some(ThemePreference::System)
        );
        assert_eq!(ThemePreference::parse("sepia"), None);
        let dark = WindowAppearance::Dark;
        let light = WindowAppearance::Light;
        assert!(ThemePreference::System.is_dark(dark));
        assert!(ThemePreference::System.is_dark(WindowAppearance::VibrantDark));
        assert!(!ThemePreference::System.is_dark(light));
        assert!(ThemePreference::Dark.is_dark(light));
        assert!(!ThemePreference::Light.is_dark(dark));
    }

    #[test]
    fn statuses_read_differently_in_both_appearances() {
        for dark in [false, true] {
            let p = Palette::new(dark, Accent::Default);
            let roles = [
                Role::Pass,
                Role::Fail,
                Role::Skip,
                Role::Running,
                Role::Idle,
            ];
            let colours: Vec<_> = roles.iter().map(|&r| p.role(r)).collect();
            for (i, a) in colours.iter().enumerate() {
                for b in &colours[i + 1..] {
                    assert_ne!(a, b, "dark={dark}");
                }
            }
            // Text contrasts with the surface it sits on.
            assert!((p.text.l - p.surface.l).abs() > 0.6, "dark={dark}");
            assert_eq!(p.dark, dark);
        }
    }
}
