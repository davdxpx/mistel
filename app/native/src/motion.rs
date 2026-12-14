//! Central reusable motion system for Mistel native UI.
//!
//! Every transition in Mistel - sidebar rail collapse/expand, switches, segmented controls,
//! screen swaps, popovers, modal dialogs, collapsible drawers, and hover icon cross-fades -
//! routes through these helpers while honoring `MotionMode::Full`, `Reduced`, and `Off`.

use std::time::{Duration, Instant};

use gpui::{
    ease_out_quint, prelude::*, px, AnimationExt as _, AnyElement, ElementId, Hsla,
    SpringAnimation, SpringConfig, SpringPlayback, Stateful, Svg, TimedTransformation,
    Transformation,
};
use mistel_runtime::settings::MotionMode;

pub const FAST_MS: u64 = 120;
pub const MID_MS: u64 = 200;
pub const MORPH_MS: u64 = 340;

/// Returns a scaled millisecond duration according to the active `MotionMode`.
pub fn duration_ms(base_ms: u64, mode: MotionMode) -> u64 {
    match mode {
        MotionMode::Full => base_ms,
        MotionMode::Reduced => (base_ms / 2).max(1),
        MotionMode::Off => 0,
    }
}

/// Morph duration used for the Setup <-> Shell width/chrome transition.
pub fn morph_duration_ms(mode: MotionMode) -> u64 {
    duration_ms(MORPH_MS, mode)
}

/// Quintic ease-out curve for crisp deceleration without overshoot.
pub fn ease_out_quart(t: f32) -> f32 {
    let clamped = t.clamp(0.0, 1.0);
    1.0 - (1.0 - clamped).powi(4)
}

/// Evaluates the normalized progress `(t, finished)` of a timed morph transition.
pub fn morph_progress(started_at: Instant, mode: MotionMode) -> (f32, bool) {
    let dur = morph_duration_ms(mode);
    if dur == 0 {
        return (1.0, true);
    }
    let raw = (started_at.elapsed().as_secs_f32() * 1000.0 / dur as f32).clamp(0.0, 1.0);
    (ease_out_quart(raw), raw >= 1.0)
}

/// Evaluates the normalized progress `(t, finished)` of a fast exit animation (`FAST_MS`).
pub fn close_progress(started_at: Instant, mode: MotionMode) -> (f32, bool) {
    let dur = duration_ms(FAST_MS, mode);
    if dur == 0 {
        return (1.0, true);
    }
    let raw = (started_at.elapsed().as_secs_f32() * 1000.0 / dur as f32).clamp(0.0, 1.0);
    (ease_out_quart(raw), raw >= 1.0)
}

/// Monochrome SVG with optional continuous rotation for sync/scan/update indicators.
pub fn spinning_svg(
    bytes: &'static [u8],
    size_px: f32,
    spinning: bool,
    color: Hsla,
    mode: MotionMode,
) -> Svg {
    let svg = gpui::svg()
        .size(px(size_px))
        .flex_none()
        .data(bytes)
        .text_color(color);
    if spinning && mode != MotionMode::Off {
        let period_ms = match mode {
            MotionMode::Full => 850,
            MotionMode::Reduced => 1400,
            MotionMode::Off => 850,
        };
        svg.with_timed_transformation(TimedTransformation::rotation(
            Duration::from_millis(period_ms),
            Transformation::default(),
        ))
    } else {
        svg
    }
}

/// Mistel's physical slide spring (for navigation markers, sidebar width, and segments).
pub fn slide_spring(mode: MotionMode) -> SpringConfig {
    match mode {
        MotionMode::Full => SpringConfig::new(420.0, 34.0, 1.0),
        MotionMode::Reduced => SpringConfig::new(680.0, 48.0, 1.0),
        MotionMode::Off => SpringConfig::new(1000.0, 80.0, 1.0),
    }
}

/// Snappier physical spring for toggle switch thumbs, hover controls, and compact shifts.
pub fn spring_snappy_cfg(mode: MotionMode) -> SpringConfig {
    match mode {
        MotionMode::Full => SpringConfig::new(560.0, 38.0, 1.0),
        MotionMode::Reduced => SpringConfig::new(780.0, 52.0, 1.0),
        MotionMode::Off => SpringConfig::new(1200.0, 90.0, 1.0),
    }
}

/// Builds a stateful GPUI spring targeting a float coordinate (`y`, `x`, or `width`).
pub fn spring_to(target: f32, mode: MotionMode) -> SpringAnimation<f32> {
    let mut anim = SpringAnimation::new(slide_spring(mode))
        .to(target)
        .with_epsilon(0.25);
    if mode == MotionMode::Off {
        anim = anim.playback(SpringPlayback::Completed);
    }
    anim
}

/// Snappy stateful GPUI spring for toggle switch thumbs and tight UI controls.
pub fn spring_snappy(target: f32, mode: MotionMode) -> SpringAnimation<f32> {
    let mut anim = SpringAnimation::new(spring_snappy_cfg(mode))
        .to(target)
        .with_epsilon(0.2);
    if mode == MotionMode::Off {
        anim = anim.playback(SpringPlayback::Completed);
    }
    anim
}

/// Subtle vertical reveal animation for screens, tabs, and sections.
pub fn reveal(el: Stateful<gpui::Div>, id: impl Into<ElementId>, mode: MotionMode) -> AnyElement {
    let dur = duration_ms(FAST_MS, mode);
    if dur == 0 {
        return el.into_any_element();
    }
    let lift = match mode {
        MotionMode::Full => 4.0,
        MotionMode::Reduced => 0.0,
        MotionMode::Off => 0.0,
    };
    el.with_animation(
        id,
        gpui::Animation::new(Duration::from_millis(dur)).with_easing(ease_out_quint()),
        move |node, delta| {
            node.opacity(0.25 + 0.75 * delta)
                .mt(px(lift * (1.0 - delta)))
        },
    )
    .into_any_element()
}

/// Horizontal slide-in reveal for inspectors and step transitions.
pub fn slide_in_x(
    el: Stateful<gpui::Div>,
    id: impl Into<ElementId>,
    offset_px: f32,
    mode: MotionMode,
) -> AnyElement {
    let dur = duration_ms(MID_MS, mode);
    if dur == 0 {
        return el.into_any_element();
    }
    let travel = match mode {
        MotionMode::Full => offset_px,
        MotionMode::Reduced => offset_px * 0.25,
        MotionMode::Off => 0.0,
    };
    el.with_animation(
        id,
        gpui::Animation::new(Duration::from_millis(dur)).with_easing(ease_out_quint()),
        move |node, delta| {
            node.opacity(0.35 + 0.65 * delta)
                .ml(px(travel * (1.0 - delta)))
        },
    )
    .into_any_element()
}

/// Modal backdrop fade transition.
pub fn dialog_backdrop(
    el: Stateful<gpui::Div>,
    id: impl Into<ElementId>,
    mode: MotionMode,
) -> AnyElement {
    let dur = duration_ms(FAST_MS, mode);
    if dur == 0 {
        return el.into_any_element();
    }
    el.with_animation(
        id,
        gpui::Animation::new(Duration::from_millis(dur)).with_easing(ease_out_quint()),
        |node, delta| node.opacity(delta),
    )
    .into_any_element()
}

/// Modal backdrop enter or exit transition (`closing_t = Some(0..1)` when closing).
pub fn dialog_backdrop_frame(
    el: Stateful<gpui::Div>,
    id: impl Into<ElementId>,
    closing_t: Option<f32>,
    mode: MotionMode,
) -> AnyElement {
    if let Some(t) = closing_t {
        return el.opacity((1.0 - t).clamp(0.0, 1.0)).into_any_element();
    }
    dialog_backdrop(el, id, mode)
}

/// Modal dialog entrance (subtle upward rise + opacity fade).
pub fn dialog_card(
    el: Stateful<gpui::Div>,
    id: impl Into<ElementId>,
    mode: MotionMode,
) -> AnyElement {
    let dur = duration_ms(MID_MS, mode);
    if dur == 0 {
        return el.into_any_element();
    }
    let drop_y = if mode == MotionMode::Full { 10.0 } else { 2.0 };
    el.with_animation(
        id,
        gpui::Animation::new(Duration::from_millis(dur)).with_easing(ease_out_quint()),
        move |node, delta| {
            node.opacity(0.2 + 0.8 * delta)
                .mt(px(drop_y * (1.0 - delta)))
        },
    )
    .into_any_element()
}

/// Modal card enter or exit transition (`closing_t = Some(0..1)` when closing).
pub fn dialog_card_frame(
    el: Stateful<gpui::Div>,
    id: impl Into<ElementId>,
    closing_t: Option<f32>,
    mode: MotionMode,
) -> AnyElement {
    if let Some(t) = closing_t {
        let drop_y = if mode == MotionMode::Full { 10.0 } else { 2.0 };
        return el
            .opacity((1.0 - 0.85 * t).clamp(0.0, 1.0))
            .mt(px(drop_y * t))
            .into_any_element();
    }
    dialog_card(el, id, mode)
}

/// Upward popover entrance for interactive StatusBar menus.
pub fn popover_up(
    el: Stateful<gpui::Div>,
    id: impl Into<ElementId>,
    mode: MotionMode,
) -> AnyElement {
    let dur = duration_ms(FAST_MS, mode);
    if dur == 0 {
        return el.into_any_element();
    }
    let push_up = if mode == MotionMode::Full { 8.0 } else { 2.0 };
    el.with_animation(
        id,
        gpui::Animation::new(Duration::from_millis(dur)).with_easing(ease_out_quint()),
        move |node, delta| {
            node.opacity(0.2 + 0.8 * delta)
                .mb(px(-push_up * (1.0 - delta)))
        },
    )
    .into_any_element()
}

/// Popover enter or downward exit transition (`closing_t = Some(0..1)` when closing).
pub fn popover_up_frame(
    el: Stateful<gpui::Div>,
    id: impl Into<ElementId>,
    closing_t: Option<f32>,
    mode: MotionMode,
) -> AnyElement {
    if let Some(t) = closing_t {
        let drop_down = if mode == MotionMode::Full { 8.0 } else { 2.0 };
        return el
            .opacity((1.0 - 0.85 * t).clamp(0.0, 1.0))
            .mb(px(-drop_down * t))
            .into_any_element();
    }
    popover_up(el, id, mode)
}

/// Accordion / drawer expansion reveal.
pub fn expand_panel(
    el: Stateful<gpui::Div>,
    id: impl Into<ElementId>,
    mode: MotionMode,
) -> AnyElement {
    let dur = duration_ms(FAST_MS, mode);
    if dur == 0 {
        return el.into_any_element();
    }
    let lift = if mode == MotionMode::Full { 4.0 } else { 0.0 };
    el.with_animation(
        id,
        gpui::Animation::new(Duration::from_millis(dur)).with_easing(ease_out_quint()),
        move |node, delta| node.opacity(0.2 + 0.8 * delta).pt(px(lift * (1.0 - delta))),
    )
    .into_any_element()
}

/// Fast opacity cross-fade for hover-swapped icons and micro-controls.
pub fn fade_swap(
    el: Stateful<gpui::Div>,
    id: impl Into<ElementId>,
    mode: MotionMode,
) -> AnyElement {
    let dur = duration_ms(FAST_MS, mode);
    if dur == 0 {
        return el.into_any_element();
    }
    el.with_animation(
        id,
        gpui::Animation::new(Duration::from_millis(dur)).with_easing(ease_out_quint()),
        |node, delta| node.opacity(0.3 + 0.7 * delta),
    )
    .into_any_element()
}

/// Bottom-right toast slide-up animation.
pub fn toast_enter(
    el: Stateful<gpui::Div>,
    id: impl Into<ElementId>,
    mode: MotionMode,
) -> AnyElement {
    let dur = duration_ms(FAST_MS, mode);
    if dur == 0 {
        return el.into_any_element();
    }
    el.with_animation(
        id,
        gpui::Animation::new(Duration::from_millis(dur)).with_easing(ease_out_quint()),
        move |node, delta| node.opacity(delta).mb(px(6.0 * (1.0 - delta))),
    )
    .into_any_element()
}

/// Toast enter or slide-down exit transition (`closing_t = Some(0..1)` when closing).
pub fn toast_frame(
    el: Stateful<gpui::Div>,
    id: impl Into<ElementId>,
    closing_t: Option<f32>,
    mode: MotionMode,
) -> AnyElement {
    if let Some(t) = closing_t {
        return el
            .opacity((1.0 - t).clamp(0.0, 1.0))
            .mb(px(-6.0 * t))
            .into_any_element();
    }
    toast_enter(el, id, mode)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_scale_with_motion_mode() {
        assert_eq!(duration_ms(FAST_MS, MotionMode::Full), 120);
        assert_eq!(duration_ms(FAST_MS, MotionMode::Reduced), 60);
        assert_eq!(duration_ms(FAST_MS, MotionMode::Off), 0);
    }

    #[test]
    fn ease_out_quart_is_bounded_and_monotonic() {
        let mut prev = 0.0_f32;
        for step in 0..=10 {
            let v = ease_out_quart(step as f32 / 10.0);
            assert!(v >= prev && v <= 1.0);
            prev = v;
        }
        assert!((prev - 1.0).abs() < 1e-6);
    }
}
