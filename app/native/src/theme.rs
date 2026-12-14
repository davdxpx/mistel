//! Dual-theme Mistel design tokens (Light "Paper" and Dark "Olive-Charcoal"), density metrics,
//! and motion timing helpers.

use gpui::{px, rgb, Hsla, Pixels, WindowAppearance};
use mistel_runtime::{DarkLeafStyle, Density, MotionMode, Settings, ThemeMode};

/// Resolved Mistel color palette for the active theme.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct Palette {
    pub is_dark: bool,
    pub deep_olive_leaf: bool,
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

/// Base animation duration in milliseconds for the active [`MotionMode`].
pub fn anim_duration_ms(mode: MotionMode) -> u64 {
    match mode {
        MotionMode::Full => 220,
        MotionMode::Reduced => 90,
        MotionMode::Off => 0,
    }
}

/// Morph transition duration in milliseconds from the 40% setup panel to the 216px sidebar.
pub fn morph_duration_ms(mode: MotionMode) -> u64 {
    match mode {
        MotionMode::Full => 280,
        MotionMode::Reduced => 110,
        MotionMode::Off => 0,
    }
}

impl Palette {
    pub fn resolve(settings: &Settings, system: WindowAppearance) -> Self {
        let dark = match settings.theme {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => matches!(
                system,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        if dark {
            Self::dark(settings.dark_leaf_style, settings.high_contrast)
        } else {
            Self::light(settings.high_contrast)
        }
    }

    pub fn light(high_contrast: bool) -> Self {
        Self {
            is_dark: false,
            deep_olive_leaf: false,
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
            leaf_marker: rgb(0xffffff).into(),
            ink_hover: rgb(0x2c3123).into(),
            pri_text: rgb(0xffffff).into(),
            bar_bg: rgb(0x171a12).into(),
            bar_text: rgb(0xdde3cf).into(),
            bar_rule: rgb(0x333829).into(),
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

    pub fn dark(leaf_style: DarkLeafStyle, high_contrast: bool) -> Self {
        let (leaf, leaf_hover, leaf_ink, leaf_muted_ink, leaf_accent, leaf_marker, deep) =
            match leaf_style {
                DarkLeafStyle::MutedLeaf => (
                    rgb(0x7f8c26).into(),
                    rgb(0x6e7a20).into(),
                    rgb(0x141710).into(),
                    rgb(0x23290e).into(),
                    rgb(0x141710).into(),
                    rgb(0x141710).into(),
                    false,
                ),
                DarkLeafStyle::DeepOlive => (
                    rgb(0x232a16).into(),
                    rgb(0x2d361c).into(),
                    rgb(0xedefe6).into(),
                    rgb(0x9eab7c).into(),
                    rgb(0xb5c43e).into(),
                    rgb(0x141710).into(),
                    true,
                ),
            };
        Self {
            is_dark: true,
            deep_olive_leaf: deep,
            paper: rgb(0x141710).into(),
            wash: rgb(0x1b1f16).into(),
            sel: rgb(0x262d1c).into(),
            ink: rgb(0xedefe6).into(),
            ink2: rgb(if high_contrast { 0xedefe6 } else { 0xa8b09c }).into(),
            ink3: rgb(if high_contrast { 0xc3cbb8 } else { 0x78806e }).into(),
            rule: rgb(if high_contrast { 0x3a4230 } else { 0x2a3022 }).into(),
            rule2: rgb(if high_contrast { 0x5c664d } else { 0x3a4230 }).into(),
            leaf,
            leaf_hover,
            leaf_ink,
            leaf_muted_ink,
            leaf_accent,
            leaf_marker,
            ink_hover: rgb(0xd8dcd0).into(),
            pri_text: rgb(0x141710).into(),
            bar_bg: rgb(0x0d100a).into(),
            bar_text: rgb(0xcbd3be).into(),
            bar_rule: rgb(0x242a1d).into(),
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

        let dark_muted = Palette::dark(DarkLeafStyle::MutedLeaf, false);
        assert!(dark_muted.is_dark);
        assert!(!dark_muted.deep_olive_leaf);
        assert_eq!(dark_muted.paper, Hsla::from(rgb(0x141710)));
        assert_eq!(dark_muted.leaf, Hsla::from(rgb(0x7f8c26)));

        let dark_deep = Palette::dark(DarkLeafStyle::DeepOlive, false);
        assert!(dark_deep.is_dark);
        assert!(dark_deep.deep_olive_leaf);
        assert_eq!(dark_deep.leaf, Hsla::from(rgb(0x232a16)));
    }

    #[test]
    fn system_theme_follows_window_appearance_and_motion_off_is_zero() {
        let s = Settings {
            theme: ThemeMode::System,
            ..Settings::default()
        };
        assert!(!Palette::resolve(&s, WindowAppearance::Light).is_dark);
        assert!(Palette::resolve(&s, WindowAppearance::Dark).is_dark);
        assert_eq!(anim_duration_ms(MotionMode::Off), 0);
        assert_eq!(morph_duration_ms(MotionMode::Off), 0);
        assert!(anim_duration_ms(MotionMode::Full) > anim_duration_ms(MotionMode::Reduced));
    }
}
