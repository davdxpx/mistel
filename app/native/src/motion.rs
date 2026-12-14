//! Central reusable motion system for Mistel native UI.
//!
//! Mirrors the Mistel motion tokens (`FAST = 120ms`, `MID = 200ms`, `MORPH = 340ms`, and the
//! critically-damped `SLIDE` spring) while respecting `MotionMode::Full`, `Reduced`, and `Off`.

use std::time::{Duration, Instant};

use gpui::{
    div, ease_out_quint, prelude::*, px, AnimationExt as _, AnyElement, ElementId, SpringAnimation,
    SpringConfig, SpringPlayback, Stateful,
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

/// Mistel's physical slide spring (matches `SLIDE = { stiffness: 0.2, damping: 0.85 }`).
pub fn slide_spring(mode: MotionMode) -> SpringConfig {
    match mode {
        MotionMode::Full => SpringConfig::new(420.0, 34.0, 1.0),
        MotionMode::Reduced => SpringConfig::new(680.0, 48.0, 1.0),
        MotionMode::Off => SpringConfig::new(1000.0, 80.0, 1.0),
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

/// Subtle reveal animation for screens, tabs, and overlays.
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

/// Horizontal slide-in reveal for inspectors, modals, and tool panes.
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
    let _ = div();
    el.with_animation(
        id,
        gpui::Animation::new(Duration::from_millis(dur)).with_easing(ease_out_quint()),
        move |node, delta| node.opacity(delta).mb(px(6.0 * (1.0 - delta))),
    )
    .into_any_element()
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
