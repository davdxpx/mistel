//! Editorial Mistel UI primitives: 1px rules, 5px corners, no shadows, no gradients.

use gpui::{
    div, prelude::*, px, AnyElement, App, ClickEvent, Div, ElementId, Hsla, SharedString, Stateful,
    Window,
};

use crate::icons::{icon, Icon};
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
        .when_some(lead_icon, |d, ic| d.child(icon(ic, 15.0, fg)))
        .child(label.into());

    if let Some(chip) = key_chip {
        let chip_bg = if variant == BtnVariant::Primary {
            p.ink_hover
        } else {
            p.paper
        };
        let chip_border = if variant == BtnVariant::Primary {
            p.ink2
        } else {
            p.rule2
        };
        let chip_fg = if variant == BtnVariant::Primary {
            p.bar_text
        } else {
            p.ink2
        };
        el = el.child(
            div()
                .font_family(mono.clone())
                .text_xs()
                .px_1p5()
                .py(px(1.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(chip_border)
                .bg(chip_bg)
                .text_color(chip_fg)
                .child(chip.to_string()),
        );
    }

    if disabled {
        el.opacity(0.5)
    } else {
        el.cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(on_click)
    }
}

/// Crisp button without a leading icon.
#[allow(clippy::too_many_arguments)]
#[allow(dead_code)]
pub fn btn(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    variant: BtnVariant,
    key_chip: Option<&str>,
    disabled: bool,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    btn_icon(
        id, None, label, variant, key_chip, disabled, p, dm, mono, on_click,
    )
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

/// Row of 9x9 squares ("one square is one item").
pub fn fit_strip(cells: &[Fit], p: &Palette) -> Div {
    let mut row = div().flex().flex_wrap().gap(px(3.0));
    for &c in cells {
        row = row.child(div().size(px(9.0)).bg(c.square_color(p)));
    }
    row
}

/// Segmented option strip for binary/multi-choice controls, with optional custom Mistel icons.
pub fn icon_segment<T: Copy + Eq + 'static>(
    id: &'static str,
    options: &[(T, &str, Option<Icon>)],
    active: T,
    p: &Palette,
    on_select: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let mut wrap = div()
        .flex()
        .flex_none()
        .items_center()
        .p(px(2.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(p.rule2)
        .bg(p.wash)
        .gap(px(2.0));

    for (idx, &(val, label, opt_icon)) in options.iter().enumerate() {
        let is_on = val == active;
        let cb = on_select.clone();
        let bg = if is_on {
            p.ink
        } else {
            gpui::transparent_black()
        };
        let fg = if is_on { p.pri_text } else { p.ink2 };
        let hover = if is_on { p.ink } else { p.paper };
        wrap = wrap.child(
            div()
                .id((id, idx))
                .px_2p5()
                .py(px(5.0))
                .rounded(px(4.0))
                .bg(bg)
                .text_color(fg)
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .flex()
                .items_center()
                .gap_1p5()
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, window, cx| cb(val, window, cx))
                .when_some(opt_icon, |d, ic| d.child(icon(ic, 14.0, fg)))
                .child(label.to_string()),
        );
    }
    wrap
}

/// Plain text segmented control.
pub fn segment<T: Copy + Eq + 'static>(
    id: &'static str,
    options: &[(T, &str)],
    active: T,
    p: &Palette,
    on_select: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let mapped: Vec<(T, &str, Option<Icon>)> = options.iter().map(|&(v, l)| (v, l, None)).collect();
    icon_segment(id, &mapped, active, p, on_select)
}

/// Crisp bordered container box with 1px rule and 5px radius.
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

/// Single key-value row with bottom rule separator and clean wrapping for narrow windows.
pub fn kv_row(
    key: impl Into<SharedString>,
    val: impl Into<SharedString>,
    mono_val: bool,
    p: &Palette,
    mono: &SharedString,
) -> Div {
    let mut v = div()
        .flex_1()
        .min_w_0()
        .text_sm()
        .text_color(p.ink)
        .overflow_hidden()
        .child(val.into());
    if mono_val {
        v = v.font_family(mono.clone());
    }
    div()
        .w_full()
        .min_w_0()
        .flex()
        .items_start()
        .justify_between()
        .gap_4()
        .px_3p5()
        .py_2p5()
        .border_b_1()
        .border_color(p.rule)
        .child(
            div()
                .w(px(170.0))
                .flex_none()
                .text_sm()
                .text_color(p.ink2)
                .child(key.into()),
        )
        .child(v)
}

/// Section header with optional leading icon, title, and calm explanatory line.
pub fn section_head_icon(
    lead_icon: Option<Icon>,
    title: impl Into<SharedString>,
    note: Option<&str>,
    p: &Palette,
) -> Div {
    let mut box_el = div().w_full().min_w_0().flex().flex_col().gap_1().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .when_some(lead_icon, |d, ic| d.child(icon(ic, 18.0, p.ink)))
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(p.ink)
                    .child(title.into()),
            ),
    );
    if let Some(n) = note {
        box_el = box_el.child(div().text_sm().text_color(p.ink2).child(n.to_string()));
    }
    box_el
}

/// Row line with an optional leading custom icon.
pub fn row_line_icon(
    lead_icon: Option<Icon>,
    title: impl Into<SharedString>,
    sub: impl Into<SharedString>,
    right: AnyElement,
    p: &Palette,
    dm: &DensityMetrics,
) -> Div {
    div()
        .w_full()
        .min_w_0()
        .min_h(dm.row_h)
        .px_3p5()
        .py_2p5()
        .border_b_1()
        .border_color(p.rule)
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex()
                .items_start()
                .gap_2p5()
                .flex_1()
                .min_w(px(220.0))
                .when_some(lead_icon, |d, ic| {
                    d.child(div().pt(px(2.0)).child(icon(ic, 16.0, p.ink2)))
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(p.ink)
                                .child(title.into()),
                        )
                        .child(div().text_xs().text_color(p.ink2).child(sub.into())),
                ),
        )
        .child(div().flex_none().child(right))
}
