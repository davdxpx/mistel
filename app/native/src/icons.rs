//! Custom Mistel SVG icon system and two-layer Mistel brand mark.
//!
//! GPUI rasterizes SVGs as alpha masks tinted by `.text_color(...)`. Every icon here always
//! receives an explicit color, and the Mistel mark stacks leaves + berries as two vector layers.

use gpui::{div, prelude::*, px, Div, Hsla, Svg};

use crate::theme::Palette;

const MARK_LEAVES: &[u8] = include_bytes!("../assets/icons/mark-leaves.svg");
const MARK_BERRIES: &[u8] = include_bytes!("../assets/icons/mark-berries.svg");

/// Custom Mistel UI icons embedded as crisp vector SVGs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    WinMinimize,
    WinMaximize,
    WinRestore,
    WinClose,
    Projects,
    Library,
    Packs,
    Devices,
    Tools,
    Settings,
    ModePlayer,
    ModeStudio,
    ThemeLight,
    ThemeDark,
    ThemeSystem,
    Folder,
    Search,
    Check,
    ArrowRight,
    ArrowLeft,
    Refresh,
    Copy,
    Key,
    Update,
    Shield,
    Engine,
    Sparkles,
    Info,
    Link,
}

impl Icon {
    pub fn bytes(self) -> &'static [u8] {
        match self {
            Icon::WinMinimize => include_bytes!("../assets/icons/win-minimize.svg"),
            Icon::WinMaximize => include_bytes!("../assets/icons/win-maximize.svg"),
            Icon::WinRestore => include_bytes!("../assets/icons/win-restore.svg"),
            Icon::WinClose => include_bytes!("../assets/icons/win-close.svg"),
            Icon::Projects => include_bytes!("../assets/icons/projects.svg"),
            Icon::Library => include_bytes!("../assets/icons/library.svg"),
            Icon::Packs => include_bytes!("../assets/icons/packs.svg"),
            Icon::Devices => include_bytes!("../assets/icons/devices.svg"),
            Icon::Tools => include_bytes!("../assets/icons/tools.svg"),
            Icon::Settings => include_bytes!("../assets/icons/settings.svg"),
            Icon::ModePlayer => include_bytes!("../assets/icons/mode-player.svg"),
            Icon::ModeStudio => include_bytes!("../assets/icons/mode-studio.svg"),
            Icon::ThemeLight => include_bytes!("../assets/icons/theme-light.svg"),
            Icon::ThemeDark => include_bytes!("../assets/icons/theme-dark.svg"),
            Icon::ThemeSystem => include_bytes!("../assets/icons/theme-system.svg"),
            Icon::Folder => include_bytes!("../assets/icons/folder.svg"),
            Icon::Search => include_bytes!("../assets/icons/search.svg"),
            Icon::Check => include_bytes!("../assets/icons/check.svg"),
            Icon::ArrowRight => include_bytes!("../assets/icons/arrow-right.svg"),
            Icon::ArrowLeft => include_bytes!("../assets/icons/arrow-left.svg"),
            Icon::Refresh => include_bytes!("../assets/icons/refresh.svg"),
            Icon::Copy => include_bytes!("../assets/icons/copy.svg"),
            Icon::Key => include_bytes!("../assets/icons/key.svg"),
            Icon::Update => include_bytes!("../assets/icons/update.svg"),
            Icon::Shield => include_bytes!("../assets/icons/shield.svg"),
            Icon::Engine => include_bytes!("../assets/icons/engine.svg"),
            Icon::Sparkles => include_bytes!("../assets/icons/sparkles.svg"),
            Icon::Info => include_bytes!("../assets/icons/info.svg"),
            Icon::Link => include_bytes!("../assets/icons/link.svg"),
        }
    }
}

/// Renders a single monochrome Mistel SVG icon tinted with `color`.
pub fn icon(kind: Icon, size_px: f32, color: Hsla) -> Svg {
    gpui::svg()
        .size(px(size_px))
        .flex_none()
        .data(kind.bytes())
        .text_color(color)
}

/// Renders the two-tone Mistel brand mark (two leaves + three white berries).
pub fn mistel_mark(size_px: f32, p: &Palette) -> Div {
    div()
        .relative()
        .size(px(size_px))
        .flex_none()
        .child(
            gpui::svg()
                .absolute()
                .inset_0()
                .size(px(size_px))
                .data(MARK_LEAVES)
                .text_color(p.leaf_accent),
        )
        .child(
            gpui::svg()
                .absolute()
                .inset_0()
                .size(px(size_px))
                .data(MARK_BERRIES)
                .text_color(p.berry_fill),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_custom_svgs_are_valid_non_empty_xml() {
        let all = [
            Icon::WinMinimize,
            Icon::WinMaximize,
            Icon::WinRestore,
            Icon::WinClose,
            Icon::Projects,
            Icon::Library,
            Icon::Packs,
            Icon::Devices,
            Icon::Tools,
            Icon::Settings,
            Icon::ModePlayer,
            Icon::ModeStudio,
            Icon::ThemeLight,
            Icon::ThemeDark,
            Icon::ThemeSystem,
            Icon::Folder,
            Icon::Search,
            Icon::Check,
            Icon::ArrowRight,
            Icon::ArrowLeft,
            Icon::Refresh,
            Icon::Copy,
            Icon::Key,
            Icon::Update,
            Icon::Shield,
            Icon::Engine,
            Icon::Sparkles,
            Icon::Info,
            Icon::Link,
        ];
        for k in all {
            let text = std::str::from_utf8(k.bytes()).expect("utf8 svg");
            assert!(text.contains("<svg"), "{k:?} missing <svg");
            assert!(text.contains("</svg>"), "{k:?} missing </svg>");
        }
        assert!(std::str::from_utf8(MARK_LEAVES).unwrap().contains("<svg"));
        assert!(std::str::from_utf8(MARK_BERRIES).unwrap().contains("<svg"));
    }
}
