//! Editorial Mistel UI primitives matching the design system:
//! "Rows, rules and 5px corners: no cards, shadows or gradients."

use gpui::{
    div, prelude::*, px, AnimationExt as _, AnyElement, App, ClickEvent, Div, ElementId, Hsla,
    SharedString, Stateful, Window,
};
use mistel_runtime::settings::MotionMode;

use crate::icons::{icon, Icon};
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

/// Bottom-right animated status toast (`motion::toast_enter`).
pub fn toast_banner(
    gen: u64,
    kind: Fit,
    message: &str,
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
                .px_1()
                .cursor_pointer()
                .text_xs()
                .text_color(fg)
                .child("x")
                .on_click(on_dismiss),
        );
    motion::toast_enter(el, ("toast-anim", gen as usize), motion_mode)
}
