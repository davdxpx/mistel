//! Dual-theme Mistel design tokens (Light "Paper" and Dark "Olive-Charcoal + Deep Olive"),
//! density metrics, and motion timing helpers.

use gpui::{px, rgb, Hsla, Pixels, WindowAppearance};
use mistel_runtime::{Density, Settings, ThemeMode};

/// Resolved Mistel color palette for the active theme.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct Palette {
    pub is_dark: bool,
    pub paper: Hsla,
    pub wash: Hsla,
    pub sel: Hsla,
    pub ink: Hsla,
    pub ink2: Hsla,
    pub ink3: Hsla,
    pub rule: Hsla,
    pub rule2: Hsla,
    pub leaf: Hsla,
    pub leaf_hover: Hsla,
    pub leaf_ink: Hsla,
    pub leaf_muted_ink: Hsla,
    pub leaf_accent: Hsla,
    pub berry_fill: Hsla,
    pub leaf_marker: Hsla,
    pub ink_hover: Hsla,
    pub pri_text: Hsla,
    pub bar_bg: Hsla,
    pub bar_text: Hsla,
    pub bar_rule: Hsla,
    pub ok: Hsla,
    pub ok_bg: Hsla,
    pub ok_line: Hsla,
    pub cell_ok: Hsla,
    pub warn: Hsla,
    pub warn_bg: Hsla,
    pub warn_line: Hsla,
    pub cell_warn: Hsla,
    pub bad: Hsla,
    pub bad_bg: Hsla,
    pub bad_line: Hsla,
    pub cell_bad: Hsla,
    pub cell_off: Hsla,
}

/// Spacing and row height tokens driven by [`Density`].
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct DensityMetrics {
    pub row_h: Pixels,
    pub btn_h: Pixels,
    pub pad_x: Pixels,
    pub pad_y: Pixels,
}

impl DensityMetrics {
    pub fn from_density(d: Density) -> Self {
        match d {
            Density::Comfortable => Self {
                row_h: px(44.0),
                btn_h: px(32.0),
                pad_x: px(24.0),
                pad_y: px(16.0),
            },
            Density::Compact => Self {
                row_h: px(34.0),
                btn_h: px(28.0),
                pad_x: px(20.0),
                pad_y: px(12.0),
            },
        }
    }
}

impl Palette {
    pub fn resolve(settings: &Settings, system: WindowAppearance) -> Self {
        let dark = match settings.theme {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => {
                matches!(
                    system,
                    WindowAppearance::Dark | WindowAppearance::VibrantDark
                )
            }
        };
        if dark {
            Self::dark(settings.high_contrast)
        } else {
            Self::light(settings.high_contrast)
        }
    }

    pub fn light(high_contrast: bool) -> Self {
        Self {
            is_dark: false,
            paper: rgb(0xffffff).into(),
            wash: rgb(0xf5f6f0).into(),
            sel: rgb(0xeef2d6).into(),
            ink: rgb(0x171a12).into(),
            ink2: rgb(if high_contrast { 0x171a12 } else { 0x4a5043 }).into(),
            ink3: rgb(if high_contrast { 0x4a5043 } else { 0x687060 }).into(),
            rule: rgb(if high_contrast { 0xcdd1c3 } else { 0xe4e6de }).into(),
            rule2: rgb(if high_contrast { 0x687060 } else { 0xcdd1c3 }).into(),
            leaf: rgb(0xc2d046).into(),
            leaf_hover: rgb(0xafbe33).into(),
            leaf_ink: rgb(0x171a12).into(),
            leaf_muted_ink: rgb(0x3f4a12).into(),
            leaf_accent: rgb(0x171a12).into(),
            berry_fill: rgb(0xffffff).into(),
            leaf_marker: rgb(0xffffff).into(),
            ink_hover: rgb(0x2c3123).into(),
            pri_text: rgb(0xffffff).into(),
            bar_bg: rgb(0xf2f4ec).into(),
            bar_text: rgb(0x3a4033).into(),
            bar_rule: rgb(0xdde1d2).into(),
            ok: rgb(0x4f6a0e).into(),
            ok_bg: rgb(0xeef3d3).into(),
            ok_line: rgb(if high_contrast { 0x6d8f28 } else { 0xb7d7ba }).into(),
            cell_ok: rgb(0x8da623).into(),
            warn: rgb(0x9a5b00).into(),
            warn_bg: rgb(0xfbefd9).into(),
            warn_line: rgb(if high_contrast { 0xc4841d } else { 0xecd19e }).into(),
            cell_warn: rgb(0xe0a43a).into(),
            bad: rgb(0xc2321a).into(),
            bad_bg: rgb(0xfbe4de).into(),
            bad_line: rgb(if high_contrast { 0xd46552 } else { 0xe9b5aa }).into(),
            cell_bad: rgb(0xd9573f).into(),
            cell_off: rgb(if high_contrast { 0xb9beaf } else { 0xd8dbd0 }).into(),
        }
    }

    pub fn dark(high_contrast: bool) -> Self {
        Self {
            is_dark: true,
            paper: rgb(0x141710).into(),
            wash: rgb(0x1b1f16).into(),
            sel: rgb(0x262d1c).into(),
            ink: rgb(0xedefe6).into(),
            ink2: rgb(if high_contrast { 0xedefe6 } else { 0xa8b09c }).into(),
            ink3: rgb(if high_contrast { 0xc3cbb8 } else { 0x78806e }).into(),
            rule: rgb(if high_contrast { 0x3a4230 } else { 0x2a3022 }).into(),
            rule2: rgb(if high_contrast { 0x5c664d } else { 0x3a4230 }).into(),
            leaf: rgb(0x232a16).into(),
            leaf_hover: rgb(0x2d361c).into(),
            leaf_ink: rgb(0xedefe6).into(),
            leaf_muted_ink: rgb(0x9eab7c).into(),
            leaf_accent: rgb(0xb5c43e).into(),
            berry_fill: rgb(0x141710).into(),
            leaf_marker: rgb(0x141710).into(),
            ink_hover: rgb(0xd8dcd0).into(),
            pri_text: rgb(0x141710).into(),
            bar_bg: rgb(0x191d14).into(),
            bar_text: rgb(0xb8c2aa).into(),
            bar_rule: rgb(0x2a3122).into(),
            ok: rgb(0xa6c83a).into(),
            ok_bg: rgb(0x202914).into(),
            ok_line: rgb(0x4b631b).into(),
            cell_ok: rgb(0xa6c83a).into(),
            warn: rgb(0xe6ae48).into(),
            warn_bg: rgb(0x2a2212).into(),
            warn_line: rgb(0x6d5018).into(),
            cell_warn: rgb(0xe6ae48).into(),
            bad: rgb(0xe36b54).into(),
            bad_bg: rgb(0x2e1814).into(),
            bad_line: rgb(0x743326).into(),
            cell_bad: rgb(0xe36b54).into(),
            cell_off: rgb(0x3c4234).into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_and_dark_tokens_match_design_spec() {
        let light = Palette::light(false);
        assert!(!light.is_dark);
        assert_eq!(light.paper, Hsla::from(rgb(0xffffff)));
        assert_eq!(light.leaf, Hsla::from(rgb(0xc2d046)));
        assert_eq!(light.ink, Hsla::from(rgb(0x171a12)));

        let dark = Palette::dark(false);
        assert!(dark.is_dark);
        assert_eq!(dark.paper, Hsla::from(rgb(0x141710)));
        assert_eq!(dark.leaf, Hsla::from(rgb(0x232a16)));
        assert_eq!(dark.leaf_accent, Hsla::from(rgb(0xb5c43e)));
        assert_eq!(dark.berry_fill, Hsla::from(rgb(0x141710)));
    }

    #[test]
    fn system_theme_follows_window_appearance() {
        let s = Settings {
            theme: ThemeMode::System,
            ..Settings::default()
        };
        assert!(!Palette::resolve(&s, WindowAppearance::Light).is_dark);
        assert!(Palette::resolve(&s, WindowAppearance::Dark).is_dark);
    }
}
