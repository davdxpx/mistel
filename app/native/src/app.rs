//! Root GPUI application entity: real native window chrome, morph animation driver, keyboard
//! shortcuts, and dispatch between the global 40/60 setup and the main Mistel shell.

use std::time::Instant;

use gpui::{
    div, prelude::*, px, App, Context, Div, FocusHandle, KeyDownEvent, Window, WindowControlArea,
};
use mistel_runtime::settings::AppMode;
use mistel_runtime::updater::{self, UpdateCheckResult};
use mistel_runtime::AppPaths;

use crate::assets::FontSet;
use crate::icons::{icon, mistel_mark, Icon};
use crate::state::{filter_palette_actions, AppStage, MistelState, ScreenId};
use crate::theme::{morph_duration_ms, DensityMetrics, Palette};

pub struct MistelApp {
    pub state: MistelState,
    pub focus_handle: FocusHandle,
}

impl MistelApp {
    pub fn new(paths: AppPaths, fonts: FontSet, cx: &mut Context<Self>) -> Self {
        let state = MistelState::load(paths, fonts);
        let focus_handle = cx.focus_handle();
        Self {
            state,
            focus_handle,
        }
    }

    pub fn palette(&self, window: &Window) -> Palette {
        Palette::resolve(&self.state.settings, window.appearance())
    }

    pub fn density(&self) -> DensityMetrics {
        DensityMetrics::from_density(self.state.settings.density)
    }

    pub fn trigger_update_check(&mut self, cx: &mut Context<Self>) {
        if self.state.update_checking {
            return;
        }
        self.state.update_checking = true;
        self.state.update_error = None;
        cx.notify();

        let endpoint = self.state.update_endpoint().to_string();
        let pubkey = self.state.update_pubkey().map(str::to_string);
        let version = env!("CARGO_PKG_VERSION").to_string();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    updater::check_for_updates_blocking(&endpoint, pubkey.as_deref(), &version)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.state.update_checking = false;
                match res {
                    Ok(r) => {
                        app.state.update_result = Some(r);
                        app.state.update_error = None;
                    }
                    Err(e) => {
                        app.state.update_error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn run_palette_action(&mut self, id: &str, cx: &mut Context<Self>) {
        self.state.palette_open = false;
        self.state.palette_query.clear();
        self.state.palette_selected = 0;
        match id {
            "go-projects" => {
                self.state.set_mode(AppMode::Studio);
                self.state.go_screen(ScreenId::Projects);
            }
            "go-library" => self.state.go_screen(ScreenId::Library),
            "go-packs" => {
                self.state.set_mode(AppMode::Player);
                self.state.go_screen(ScreenId::Packs);
            }
            "go-devices" => {
                self.state.set_mode(AppMode::Player);
                self.state.go_screen(ScreenId::Devices);
            }
            "go-tools" => {
                self.state.set_mode(AppMode::Studio);
                self.state.go_screen(ScreenId::Tools);
            }
            "go-settings" => self.state.go_screen(ScreenId::Settings),
            "mode-toggle" => {
                let next = match self.state.settings.app_mode {
                    AppMode::Player => AppMode::Studio,
                    AppMode::Studio => AppMode::Player,
                };
                self.state.set_mode(next);
            }
            "theme-toggle" => {
                let next = match self.state.settings.theme {
                    mistel_runtime::ThemeMode::Dark => mistel_runtime::ThemeMode::Light,
                    _ => mistel_runtime::ThemeMode::Dark,
                };
                self.state.set_theme(next);
            }
            "check-updates" => {
                self.state.settings_section = crate::state::SettingsSection::Updates;
                self.state.go_screen(ScreenId::Settings);
                self.trigger_update_check(cx);
            }
            "rerun-setup" => self.state.reopen_setup(),
            _ => {}
        }
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let ctrl = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;

        if ctrl && key.eq_ignore_ascii_case("k") && matches!(self.state.stage, AppStage::Shell) {
            self.state.palette_open = !self.state.palette_open;
            self.state.palette_query.clear();
            self.state.palette_selected = 0;
            cx.notify();
            return;
        }

        if self.state.palette_open {
            match key {
                "escape" => {
                    self.state.palette_open = false;
                    self.state.palette_query.clear();
                    cx.notify();
                }
                "backspace" => {
                    self.state.palette_query.pop();
                    self.state.palette_selected = 0;
                    cx.notify();
                }
                "up" => {
                    let count = filter_palette_actions(&self.state.palette_query).len();
                    if count > 0 {
                        self.state.palette_selected = self
                            .state
                            .palette_selected
                            .checked_sub(1)
                            .unwrap_or(count - 1);
                        cx.notify();
                    }
                }
                "down" => {
                    let count = filter_palette_actions(&self.state.palette_query).len();
                    if count > 0 {
                        self.state.palette_selected = (self.state.palette_selected + 1) % count;
                        cx.notify();
                    }
                }
                "enter" => {
                    let items = filter_palette_actions(&self.state.palette_query);
                    if let Some(act) = items.get(self.state.palette_selected) {
                        self.run_palette_action(act.id, cx);
                    }
                }
                _ => {
                    if let Some(ch) = &event.keystroke.key_char {
                        if !ctrl && !ch.chars().any(char::is_control) {
                            self.state.palette_query.push_str(ch);
                            self.state.palette_selected = 0;
                            cx.notify();
                        }
                    }
                }
            }
            return;
        }

        if matches!(self.state.stage, AppStage::Setup) && key == "enter" {
            let total = self.state.active_setup_steps().len();
            if self.state.setup_step_idx + 1 >= total {
                self.state.finish_setup();
                cx.notify();
            }
        }
    }

    fn advance_morph(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<f32> {
        let dur = morph_duration_ms(self.state.settings.motion) as f32;
        match self.state.stage {
            AppStage::MorphToShell { started_at } => {
                if dur <= 0.0 {
                    self.state.stage = AppStage::Shell;
                    return None;
                }
                let raw = (Instant::now().duration_since(started_at).as_secs_f32() * 1000.0 / dur)
                    .clamp(0.0, 1.0);
                let eased = 1.0 - (1.0 - raw).powi(4);
                if raw >= 1.0 {
                    self.state.stage = AppStage::Shell;
                    None
                } else {
                    let entity = cx.entity_id();
                    window.on_next_frame(move |_, cx| cx.notify(entity));
                    Some(eased)
                }
            }
            AppStage::MorphToSetup { started_at } => {
                if dur <= 0.0 {
                    self.state.stage = AppStage::Setup;
                    return None;
                }
                let raw = (Instant::now().duration_since(started_at).as_secs_f32() * 1000.0 / dur)
                    .clamp(0.0, 1.0);
                let eased = 1.0 - (1.0 - raw).powi(4);
                if raw >= 1.0 {
                    self.state.stage = AppStage::Setup;
                    None
                } else {
                    let entity = cx.entity_id();
                    window.on_next_frame(move |_, cx| cx.notify(entity));
                    Some(1.0 - eased)
                }
            }
            _ => None,
        }
    }

    fn render_titlebar(
        &mut self,
        p: &Palette,
        in_shell: bool,
        sidebar_w: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_max = window.is_maximized();
        let active_place = if in_shell {
            self.state.screen.label()
        } else {
            "Setup"
        };

        div()
            .h(px(38.0))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .bg(p.paper)
            .border_b_1()
            .border_color(p.rule)
            .child(
                div()
                    .w(px(sidebar_w))
                    .h_full()
                    .flex_none()
                    .bg(p.leaf)
                    .border_r_1()
                    .border_color(p.rule)
                    .px_3p5()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .window_control_area(WindowControlArea::Drag)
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
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .px_4()
                            .h_full()
                            .flex()
                            .items_center()
                            .window_control_area(WindowControlArea::Drag)
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(p.ink2)
                                    .child(active_place),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .window_control_area(WindowControlArea::Drag),
                    )
                    .when(in_shell, |d| {
                        d.child(
                            div()
                                .id("titlebar-search")
                                .w(px(300.0))
                                .h(px(26.0))
                                .px_2p5()
                                .rounded(px(5.0))
                                .border_1()
                                .border_color(p.rule2)
                                .bg(p.wash)
                                .flex()
                                .flex_none()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .cursor_pointer()
                                .hover(|s| s.border_color(p.ink3))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.state.palette_open = true;
                                    this.state.palette_query.clear();
                                    this.state.palette_selected = 0;
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(icon(Icon::Search, 14.0, p.ink3))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.ink3)
                                                .child("Search commands..."),
                                        ),
                                )
                                .child(
                                    div()
                                        .font_family(self.state.fonts.mono.clone())
                                        .text_xs()
                                        .text_color(p.ink2)
                                        .child("Ctrl K"),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .window_control_area(WindowControlArea::Drag),
                    )
                    .child(
                        div()
                            .h_full()
                            .flex_none()
                            .flex()
                            .items_center()
                            .child(win_control_btn(
                                "win-min",
                                Icon::WinMinimize,
                                WindowControlArea::Min,
                                false,
                                p,
                                |w, _| w.minimize_window(),
                            ))
                            .child(win_control_btn(
                                "win-max",
                                if is_max {
                                    Icon::WinRestore
                                } else {
                                    Icon::WinMaximize
                                },
                                WindowControlArea::Max,
                                false,
                                p,
                                |w, _| w.zoom_window(),
                            ))
                            .child(win_control_btn(
                                "win-close",
                                Icon::WinClose,
                                WindowControlArea::Close,
                                true,
                                p,
                                |w, _| w.remove_window(),
                            )),
                    ),
            )
    }

    pub fn update_status_text(&self) -> String {
        if self.state.update_checking {
            return "Checking...".to_string();
        }
        if let Some(err) = &self.state.update_error {
            return format!("Check failed: {err}");
        }
        match &self.state.update_result {
            None => "Not checked yet".to_string(),
            Some(UpdateCheckResult::Off) => "Updates disabled in this build".to_string(),
            Some(UpdateCheckResult::Current) => {
                format!("Up to date ({})", env!("CARGO_PKG_VERSION"))
            }
            Some(UpdateCheckResult::Available { version, .. }) => {
                format!("Mistel {version} is available")
            }
        }
    }
}

fn win_control_btn(
    id: &'static str,
    ic: Icon,
    area: WindowControlArea,
    is_close: bool,
    p: &Palette,
    on_click_unix: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let hover_bg = if is_close { p.bad } else { p.wash };
    let hover_fg = if is_close { p.pri_text } else { p.ink };

    let el = div()
        .id(id)
        .w(px(46.0))
        .h_full()
        .window_control_area(area)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
        .child(icon(ic, 14.0, p.ink2));

    #[cfg(not(target_os = "windows"))]
    {
        el.on_click(move |_, window, cx| on_click_unix(window, cx))
    }
    #[cfg(target_os = "windows")]
    {
        let _ = on_click_unix;
        el
    }
}

impl Render for MistelApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette(window);
        let morph_t = self.advance_morph(window, cx);
        let win_width = f32::from(window.viewport_size().width).max(900.0);
        let setup_w = (win_width * 0.38).clamp(280.0, 440.0);

        let (in_shell, bar_w) = match (self.state.stage, morph_t) {
            (AppStage::Shell, _) => (true, 216.0),
            (AppStage::Setup, _) => (false, setup_w),
            (_, Some(t)) => (false, setup_w + (216.0 - setup_w) * t),
            (_, None) => (true, 216.0),
        };

        let body = if in_shell {
            self.render_shell(window, cx)
        } else {
            self.render_setup(&p, morph_t, win_width, cx)
        };

        let mut root = div()
            .id("mistel-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .font_family(self.state.fonts.sans.clone())
            .size_full()
            .flex()
            .flex_col()
            .bg(p.paper)
            .text_color(p.ink)
            .child(self.render_titlebar(&p, in_shell, bar_w, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .w_full()
                    .flex()
                    .child(body),
            );

        if in_shell {
            root = root.child(self.render_status_bar(&p));
        }

        if self.state.palette_open && in_shell {
            root = root.child(self.render_command_palette(&p, cx));
        }

        root
    }
}
