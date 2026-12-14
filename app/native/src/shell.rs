//! Main Mistel shell: continuous 216px mistletoe sidebar (no brand divider, no right border)
//! with spring-sliding active paper marker, 38px content titlebar, screen dispatch, and Ctrl+K palette.

use gpui::{
    div, prelude::*, px, AnimationExt as _, Context, Div, Stateful, Window, WindowControlArea,
};
use mistel_runtime::settings::AppMode;

use crate::app::MistelApp;
use crate::components::{btn_icon, BtnVariant};
use crate::icons::{icon, mistel_mark, Icon};
use crate::motion;
use crate::screens;
use crate::state::{filter_palette_actions, ScreenId};
use crate::theme::Palette;

pub fn screen_icon(screen: ScreenId) -> Icon {
    match screen {
        ScreenId::Projects => Icon::Projects,
        ScreenId::Library => Icon::Library,
        ScreenId::Packs => Icon::Packs,
        ScreenId::Editor => Icon::Editor,
        ScreenId::Tools => Icon::Tools,
        ScreenId::Devices => Icon::Devices,
        ScreenId::Settings => Icon::Settings,
    }
}

impl MistelApp {
    pub fn render_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette(window);
        let dm = self.density();

        let sidebar = self.render_sidebar(&p, cx);
        let titlebar = self.render_content_titlebar(&p, true, window, cx);
        let screen_body = match self.state.screen {
            ScreenId::Projects => screens::projects::render(self, &p, &dm, cx),
            ScreenId::Library => screens::library::render(self, &p, &dm, cx),
            ScreenId::Packs => screens::packs::render(self, &p, &dm, cx),
            ScreenId::Editor => screens::editor::render(self, &p, &dm, cx),
            ScreenId::Tools => screens::tools::render(self, &p, &dm, cx),
            ScreenId::Devices => screens::devices::render(self, &p, &dm, cx),
            ScreenId::Settings => screens::settings::render(self, &p, &dm, cx),
        };

        let revealed = motion::reveal(
            div()
                .id(("screen-wrap", self.state.screen_anim_gen))
                .size_full()
                .flex_1()
                .min_h_0()
                .child(screen_body),
            ("screen-reveal", self.state.screen_anim_gen),
            self.state.settings.motion,
        );

        div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .child(sidebar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .bg(p.paper)
                    .child(titlebar)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(revealed),
                    ),
            )
    }

    /// Continuous 216px mistletoe sidebar: zero divider below brand, zero right border,
    /// and a spring-animated flush-right paper marker merging into the workspace.
    fn render_sidebar(&mut self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let mode = self.state.settings.app_mode;
        let items = ScreenId::for_mode(mode);
        let active = self.state.screen;
        let active_idx = items.iter().position(|&s| s == active);
        let motion_mode = self.state.settings.motion;

        const ROW_STRIDE: f32 = 38.0;
        let mut nav_stack = div().relative().w_full().flex().flex_col();

        if let Some(idx) = active_idx {
            nav_stack = nav_stack.child(
                div()
                    .id("sidebar-active-marker")
                    .absolute()
                    .left_3()
                    .right_0()
                    .h(px(36.0))
                    .rounded_l(px(5.0))
                    .bg(p.paper)
                    .with_spring(
                        "sidebar-marker-spring",
                        motion::spring_to(idx as f32 * ROW_STRIDE, motion_mode),
                        |el, y| el.top(px(y)),
                    ),
            );
        }

        for (i, &screen) in items.iter().enumerate() {
            let is_active = screen == active;
            let fg = if is_active { p.ink } else { p.leaf_ink };
            let hover_bg = if is_active {
                gpui::transparent_black()
            } else {
                p.leaf_hover
            };
            nav_stack = nav_stack.child(
                div()
                    .id(("nav-item", i))
                    .relative()
                    .h(px(ROW_STRIDE))
                    .ml_3()
                    .pl_3()
                    .pr_3()
                    .rounded_l(px(5.0))
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .text_sm()
                    .font_weight(if is_active {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::MEDIUM
                    })
                    .text_color(fg)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.go_screen(screen);
                        cx.notify();
                    }))
                    .child(icon(screen_icon(screen), 15.0, fg))
                    .child(screen.label()),
            );
        }

        let settings_on = active == ScreenId::Settings;
        let settings_fg = if settings_on { p.ink } else { p.leaf_ink };
        let settings_bg = if settings_on {
            p.paper
        } else {
            gpui::transparent_black()
        };

        let mode_label = match mode {
            AppMode::Player => "Player mode",
            AppMode::Studio => "Studio mode",
        };

        div()
            .w(px(216.0))
            .h_full()
            .min_h_0()
            .flex_none()
            .bg(p.leaf)
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(38.0))
                            .w_full()
                            .px_4()
                            .flex()
                            .items_center()
                            .justify_between()
                            .window_control_area(WindowControlArea::Drag)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2p5()
                                    .child(mistel_mark(20.0, p))
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(p.leaf_ink)
                                            .child("Mistel"),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(self.state.fonts.mono.clone())
                                    .text_xs()
                                    .text_color(p.leaf_muted_ink)
                                    .child(mode_label),
                            ),
                    )
                    .child(div().pt_2().child(nav_stack)),
            )
            .child(
                div().pb_3().w_full().flex().flex_col().gap_1().child(
                    div()
                        .id("nav-settings")
                        .h(px(36.0))
                        .ml_3()
                        .pl_3()
                        .pr_3()
                        .rounded_l(px(5.0))
                        .bg(settings_bg)
                        .text_color(settings_fg)
                        .flex()
                        .items_center()
                        .gap_2p5()
                        .text_sm()
                        .font_weight(if settings_on {
                            gpui::FontWeight::SEMIBOLD
                        } else {
                            gpui::FontWeight::MEDIUM
                        })
                        .cursor_pointer()
                        .hover(move |s| if settings_on { s } else { s.bg(p.leaf_hover) })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.go_screen(ScreenId::Settings);
                            cx.notify();
                        }))
                        .child(icon(Icon::Settings, 15.0, settings_fg))
                        .child("Settings"),
                ),
            )
    }

    pub fn render_command_palette(&mut self, p: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let actions = filter_palette_actions(&self.state.palette_query);
        let selected = self
            .state
            .palette_selected
            .min(actions.len().saturating_sub(1));
        let dm = self.density();
        let mono = self.state.fonts.mono.clone();

        let mut list = div().flex().flex_col();
        for (idx, act) in actions.iter().enumerate() {
            let is_sel = idx == selected;
            let id = act.id;
            list = list.child(
                div()
                    .id(("pal-item", idx))
                    .w_full()
                    .px_3p5()
                    .py_2()
                    .border_b_1()
                    .border_color(p.rule)
                    .bg(if is_sel { p.sel } else { p.paper })
                    .flex()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .hover(|s| s.bg(p.wash))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.run_palette_action(id, cx);
                    }))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(if is_sel {
                                gpui::FontWeight::MEDIUM
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(p.ink)
                            .child(act.label),
                    )
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_xs()
                            .text_color(p.ink3)
                            .child(act.category),
                    ),
            );
        }
        if actions.is_empty() {
            list = list.child(
                div()
                    .px_4()
                    .py_5()
                    .text_xs()
                    .text_color(p.ink3)
                    .child("No matching command."),
            );
        }

        let panel = motion::reveal(
            div()
                .id("palette-modal-card")
                .w(px(540.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(p.rule2)
                .bg(p.paper)
                .flex()
                .flex_col()
                .on_click(|_, _, _| {})
                .child(
                    div()
                        .px_3p5()
                        .py_2p5()
                        .border_b_1()
                        .border_color(p.rule)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(icon(Icon::Search, 14.0, p.ink3))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(if self.state.palette_query.is_empty() {
                                            p.ink3
                                        } else {
                                            p.ink
                                        })
                                        .child(if self.state.palette_query.is_empty() {
                                            "Type a command or destination...".to_string()
                                        } else {
                                            self.state.palette_query.clone()
                                        }),
                                ),
                        )
                        .child(btn_icon(
                            "pal-close",
                            None,
                            "Esc",
                            BtnVariant::Secondary,
                            None,
                            false,
                            p,
                            &dm,
                            &mono,
                            cx.listener(|this, _, _, cx| {
                                this.state.palette_open = false;
                                this.state.palette_query.clear();
                                cx.notify();
                            }),
                        )),
                )
                .child(
                    div()
                        .id("pal-scroll")
                        .max_h(px(340.0))
                        .overflow_y_scroll()
                        .child(list),
                ),
            "palette-reveal",
            self.state.settings.motion,
        );

        div()
            .id("palette-backdrop")
            .absolute()
            .inset_0()
            .bg(gpui::hsla(0.0, 0.0, 0.05, 0.45))
            .flex()
            .justify_center()
            .pt(px(72.0))
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.palette_open = false;
                this.state.palette_query.clear();
                cx.notify();
            }))
            .child(panel)
    }
}
