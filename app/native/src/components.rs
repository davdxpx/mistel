//! Editorial Mistel UI primitives matching the design system:
//! "Rows, rules and 5px corners: no cards, shadows or gradients."

use gpui::{
    div, prelude::*, px, AnimationExt as _, AnyElement, App, ClickEvent, Div, ElementId, Hsla,
    MouseButton, MouseDownEvent, SharedString, Stateful, Window,
};
use mistel_runtime::settings::MotionMode;

use crate::icons::{icon, icon_spin, Icon};
use crate::motion;
use crate::theme::{DensityMetrics, Palette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum BtnVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Ok,
    Warn,
    Bad,
    Off,
}

impl Fit {
    pub fn square_color(self, p: &Palette) -> Hsla {
        match self {
            Fit::Ok => p.cell_ok,
            Fit::Warn => p.cell_warn,
            Fit::Bad => p.cell_bad,
            Fit::Off => p.cell_off,
        }
    }

    pub fn text_color(self, p: &Palette) -> Hsla {
        match self {
            Fit::Ok => p.ok,
            Fit::Warn => p.warn,
            Fit::Bad => p.bad,
            Fit::Off => p.ink3,
        }
    }
}

/// Crisp button with optional leading custom icon and keyboard shortcut chip.
#[allow(clippy::too_many_arguments)]
pub fn btn_icon(
    id: impl Into<ElementId>,
    lead_icon: Option<Icon>,
    label: impl Into<SharedString>,
    variant: BtnVariant,
    key_chip: Option<&str>,
    disabled: bool,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (bg, border, fg, hover_bg) = match variant {
        BtnVariant::Primary => (p.ink, p.ink, p.pri_text, p.ink_hover),
        BtnVariant::Secondary => (p.paper, p.rule2, p.ink, p.wash),
        BtnVariant::Ghost => (
            gpui::transparent_black(),
            gpui::transparent_black(),
            p.ink2,
            p.wash,
        ),
        BtnVariant::Danger => (p.paper, p.bad_line, p.bad, p.bad_bg),
    };

    let mut el = div()
        .id(id)
        .h(dm.btn_h)
        .px_3()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap_2()
        .rounded(px(5.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_sm()
        .font_weight(gpui::FontWeight::MEDIUM)
        .when_some(lead_icon, |d, ic| d.child(icon(ic, 14.0, fg)))
        .child(label.into());

    if let Some(chip) = key_chip {
        let chip_bg = if variant == BtnVariant::Primary {
            p.ink_hover
        } else {
            p.wash
        };
        let chip_border = if variant == BtnVariant::Primary {
            p.ink2
        } else {
            p.rule2
        };
        el = el.child(
            div()
                .px_1p5()
                .py(px(1.0))
                .rounded(px(3.0))
                .border_1()
                .border_color(chip_border)
                .bg(chip_bg)
                .font_family(mono.clone())
                .text_xs()
                .text_color(fg)
                .child(chip.to_string()),
        );
    }

    if disabled {
        el.opacity(0.45)
    } else {
        el.cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(on_click)
    }
}

/// Secondary/primary button whose leading icon spins cleanly while `spinning` is true.
#[allow(clippy::too_many_arguments)]
pub fn btn_icon_spin(
    id: impl Into<ElementId>,
    lead_icon: Icon,
    spinning: bool,
    label: impl Into<SharedString>,
    variant: BtnVariant,
    disabled: bool,
    p: &Palette,
    dm: &DensityMetrics,
    motion_mode: MotionMode,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (bg, border, fg, hover_bg) = match variant {
        BtnVariant::Primary => (p.ink, p.ink, p.pri_text, p.ink_hover),
        BtnVariant::Secondary => (p.paper, p.rule2, p.ink, p.wash),
        BtnVariant::Ghost => (
            gpui::transparent_black(),
            gpui::transparent_black(),
            p.ink2,
            p.wash,
        ),
        BtnVariant::Danger => (p.paper, p.bad_line, p.bad, p.bad_bg),
    };

    let el = div()
        .id(id)
        .h(dm.btn_h)
        .px_3()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap_2()
        .rounded(px(5.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_sm()
        .font_weight(gpui::FontWeight::MEDIUM)
        .child(icon_spin(lead_icon, 14.0, spinning, fg, motion_mode))
        .child(label.into());

    if disabled {
        el.opacity(0.45)
    } else {
        el.cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(on_click)
    }
}

/// Editorial copy button that briefly transforms its icon into a crisp checkmark (`Icon::Check`) with fade motion.
#[allow(clippy::too_many_arguments)]
pub fn copy_btn(
    id: &'static str,
    tag: &str,
    copied_tag: Option<&str>,
    label: &str,
    p: &Palette,
    dm: &DensityMetrics,
    motion_mode: MotionMode,
    on_copy: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let is_copied = copied_tag == Some(tag);
    let (bg, border, fg) = if is_copied {
        (p.ok_bg, p.ok_line, p.ok)
    } else {
        (p.paper, p.rule2, p.ink)
    };
    let hover_bg = if is_copied { p.ok_bg } else { p.wash };
    let ic = if is_copied { Icon::Check } else { Icon::Copy };
    let text = if is_copied { "Copied" } else { label };
    let swap_gen = if is_copied { 901usize } else { 900usize };

    div()
        .id(id)
        .h(dm.btn_h)
        .px_3()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap_2()
        .rounded(px(5.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_sm()
        .font_weight(gpui::FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(on_copy)
        .child(motion::fade_swap(
            div()
                .id((id, swap_gen))
                .flex()
                .items_center()
                .gap_1p5()
                .child(icon(ic, 14.0, fg))
                .child(text.to_string()),
            (id, swap_gen + 100),
            motion_mode,
        ))
}

/// Editorial `.phead`: page header bar with title, calm subtitle, and right actions (`border-b rule`).
pub fn page_head(
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    right_slot: Option<AnyElement>,
    p: &Palette,
) -> Div {
    div()
        .w_full()
        .px_6()
        .py_4()
        .border_b_1()
        .border_color(p.rule)
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .child(title.into()),
                )
                .child(div().text_xs().text_color(p.ink3).child(subtitle.into())),
        )
        .when_some(right_slot, |d, right| d.child(right))
}

/// Editorial `.thead`: 34px `wash` table header row with uppercase 11px tracked column labels.
pub fn table_head(cols: &[(&str, Option<f32>, bool)], p: &Palette) -> Div {
    let mut row = div()
        .w_full()
        .h(px(34.0))
        .px_6()
        .bg(p.wash)
        .border_b_1()
        .border_color(p.rule)
        .flex()
        .items_center()
        .gap_3();

    for &(label, width_opt, right_align) in cols {
        let mut cell = div()
            .text_xs()
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(p.ink3)
            .flex()
            .items_center()
            .when(right_align, |d| d.justify_end());
        if let Some(w) = width_opt {
            cell = cell.w(px(w)).flex_none();
        } else {
            cell = cell.flex_1().min_w_0();
        }
        row = row.child(cell.child(label.to_ascii_uppercase()));
    }
    row
}

/// Editorial `.row`: full-width flat row separated by a 1px bottom rule (`44px` compact / `52px` comfortable).
pub fn list_row(
    id: impl Into<ElementId>,
    selected: bool,
    p: &Palette,
    dm: &DensityMetrics,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let row_bg = if selected { p.sel } else { p.paper };
    let hover_bg = if selected { p.sel } else { p.wash };
    div()
        .id(id)
        .w_full()
        .min_h(dm.row_h)
        .px_6()
        .py_2()
        .border_b_1()
        .border_color(p.rule)
        .bg(row_bg)
        .flex()
        .items_center()
        .gap_3()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(on_click)
}

/// Editorial `.insp`: right-hand inspector column with 1px left rule and vertical scroll.
pub fn inspector_shell(width_px: f32, p: &Palette) -> Stateful<Div> {
    div()
        .id("inspector-pane")
        .w(px(width_px))
        .flex_none()
        .h_full()
        .min_h_0()
        .overflow_y_scroll()
        .border_l_1()
        .border_color(p.rule)
        .bg(p.paper)
        .flex()
        .flex_col()
}

/// 9x9 square + calm status word.
pub fn state_badge(fit: Fit, label: impl Into<SharedString>, p: &Palette) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(7.0))
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(fit.text_color(p))
        .child(div().size(px(9.0)).flex_none().bg(fit.square_color(p)))
        .child(label.into())
}

/// Row of 9x9 squares ("one square is one item", 3px gap).
pub fn fit_strip(cells: &[Fit], p: &Palette) -> Div {
    let mut row = div().flex().flex_wrap().items_center().gap(px(3.0));
    for &c in cells {
        row = row.child(div().size(px(9.0)).flex_none().bg(c.square_color(p)));
    }
    row
}

/// Crisp segmented control with optional custom icons and animated spring active pill (`motion::spring_to`).
pub fn icon_segment<T: Copy + Eq + 'static>(
    id: &'static str,
    options: &[(T, &str, Option<Icon>)],
    active: T,
    p: &Palette,
    motion_mode: MotionMode,
    on_select: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let active_idx = options
        .iter()
        .position(|(v, _, _)| *v == active)
        .unwrap_or(0);
    // Estimate uniform tab width for clean spring indicator slide when segment labels are compact.
    let seg_w = options
        .iter()
        .map(|(_, l, ic)| l.len() as f32 * 6.8 + if ic.is_some() { 34.0 } else { 20.0 })
        .fold(68.0_f32, f32::max)
        .ceil();

    let mut row = div()
        .relative()
        .h(px(30.0))
        .flex()
        .flex_none()
        .items_center()
        .rounded(px(5.0))
        .border_1()
        .border_color(p.rule2)
        .bg(p.paper)
        .overflow_hidden()
        .child(
            div()
                .id((id, 9999usize))
                .absolute()
                .top_0()
                .bottom_0()
                .w(px(seg_w))
                .bg(p.ink)
                .with_spring(
                    (id, 9998usize),
                    motion::spring_to(active_idx as f32 * seg_w, motion_mode),
                    |el, left_x| el.left(px(left_x)),
                ),
        );

    for (idx, &(val, label, opt_icon)) in options.iter().enumerate() {
        let is_on = val == active;
        let cb = on_select.clone();
        let fg = if is_on { p.pri_text } else { p.ink2 };
        let hover_bg = if is_on {
            gpui::transparent_black()
        } else {
            p.wash
        };
        let mut cell = div()
            .id((id, idx))
            .relative()
            .w(px(seg_w))
            .h_full()
            .px_2()
            .flex()
            .items_center()
            .justify_center()
            .gap_1p5()
            .text_xs()
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(fg)
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(move |_, window, cx| cb(val, window, cx))
            .when_some(opt_icon, |d, ic| d.child(icon(ic, 13.0, fg)))
            .child(label.to_string());

        if idx > 0 {
            cell = cell.border_l_1().border_color(p.rule);
        }
        row = row.child(cell);
    }
    row
}

/// Plain text segmented control with spring indicator.
pub fn segment<T: Copy + Eq + 'static>(
    id: &'static str,
    options: &[(T, &str)],
    active: T,
    p: &Palette,
    motion_mode: MotionMode,
    on_select: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let mapped: Vec<(T, &str, Option<Icon>)> = options.iter().map(|&(v, l)| (v, l, None)).collect();
    icon_segment(id, &mapped, active, p, motion_mode, on_select)
}

/// Editorial `.sect` header: small uppercase tracked title + bottom rule (`px_6` or flush).
pub fn section_head_icon(
    ic: Option<Icon>,
    title: impl Into<SharedString>,
    right_slot: Option<AnyElement>,
    p: &Palette,
) -> Div {
    div()
        .w_full()
        .pb_2()
        .mb_2()
        .border_b_1()
        .border_color(p.rule)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .when_some(ic, |d, i| d.child(icon(i, 13.0, p.ink3)))
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.ink3)
                        .child(title.into().to_ascii_uppercase()),
                ),
        )
        .when_some(right_slot, |d, right| d.child(right))
}

/// Compact two-line rule-separated row inside a `rule_box` (used for setup & settings rows).
pub fn row_line_icon(
    ic: Option<Icon>,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    right: AnyElement,
    p: &Palette,
    dm: &DensityMetrics,
) -> Div {
    div()
        .w_full()
        .min_h(dm.row_h)
        .px_3p5()
        .py_2p5()
        .border_b_1()
        .border_color(p.rule)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap_3()
                .when_some(ic, |d, i| d.child(icon(i, 16.0, p.ink2)))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .child(title.into()),
                        )
                        .child(div().text_xs().text_color(p.ink3).child(subtitle.into())),
                ),
        )
        .child(right)
}

/// Hairline 1px bordered inline panel when grouping fields or diagnostics without card drop shadows.
pub fn rule_box(p: &Palette) -> Div {
    div()
        .w_full()
        .min_w_0()
        .rounded(px(5.0))
        .border_1()
        .border_color(p.rule)
        .bg(p.paper)
        .flex()
        .flex_col()
}

/// Key/value metadata row separated by 1px hairline rule.
pub fn kv_row(
    key: impl Into<SharedString>,
    value: impl Into<SharedString>,
    mono: &SharedString,
    p: &Palette,
) -> Div {
    div()
        .w_full()
        .py_1p5()
        .border_b_1()
        .border_color(p.rule)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(div().text_xs().text_color(p.ink3).child(key.into()))
        .child(
            div()
                .font_family(mono.clone())
                .text_xs()
                .text_color(p.ink)
                .child(value.into()),
        )
}

/// Editorial `.tag` chip for tags/versions/formats.
pub fn tag_chip(label: impl Into<SharedString>, mono: &SharedString, p: &Palette) -> Div {
    div()
        .px_1p5()
        .py(px(1.0))
        .rounded(px(3.0))
        .border_1()
        .border_color(p.rule)
        .bg(p.wash)
        .font_family(mono.clone())
        .text_xs()
        .text_color(p.ink2)
        .child(label.into())
}

/// Bottom-right animated status toast (`motion::toast_frame`).
pub fn toast_banner(
    gen: u64,
    kind: Fit,
    message: &str,
    closing_t: Option<f32>,
    p: &Palette,
    motion_mode: MotionMode,
    on_dismiss: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let (bg, border, fg) = match kind {
        Fit::Bad => (p.bad_bg, p.bad_line, p.bad),
        Fit::Warn => (p.warn_bg, p.warn_line, p.warn),
        Fit::Ok | Fit::Off => (p.bar_bg, p.bar_rule, p.bar_text),
    };
    let el = div()
        .id(("toast-banner", gen as usize))
        .occlude()
        .max_w(px(420.0))
        .px_3p5()
        .py_2p5()
        .rounded(px(5.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(state_badge(kind, "", p))
        .child(
            div()
                .flex_1()
                .text_xs()
                .text_color(fg)
                .child(message.to_string()),
        )
        .child(
            div()
                .id(("toast-close", gen as usize))
                .size(px(20.0))
                .rounded(px(3.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.opacity(0.7))
                .on_click(move |ev, w, cx| {
                    cx.stop_propagation();
                    on_dismiss(ev, w, cx);
                })
                .child(icon(Icon::WinClose, 10.0, fg)),
        );
    motion::toast_frame(el, ("toast-anim", gen as usize), closing_t, motion_mode)
}

/// Official engine emblem icon for built-in/planned engines.
pub fn engine_icon(engine_id: &str) -> Icon {
    match engine_id {
        "peanuts" | "peanuts-native" => Icon::EnginePeanuts,
        _ => Icon::Engine,
    }
}

/// Animated toggle switch whose thumb slides horizontally via `motion::spring_snappy`.
pub fn toggle_switch(
    id: &'static str,
    checked: bool,
    p: &Palette,
    motion_mode: MotionMode,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let track_bg = if checked { p.ink } else { p.wash };
    let track_border = if checked { p.ink } else { p.rule2 };
    let thumb_bg = if checked { p.pri_text } else { p.ink3 };
    let target_x = if checked { 16.0 } else { 0.0 };

    div()
        .id(id)
        .w(px(36.0))
        .h(px(20.0))
        .p(px(2.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(track_border)
        .bg(track_bg)
        .flex()
        .flex_none()
        .items_center()
        .cursor_pointer()
        .on_click(on_toggle)
        .child(
            div().relative().size_full().child(
                div()
                    .id((id, 1usize))
                    .size(px(14.0))
                    .rounded(px(3.0))
                    .bg(thumb_bg)
                    .with_spring(
                        (id, 2usize),
                        motion::spring_snappy(target_x, motion_mode),
                        |el, x| el.ml(px(x)),
                    ),
            ),
        )
}

/// Editorial modal dialog with animated backdrop fade, card entrance/exit, and strict click occlusion.
#[allow(clippy::too_many_arguments)]
pub fn modal_dialog(
    id: &'static str,
    gen: u64,
    title: impl Into<SharedString>,
    subtitle: Option<SharedString>,
    width_px: f32,
    body: AnyElement,
    footer: Option<AnyElement>,
    closing_t: Option<f32>,
    p: &Palette,
    motion_mode: MotionMode,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let close_cb = std::rc::Rc::new(on_close);
    let close_top = close_cb.clone();
    let close_bg = close_cb;
    let card = div()
        .id((id, (gen as usize).wrapping_add(10)))
        .occlude()
        .w(px(width_px))
        .max_w_full()
        .rounded(px(5.0))
        .border_1()
        .border_color(p.rule2)
        .bg(p.paper)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .flex()
        .flex_col()
        .child(
            div()
                .px_5()
                .py_3p5()
                .border_b_1()
                .border_color(p.rule)
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_base()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(p.ink)
                                .child(title.into()),
                        )
                        .when_some(subtitle, |d, sub| {
                            d.child(div().text_xs().text_color(p.ink3).child(sub))
                        }),
                )
                .child(
                    div()
                        .id((id, (gen as usize).wrapping_add(11)))
                        .size(px(26.0))
                        .rounded(px(5.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(p.wash))
                        .on_click(move |ev, window, cx| {
                            cx.stop_propagation();
                            close_top(ev, window, cx);
                        })
                        .child(icon(Icon::WinClose, 12.0, p.ink2)),
                ),
        )
        .child(div().px_5().py_4().flex().flex_col().gap_3().child(body))
        .when_some(footer, |d, f| {
            d.child(
                div()
                    .px_5()
                    .py_3()
                    .border_t_1()
                    .border_color(p.rule)
                    .bg(p.wash)
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(f),
            )
        });

    let animated_card = motion::dialog_card_frame(
        card,
        (id, (gen as usize).wrapping_add(12)),
        closing_t,
        motion_mode,
    );
    let backdrop = div()
        .id((id, gen as usize))
        .occlude()
        .absolute()
        .inset_0()
        .bg(gpui::hsla(0.0, 0.0, 0.05, 0.42))
        .flex()
        .items_center()
        .justify_center()
        .p_6()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            close_bg(ev, window, cx);
        })
        .child(animated_card);

    motion::dialog_backdrop_frame(
        backdrop,
        (id, (gen as usize).wrapping_add(13)),
        closing_t,
        motion_mode,
    )
}

/// Upward-animating StatusBar popover anchored cleanly above the bottom status bar with strict occlusion.
#[allow(clippy::too_many_arguments)]
pub fn status_popover(
    id: &'static str,
    gen: u64,
    title: impl Into<SharedString>,
    left_px: Option<f32>,
    right_px: Option<f32>,
    width_px: f32,
    body: AnyElement,
    closing_t: Option<f32>,
    p: &Palette,
    motion_mode: MotionMode,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let close_cb = std::rc::Rc::new(on_close);
    let close_x = close_cb.clone();
    let card = div()
        .id((id, (gen as usize).wrapping_add(1)))
        .occlude()
        .w(px(width_px))
        .rounded(px(5.0))
        .border_1()
        .border_color(p.rule2)
        .bg(p.paper)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .flex()
        .flex_col()
        .child(
            div()
                .px_3p5()
                .py_2()
                .border_b_1()
                .border_color(p.rule)
                .bg(p.wash)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.ink)
                        .child(title.into()),
                )
                .child(
                    div()
                        .id((id, (gen as usize).wrapping_add(2)))
                        .size(px(22.0))
                        .rounded(px(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(p.paper))
                        .on_click(move |ev, w, cx| {
                            cx.stop_propagation();
                            close_x(ev, w, cx);
                        })
                        .child(icon(Icon::WinClose, 11.0, p.ink2)),
                ),
        )
        .child(div().p_3().flex().flex_col().gap_2().child(body));

    let animated = motion::popover_up_frame(
        card,
        (id, (gen as usize).wrapping_add(3)),
        closing_t,
        motion_mode,
    );
    let mut wrap = div().occlude().absolute().bottom(px(32.0));
    if let Some(l) = left_px {
        wrap = wrap.left(px(l));
    }
    if let Some(r) = right_px {
        wrap = wrap.right(px(r));
    }

    div()
        .id((id, (gen as usize).wrapping_add(4)))
        .occlude()
        .absolute()
        .inset_0()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |ev, w, cx| {
            cx.stop_propagation();
            close_cb(ev, w, cx);
        })
        .child(wrap.child(animated))
        .into_any_element()
}

/// View model for one tab inside Mistel's global 38px `tab_strip` (`TabStrip.svelte` geometry).
pub struct TabItemView {
    pub tab_id: u64,
    pub title: SharedString,
    pub tab_icon: Icon,
    pub dirty: bool,
    pub active: bool,
}

#[derive(Clone)]
struct TabDragPayload {
    strip_id: &'static str,
    tab_id: u64,
    title: SharedString,
    tab_icon: Icon,
    bg: Hsla,
    fg: Hsla,
    accent: Hsla,
    border: Hsla,
}

struct TabDragGhost(TabDragPayload);

impl gpui::Render for TabDragGhost {
    fn render(&mut self, _window: &mut Window, _cx: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .h(px(32.0))
            .px_3()
            .rounded(px(6.0))
            .bg(self.0.bg)
            .border_1()
            .border_color(self.0.border)
            .text_color(self.0.fg)
            .text_xs()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .shadow_md()
            .opacity(0.92)
            .flex()
            .items_center()
            .gap_1p5()
            .child(icon(self.0.tab_icon, 13.0, self.0.accent))
            .child(self.0.title.clone())
    }
}

/// Authentic Mistel `TabStrip` bar (`38px` `wash` bar, active `paper` tab fusing down via `-1px` bottom margin).
#[allow(clippy::too_many_arguments)]
pub fn tab_strip(
    id: &'static str,
    tabs: &[TabItemView],
    aside: Option<AnyElement>,
    p: &Palette,
    motion_mode: MotionMode,
    on_select: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
    on_close: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
    on_reorder: impl Fn(u64, usize, Option<bool>, &mut Window, &mut App) + Clone + 'static,
    on_drop_end: impl Fn(u64, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let mut row = div()
        .h(px(38.0))
        .w_full()
        .flex_none()
        .bg(p.wash)
        .border_b_1()
        .border_color(p.rule)
        .flex()
        .items_stretch();

    let mut list = div()
        .id((id, 1usize))
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_x_scroll()
        .flex()
        .items_stretch();

    for (idx, t) in tabs.iter().enumerate() {
        let on_sel = on_select.clone();
        let on_cls_mid = on_close.clone();
        let on_cls_btn = on_close.clone();
        let on_reord_move = on_reorder.clone();
        let on_reord_drop = on_reorder.clone();

        let tab_bg = if t.active {
            p.paper
        } else {
            gpui::transparent_black()
        };
        let tab_fg = if t.active { p.ink } else { p.ink2 };
        let icon_fg = if t.active { p.leaf_accent } else { p.ink3 };
        let hover_bg = if t.active { p.paper } else { p.sel };
        let sel_bg = p.sel;
        let drop_accent = p.leaf_accent;
        let stable_key = t.tab_id as usize;
        let tab_id = t.tab_id;
        let group_id: SharedString = format!("{id}-tab-{stable_key}").into();
        let fw = if t.active {
            gpui::FontWeight::SEMIBOLD
        } else {
            gpui::FontWeight::NORMAL
        };

        let close_btn = div()
            .id((id, 1_000_000usize.wrapping_add(stable_key)))
            .size(px(18.0))
            .flex_none()
            .rounded(px(3.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(p.rule))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                on_cls_btn(idx, w, cx);
            })
            .child(if t.dirty {
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .size(px(6.0))
                            .rounded(px(3.0))
                            .bg(p.ink)
                            .group_hover(group_id.clone(), |s| s.w_0().h_0().opacity(0.0)),
                    )
                    .child(
                        div()
                            .opacity(0.0)
                            .w_0()
                            .h_0()
                            .overflow_hidden()
                            .group_hover(group_id.clone(), |s| {
                                s.opacity(1.0).w(px(10.0)).h(px(10.0))
                            })
                            .child(icon(Icon::WinClose, 10.0, p.ink2)),
                    )
                    .into_any_element()
            } else {
                motion::fade_swap(
                    div()
                        .id((id, 3_000_000usize.wrapping_add(stable_key)))
                        .opacity(if t.active { 0.72 } else { 0.0 })
                        .group_hover(group_id.clone(), |s| s.opacity(1.0))
                        .child(icon(Icon::WinClose, 10.0, p.ink2)),
                    (id, 4_000_000usize.wrapping_add(stable_key)),
                    motion_mode,
                )
            });

        let drag_payload = TabDragPayload {
            strip_id: id,
            tab_id,
            title: t.title.clone(),
            tab_icon: t.tab_icon,
            bg: p.paper,
            fg: p.ink,
            accent: p.leaf_accent,
            border: p.leaf_accent,
        };

        let mut tab_el = div()
            .id((id, 5_000_000usize.wrapping_add(stable_key)))
            .group(group_id)
            .h_full()
            .min_w(px(110.0))
            .max_w(px(210.0))
            .px_2p5()
            .border_r_1()
            .border_color(p.rule)
            .bg(tab_bg)
            .text_color(tab_fg)
            .text_xs()
            .font_weight(fw)
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .flex()
            .items_center()
            .gap_1p5()
            .on_drag(drag_payload, |drag, _pos, _w, cx| {
                cx.new(|_| TabDragGhost(drag.clone()))
            })
            .drag_over::<TabDragPayload>(move |style, drag, _, _| {
                if drag.strip_id == id && drag.tab_id != tab_id {
                    style.bg(sel_bg).border_l_2().border_color(drop_accent)
                } else {
                    style
                }
            })
            .on_drag_move::<TabDragPayload>(move |ev, w, cx| {
                let drag = ev.drag(cx);
                if drag.strip_id == id
                    && drag.tab_id != tab_id
                    && ev.bounds.contains(&ev.event.position)
                {
                    let mid_x = ev.bounds.origin.x + ev.bounds.size.width * 0.5;
                    let after_mid = ev.event.position.x > mid_x;
                    on_reord_move(drag.tab_id, idx, Some(after_mid), w, cx);
                }
            })
            .on_drop::<TabDragPayload>(move |drag, w, cx| {
                if drag.strip_id == id && drag.tab_id != tab_id {
                    on_reord_drop(drag.tab_id, idx, None, w, cx);
                }
            })
            .on_mouse_down(MouseButton::Middle, move |_, w, cx| {
                cx.stop_propagation();
                on_cls_mid(idx, w, cx);
            })
            .on_click(move |_, w, cx| on_sel(idx, w, cx))
            .child(icon(t.tab_icon, 13.0, icon_fg))
            .child(div().flex_1().min_w_0().truncate().child(t.title.clone()))
            .child(close_btn);

        if t.active {
            tab_el = tab_el.mb(px(-1.0));
        }

        list = list.child(tab_el);
    }

    let end_accent = p.leaf_accent;
    let end_sel = p.sel;
    let end_spacer = div()
        .id((id, 999_999usize))
        .flex_1()
        .min_w(px(24.0))
        .h_full()
        .drag_over::<TabDragPayload>(move |style, drag, _, _| {
            if drag.strip_id == id {
                style.bg(end_sel).border_l_2().border_color(end_accent)
            } else {
                style
            }
        })
        .on_drop::<TabDragPayload>(move |drag, w, cx| {
            if drag.strip_id == id {
                on_drop_end(drag.tab_id, w, cx);
            }
        });
    list = list.child(end_spacer);

    row = row.child(list);
    if let Some(a) = aside {
        row = row.child(
            div()
                .flex_none()
                .h_full()
                .px_3()
                .border_l_1()
                .border_color(p.rule)
                .flex()
                .items_center()
                .gap_2()
                .child(a),
        );
    }
    row
}

/// Interactive vertical split-pane resize handle (5px hit area, 1px hairline indicator).
pub fn resize_handle_v(
    id: &'static str,
    active: bool,
    p: &Palette,
    on_mouse_down: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let line_col = if active { p.leaf_accent } else { p.rule };
    let hover_col = p.leaf_accent;
    div()
        .id(id)
        .group(id)
        .w(px(5.0))
        .h_full()
        .flex_none()
        .flex()
        .justify_center()
        .cursor_col_resize()
        .on_mouse_down(MouseButton::Left, on_mouse_down)
        .child(
            div()
                .w(px(if active { 2.0 } else { 1.0 }))
                .h_full()
                .bg(line_col)
                .group_hover(id, move |s| s.w(px(2.0)).bg(hover_col)),
        )
}

/// Interactive horizontal split-pane resize handle (5px hit area, 1px hairline indicator).
pub fn resize_handle_h(
    id: &'static str,
    active: bool,
    p: &Palette,
    on_mouse_down: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let line_col = if active { p.leaf_accent } else { p.rule };
    let hover_col = p.leaf_accent;
    div()
        .id(id)
        .group(id)
        .w_full()
        .h(px(5.0))
        .flex_none()
        .flex()
        .items_center()
        .cursor_row_resize()
        .on_mouse_down(MouseButton::Left, on_mouse_down)
        .child(
            div()
                .h(px(if active { 2.0 } else { 1.0 }))
                .w_full()
                .bg(line_col)
                .group_hover(id, move |s| s.h(px(2.0)).bg(hover_col)),
        )
}

/// Collapsible section with motion-animated reveal when expanded.
#[allow(clippy::too_many_arguments, dead_code)]
pub fn collapsible_section(
    id: &'static str,
    ic: Option<Icon>,
    title: impl Into<SharedString>,
    expanded: bool,
    right_slot: Option<AnyElement>,
    body: AnyElement,
    p: &Palette,
    motion_mode: MotionMode,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let mut out = div().w_full().flex().flex_col();
    out = out.child(
        div()
            .id((id, 1usize))
            .w_full()
            .py_2()
            .border_b_1()
            .border_color(p.rule)
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .cursor_pointer()
            .hover(|s| s.bg(p.wash))
            .on_click(on_toggle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon(
                        if expanded {
                            Icon::ChevronDown
                        } else {
                            Icon::ArrowRight
                        },
                        12.0,
                        p.ink3,
                    ))
                    .when_some(ic, |d, i| d.child(icon(i, 13.0, p.ink2)))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(p.ink2)
                            .child(title.into().to_ascii_uppercase()),
                    ),
            )
            .when_some(right_slot, |d, r| d.child(r)),
    );
    if expanded {
        out = out.child(motion::expand_panel(
            div().id((id, 2usize)).w_full().pt_2().child(body),
            (id, 3usize),
            motion_mode,
        ));
    }
    out
}

/// Editorial keycap shortcut chip (`Ctrl K`, `Esc`, etc.) matching Mistel's `.kbd` styling.
pub fn kbd_chip(keys: impl Into<SharedString>, mono: &SharedString, p: &Palette) -> Div {
    div()
        .px_1p5()
        .h(px(18.0))
        .rounded(px(3.0))
        .border_1()
        .border_color(p.rule2)
        .bg(p.paper)
        .font_family(mono.clone())
        .text_xs()
        .text_color(p.ink2)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .child(keys.into())
}
