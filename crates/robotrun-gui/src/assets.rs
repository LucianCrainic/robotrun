//! Icons: RobotRun's own glyphs under `robotrun/`, every other path from the
//! gpui-component icon set. All are 24×24 stroke icons tinted by text colour.
use gpui::{AssetSource, Result, SharedString};
use gpui_component::Icon;
use std::borrow::Cow;

/// RobotRun's own icon names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Play,
    PlayCircle,
    Stop,
    Refresh,
    Rerun,
    Monitor,
    Tag,
    ListChecks,
    Clock,
    Hourglass,
    Gauge,
    Grid,
    FileCode,
    Terminal,
    ListResult,
    Folder,
    Merge,
    Pin,
    History,
}

impl Glyph {
    const ALL: [Self; 19] = [
        Self::Play,
        Self::PlayCircle,
        Self::Stop,
        Self::Refresh,
        Self::Rerun,
        Self::Monitor,
        Self::Tag,
        Self::ListChecks,
        Self::Clock,
        Self::Hourglass,
        Self::Gauge,
        Self::Grid,
        Self::FileCode,
        Self::Terminal,
        Self::ListResult,
        Self::Folder,
        Self::Merge,
        Self::Pin,
        Self::History,
    ];

    pub fn path(self) -> &'static str {
        match self {
            Self::Play => "robotrun/play.svg",
            Self::PlayCircle => "robotrun/play-circle.svg",
            Self::Stop => "robotrun/stop.svg",
            Self::Refresh => "robotrun/refresh.svg",
            Self::Rerun => "robotrun/rerun.svg",
            Self::Monitor => "robotrun/monitor.svg",
            Self::Tag => "robotrun/tag.svg",
            Self::ListChecks => "robotrun/list-checks.svg",
            Self::Clock => "robotrun/clock.svg",
            Self::Hourglass => "robotrun/hourglass.svg",
            Self::Gauge => "robotrun/gauge.svg",
            Self::Grid => "robotrun/grid.svg",
            Self::FileCode => "robotrun/file-code.svg",
            Self::Terminal => "robotrun/terminal.svg",
            Self::ListResult => "robotrun/list-result.svg",
            Self::Folder => "robotrun/folder.svg",
            Self::Merge => "robotrun/merge.svg",
            Self::Pin => "robotrun/pin.svg",
            Self::History => "robotrun/history.svg",
        }
    }

    fn body(self) -> &'static str {
        match self {
            Self::Play => r#"<polygon points="7 4 19 12 7 20 7 4"/>"#,
            Self::PlayCircle => {
                r#"<circle cx="12" cy="12" r="9"/><polygon points="10 8.5 15.5 12 10 15.5 10 8.5"/>"#
            }
            Self::Stop => r#"<rect x="6" y="6" width="12" height="12" rx="2"/>"#,
            Self::Refresh => {
                r#"<path d="M20 12a8 8 0 1 1-2.34-5.66L20 8.5"/><path d="M20 3.5v5h-5"/>"#
            }
            Self::Rerun => r#"<path d="M4 12a8 8 0 1 0 2.34-5.66L4 8.5"/><path d="M4 3.5v5h5"/>"#,
            Self::Monitor => {
                r#"<rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8"/><path d="M12 16v4"/>"#
            }
            Self::Tag => {
                r#"<path d="M3 11.5V4a1 1 0 0 1 1-1h7.5L21 12.5 12.5 21z"/><circle cx="7.5" cy="7.5" r="1.25"/>"#
            }
            Self::ListChecks => {
                r#"<path d="m3 6 2 2 3.5-3.5"/><path d="m3 15 2 2 3.5-3.5"/><path d="M12 6h9"/><path d="M12 12h9"/><path d="M12 18h9"/>"#
            }
            Self::Clock => r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>"#,
            Self::Hourglass => {
                r#"<path d="M6 3h12"/><path d="M6 21h12"/><path d="M7 3c0 5 10 5 10 9s-10 4-10 9"/><path d="M17 3c0 5-10 5-10 9s10 4 10 9"/>"#
            }
            Self::Gauge => r#"<path d="M4 18a9 9 0 1 1 16 0"/><path d="m12 14 4-5"/>"#,
            Self::Grid => {
                r#"<rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/>"#
            }
            Self::FileCode => {
                r#"<path d="M14 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9z"/><path d="M14 3v6h6"/><path d="m10 13-2 2 2 2"/><path d="m14 17 2-2-2-2"/>"#
            }
            Self::Terminal => {
                r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="m7 9 3 3-3 3"/><path d="M13 15h4"/>"#
            }
            Self::ListResult => {
                r#"<circle cx="5" cy="6" r="1.5"/><circle cx="5" cy="12" r="1.5"/><circle cx="5" cy="18" r="1.5"/><path d="M10 6h11"/><path d="M10 12h11"/><path d="M10 18h11"/>"#
            }
            Self::Folder => {
                r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#
            }
            Self::Merge => {
                r#"<circle cx="6" cy="5" r="2"/><circle cx="6" cy="19" r="2"/><circle cx="18" cy="12" r="2"/><path d="M6 7v10"/><path d="M6 7c0 4 4 5 10 5"/>"#
            }
            Self::Pin => r#"<path d="M9 3h6l-1 6 3 3v2H7v-2l3-3z"/><path d="M12 14v7"/>"#,
            Self::History => {
                r#"<path d="M3 12a9 9 0 1 0 2.64-6.36L3 8"/><path d="M3 3v5h5"/><path d="M12 8v4l3 2"/>"#
            }
        }
    }

    fn svg(self) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{}</svg>"#,
            self.body()
        )
    }

    pub fn icon(self) -> Icon {
        Icon::empty().path(self.path())
    }
}

impl From<Glyph> for Icon {
    fn from(glyph: Glyph) -> Self {
        glyph.icon()
    }
}

/// The application's asset source.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(glyph) = Glyph::ALL.into_iter().find(|g| g.path() == path) {
            return Ok(Some(Cow::Owned(glyph.svg().into_bytes())));
        }
        gpui_component_assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_component_assets::Assets.list(path)?;
        paths.extend(
            Glyph::ALL
                .into_iter()
                .map(Glyph::path)
                .filter(|p| p.starts_with(path))
                .map(SharedString::from),
        );
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_glyph_loads_as_svg_and_kit_icons_still_resolve() {
        for glyph in Glyph::ALL {
            let bytes = Assets.load(glyph.path()).unwrap().unwrap();
            let svg = std::str::from_utf8(&bytes).unwrap();
            assert!(
                svg.starts_with("<svg") && svg.ends_with("</svg>"),
                "{glyph:?}"
            );
        }
        assert!(Assets.load("icons/check.svg").unwrap().is_some());
        let listed = Assets.list("robotrun/").unwrap();
        assert_eq!(listed.len(), Glyph::ALL.len());
    }
}
