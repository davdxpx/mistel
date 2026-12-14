//! Global 40/60 first-run setup UI: continuous mistletoe green rail on the left, clean
//! editorial decision surface on the right, real toolchain + ADB setup, and smooth morph.

use gpui::{div, prelude::*, px, Context, Div, Window, WindowControlArea};
use mistel_runtime::engines::EngineSupport;
use mistel_runtime::settings::{AppMode, ThemeMode};

use crate::app::MistelApp;
use crate::components::{
    btn_icon, engine_icon, fit_strip, icon_segment, row_line_icon, rule_box, section_head_icon,
    state_badge, BtnVariant, Fit,
};
use crate::icons::{icon, mistel_mark, Icon};
use crate::motion;
use crate::state::SetupStep;
use crate::theme::{DensityMetrics, Palette};

fn step_icon(step: SetupStep, mode: AppMode) -> Icon {
    match step {
        SetupStep::Welcome => match mode {
            AppMode::Player => Icon::ModePlayer,
            AppMode::Studio => Icon::ModeStudio,
        },
        SetupStep::Workspace => Icon::Folder,
        SetupStep::Engines => Icon::Engine,
        SetupStep::Ready => Icon::Devices,
    }
}

impl MistelApp {
    pub fn render_setup(
        &mut self,
        p: &Palette,
        morph_t: Option<f32>,
        setup_w: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let dm = self.density();
        let steps = self.state.active_setup_steps();
        let current = self.state.current_setup_step();
        let total = steps.len();
        let step_idx = self.state.setup_step_idx;

        let left_width = match morph_t {
            Some(t) => px(setup_w + (216.0 - setup_w) * t),
            None => px(setup_w),
        };
        let morphing = morph_t.is_some();
        let logo_size = match morph_t {
            Some(t) => 48.0 + (20.0 - 48.0) * t,
            None => 48.0,
        };

        let mut rail = div().flex().flex_col().gap_1();
        for (idx, step) in steps.iter().enumerate() {
            let is_active = idx == step_idx;
            let is_done = idx < step_idx;
            let item_bg = if is_active {
                p.paper
            } else {
                gpui::transparent_black()
            };
            let item_fg = if is_active {
                p.ink
            } else if is_done {
                p.leaf_ink
            } else {
                p.leaf_muted_ink
            };
            let ic_color = if is_active {
                p.ink
            } else if is_done {
                p.leaf_accent
            } else {
                p.leaf_muted_ink
            };

            let row = div()
                .id(("setup-rail", idx))
                .px_3()
                .py_2()
                .rounded(px(5.0))
                .bg(item_bg)
                .text_color(item_fg)
                .flex()
                .items_center()
                .gap_2p5()
                .cursor_pointer()
                .hover(move |s| if is_active { s } else { s.bg(p.leaf_hover) })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.set_setup_step(idx);
                    cx.notify();
                }))
                .child(icon(
                    step_icon(*step, self.state.settings.app_mode),
                    15.0,
                    ic_color,
                ))
                .child(
                    div()
                        .text_sm()
                        .font_weight(if is_active {
                            gpui::FontWeight::BOLD
                        } else {
                            gpui::FontWeight::MEDIUM
                        })
                        .child(format!("{}. {}", idx + 1, step.rail_label())),
                )
                .when(is_done, |d| {
                    d.child(div().ml_auto().flex().items_center().child(icon(
                        Icon::Check,
                        14.0,
                        p.leaf_accent,
                    )))
                });
            rail = rail.child(row);
        }

        let left_panel = div()
            .w(left_width)
            .h_full()
            .min_h_0()
            .flex_none()
            .bg(p.leaf)
            .px_6()
            .pb_6()
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .h(px(if morphing { 38.0 } else { 54.0 }))
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_3()
                            .window_control_area(WindowControlArea::Drag)
                            .child(mistel_mark(logo_size, p))
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.leaf_ink)
                                    .child("Mistel"),
                            ),
                    )
                    .when(!morphing, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(self.state.fonts.mono.clone())
                                        .text_color(p.leaf_muted_ink)
                                        .child(format!("STEP {} OF {}", step_idx + 1, total)),
                                )
                                .child(
                                    div()
                                        .text_xl()
                                        .line_height(px(26.0))
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(p.leaf_ink)
                                        .child(current.headline()),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .line_height(px(19.0))
                                        .text_color(p.leaf_muted_ink)
                                        .child(current.summary(self.state.settings.app_mode)),
                                ),
                        )
                        .child(rail)
                    }),
            )
            .when(!morphing, |d| {
                d.child(
                    div()
                        .pt_3()
                        .border_t_1()
                        .border_color(p.leaf_hover)
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_xs()
                        .text_color(p.leaf_muted_ink)
                        .child(format!("Mistel {}", env!("CARGO_PKG_VERSION")))
                        .child("GPL-3.0 / MIT format"),
                )
            });

        let right_content = match current {
            SetupStep::Welcome => self.render_step_welcome(p, cx),
            SetupStep::Workspace => self.render_step_workspace(p, &dm, cx),
            SetupStep::Engines => self.render_step_engines(p, &dm, cx),
            SetupStep::Ready => self.render_step_ready(p, &dm, cx),
        };

        let animated_body = if !morphing {
            motion::slide_in_x(
                div()
                    .id(("setup-step-box", self.state.setup_anim_gen))
                    .w_full()
                    .child(right_content),
                ("setup-step-anim", self.state.setup_anim_gen),
                12.0,
                self.state.settings.motion,
            )
        } else {
            right_content.into_any_element()
        };

        let top_bar = self.render_content_titlebar(p, false, window, cx);

        div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .bg(p.paper)
            .child(left_panel)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(top_bar)
                    .when(!morphing, |wrap| {
                        wrap.child(
                            div()
                                .id("setup-body-scroll")
                                .flex_1()
                                .min_h_0()
                                .min_w_0()
                                .overflow_y_scroll()
                                .px_8()
                                .py_6()
                                .child(
                                    div()
                                        .w_full()
                                        .max_w(px(680.0))
                                        .flex()
                                        .flex_col()
                                        .gap_6()
                                        .child(animated_body),
                                ),
                        )
                        .child(self.render_setup_footer(p, &dm, step_idx, total, cx))
                    }),
            )
    }

    fn render_step_welcome(&mut self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let mode = self.state.settings.app_mode;
        let theme = self.state.settings.theme;
        let motion_mode = self.state.settings.motion;

        let mode_row = |id: &'static str,
                        ic: Icon,
                        target: AppMode,
                        title: &'static str,
                        desc: &'static str| {
            let active = mode == target;
            let bg = if active { p.sel } else { p.paper };
            let border = if active { p.ink } else { p.rule };
            let ic_col = if active { p.ink } else { p.ink2 };
            div()
                .id(id)
                .flex_1()
                .min_w(px(220.0))
                .p_4()
                .rounded(px(5.0))
                .border_1()
                .border_color(border)
                .bg(bg)
                .cursor_pointer()
                .hover(move |s| s.border_color(p.ink2))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.set_mode(target);
                    cx.notify();
                }))
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(icon(ic, 17.0, ic_col))
                                .child(
                                    div()
                                        .text_base()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(p.ink)
                                        .child(title),
                                ),
                        )
                        .child(state_badge(
                            if active { Fit::Ok } else { Fit::Off },
                            if active { "Selected" } else { "Choose" },
                            p,
                        )),
                )
                .child(div().text_xs().text_color(p.ink2).child(desc))
        };

        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(section_head_icon(
                        Some(Icon::Sparkles),
                        "How do you want to use Mistel?",
                        None,
                        p,
                    ))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .gap_3()
                            .child(mode_row(
                                "mode-player",
                                Icon::ModePlayer,
                                AppMode::Player,
                                "Play & Manage",
                                "3-step setup. Clean Library, Packs & Kits verification, and 1-click device sync.",
                            ))
                            .child(mode_row(
                                "mode-studio",
                                Icon::ModeStudio,
                                AppMode::Studio,
                                "Build & Mod (Studio)",
                                "4-step setup. Recompilation workbench, Cheat Editor, Tools, Device Lab, and signing.",
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(section_head_icon(
                        Some(if p.is_dark { Icon::ThemeDark } else { Icon::ThemeLight }),
                        "Choose your look",
                        None,
                        p,
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.ink2)
                            .child("Mistel Paper (#FFFFFF + mistletoe green) for daylight, Deep Olive (#141710) for dark mode."),
                    )
                    .child(icon_segment(
                        "setup-theme-seg",
                        &[
                            (ThemeMode::Light, "Light", Some(Icon::ThemeLight)),
                            (ThemeMode::Dark, "Dark", Some(Icon::ThemeDark)),
                            (ThemeMode::System, "System", Some(Icon::ThemeSystem)),
                        ],
                        theme,
                        p,
                        motion_mode,
                        cx.listener_val(|this, val: ThemeMode, _, cx| {
                            this.state.set_theme(val);
                            cx.notify();
                        }),
                    )),
            )
    }

    fn render_step_workspace(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let mono = self.state.fonts.mono.clone();
        let ws = self
            .state
            .settings
            .workspace_root
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "Not chosen yet (using default Mistel data folder)".to_string());

        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_5()
            .child(section_head_icon(
                Some(Icon::Folder),
                "Workspace & local boundaries",
                None,
                p,
            ))
            .child(
                rule_box(p)
                    .child(row_line_icon(
                        Some(Icon::Folder),
                        "Workspace root folder",
                        ws,
                        btn_icon(
                            "pick-workspace-btn",
                            Some(Icon::Folder),
                            "Choose folder",
                            BtnVariant::Secondary,
                            None,
                            false,
                            p,
                            dm,
                            &mono,
                            cx.listener(|this, _, _, cx| {
                                this.spawn_pick_folder(
                                    "Choose Mistel workspace folder",
                                    cx,
                                    |app, folder, _cx| {
                                        app.state.set_workspace_root(folder);
                                    },
                                );
                            }),
                        )
                        .into_any_element(),
                        p,
                        dm,
                    ))
                    .child(row_line_icon(
                        Some(Icon::Library),
                        "Cheat & pack folders",
                        format!("{} configured", self.state.settings.folders.len()),
                        btn_icon(
                            "setup-add-folder",
                            Some(Icon::Plus),
                            "Add folder",
                            BtnVariant::Secondary,
                            None,
                            false,
                            p,
                            dm,
                            &mono,
                            cx.listener(|this, _, _, cx| {
                                this.spawn_pick_folder(
                                    "Add cheats or packs folder",
                                    cx,
                                    |app, folder, _cx| {
                                        if !app.state.settings.folders.contains(&folder) {
                                            app.state.settings.folders.push(folder);
                                            app.state.persist_settings();
                                        }
                                    },
                                );
                            }),
                        )
                        .into_any_element(),
                        p,
                        dm,
                    ))
                    .child(row_line_icon(
                        Some(Icon::Shield),
                        "Game dump folders",
                        format!("{} configured (local only)", self.state.settings.dump_folders.len()),
                        btn_icon(
                            "setup-add-dump",
                            Some(Icon::Plus),
                            "Add dump folder",
                            BtnVariant::Secondary,
                            None,
                            false,
                            p,
                            dm,
                            &mono,
                            cx.listener(|this, _, _, cx| {
                                this.spawn_pick_folder(
                                    "Add game dumps folder",
                                    cx,
                                    |app, folder, _cx| {
                                        if !app.state.settings.dump_folders.contains(&folder) {
                                            app.state.settings.dump_folders.push(folder);
                                            app.state.persist_settings();
                                        }
                                    },
                                );
                            }),
                        )
                        .into_any_element(),
                        p,
                        dm,
                    )),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        rule_box(p)
                            .flex_1()
                            .min_w(px(220.0))
                            .p_3p5()
                            .gap_2()
                            .child(state_badge(Fit::Warn, "Private on this PC only", p))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.ink2)
                                    .child("Game dumps, ROMs, keys, and shader caches never leave your machine or enter exports."),
                            ),
                    )
                    .child(
                        rule_box(p)
                            .flex_1()
                            .min_w(px(220.0))
                            .p_3p5()
                            .gap_2()
                            .child(state_badge(Fit::Ok, "Shareable work", p))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.ink2)
                                    .child("Projects, .pnk game kits, .mnmf content mods, and .mncf cheats stay clean for releases."),
                            ),
                    ),
            )
    }

    fn render_step_engines(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let mono = self.state.fonts.mono.clone();
        let active_id = self
            .state
            .active_engine()
            .map(|e| e.id.clone())
            .unwrap_or_else(|| "peanuts".to_string());
        let needs_keys = self
            .state
            .engines
            .iter()
            .find(|e| e.id == active_id)
            .is_some_and(|e| e.requires_keys);

        let mut list = rule_box(p);
        for (idx, eng) in self.state.engines.clone().into_iter().enumerate() {
            let selected = eng.id == active_id;
            let preview = eng.support == EngineSupport::Preview;
            let eng_id_select = eng.id.clone();
            let eng_id_link = eng.id.clone();
            let eng_ic = engine_icon(&eng.id);
            let badge = if preview {
                state_badge(Fit::Off, "Coming soon", p)
            } else if eng.connected {
                state_badge(Fit::Ok, "Connected", p)
            } else {
                state_badge(Fit::Warn, "Not linked", p)
            };

            let sub = format!(
                "{} -> {} | Output: {} | {}",
                eng.source_platform,
                eng.target_platform,
                eng.artifact_format,
                eng.local_path
                    .as_deref()
                    .unwrap_or("Optional: link local checkout or configure later")
            );

            let right = div()
                .flex()
                .items_center()
                .gap_2()
                .child(badge)
                .when(!preview, |d| {
                    d.child(btn_icon(
                        ("eng-select", idx),
                        if selected { Some(Icon::Check) } else { None },
                        if selected { "Active" } else { "Use" },
                        if selected {
                            BtnVariant::Primary
                        } else {
                            BtnVariant::Secondary
                        },
                        None,
                        false,
                        p,
                        dm,
                        &mono,
                        cx.listener(move |this, _, _, cx| {
                            this.state.select_engine(&eng_id_select);
                            cx.notify();
                        }),
                    ))
                    .child(btn_icon(
                        ("eng-link", idx),
                        Some(Icon::Link),
                        "Link",
                        BtnVariant::Ghost,
                        None,
                        false,
                        p,
                        dm,
                        &mono,
                        cx.listener(move |this, _, _, cx| {
                            let eng_id = eng_id_link.clone();
                            this.spawn_pick_folder(
                                "Locate local engine folder",
                                cx,
                                move |app, folder, _cx| {
                                    app.state.link_engine_folder(&eng_id, folder);
                                },
                            );
                        }),
                    ))
                })
                .into_any_element();

            list = list.child(
                div()
                    .opacity(if preview { 0.48 } else { 1.0 })
                    .child(row_line_icon(Some(eng_ic), eng.name, sub, right, p, dm)),
            );
        }

        let tc = &self.state.toolchain;
        let installing = self.state.settings_ui.toolchain_installing;
        let tc_sub = if installing {
            self.state
                .settings_ui
                .toolchain_stage
                .clone()
                .unwrap_or_else(|| "Installing toolchain...".to_string())
        } else if tc.env_installed {
            "Isolated Python, Git, CMake, and compiler detected.".to_string()
        } else {
            "One-click isolated micromamba + Python + CMake toolchain.".to_string()
        };

        let tc_action = if installing {
            btn_icon(
                "setup-tc-cancel",
                Some(Icon::Stop),
                "Cancel",
                BtnVariant::Danger,
                None,
                false,
                p,
                dm,
                &mono,
                cx.listener(|this, _, _, cx| {
                    this.state.toolchain_ctrl.request_cancel();
                    cx.notify();
                }),
            )
            .into_any_element()
        } else {
            btn_icon(
                "setup-tc-install",
                Some(if tc.env_installed {
                    Icon::Refresh
                } else {
                    Icon::Tools
                }),
                if tc.env_installed {
                    "Verify / Repair"
                } else {
                    "Install toolchain"
                },
                BtnVariant::Secondary,
                None,
                false,
                p,
                dm,
                &mono,
                cx.listener(|this, _, _, cx| {
                    this.trigger_toolchain_install(cx);
                }),
            )
            .into_any_element()
        };

        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_4()
            .child(section_head_icon(
                Some(Icon::Engine),
                "Target engines & build tools",
                None,
                p,
            ))
            .child(list)
            .child(
                rule_box(p)
                    .child(row_line_icon(
                        Some(Icon::Tools),
                        "Managed build toolchain",
                        tc_sub,
                        tc_action,
                        p,
                        dm,
                    ))
                    .when(needs_keys, |box_el| {
                        box_el.child(row_line_icon(
                            Some(Icon::Key),
                            "Switch prod.keys (only for encrypted Switch ingest)",
                            if tc.keys_configured {
                                "Configured locally. Never uploaded or exported."
                            } else {
                                "Optional during setup; pick your local prod.keys file."
                            },
                            btn_icon(
                                "setup-pick-keys",
                                Some(Icon::Key),
                                if tc.keys_configured {
                                    "Change"
                                } else {
                                    "Select"
                                },
                                BtnVariant::Secondary,
                                None,
                                false,
                                p,
                                dm,
                                &mono,
                                cx.listener(|this, _, _, cx| {
                                    this.spawn_pick_file(
                                        "Select Switch prod.keys",
                                        "Keys",
                                        &["keys"],
                                        cx,
                                        |app, file, _cx| {
                                            if let Ok(mut env) =
                                                mistel_core::recomp::load_recomp_env(
                                                    &app.state.paths.config_dir,
                                                )
                                            {
                                                env.prod_keys = Some(file.display().to_string());
                                                let _ = mistel_core::recomp::save_recomp_env(
                                                    &app.state.paths.config_dir,
                                                    &env,
                                                );
                                                app.state.refresh_environment();
                                                app.state
                                                    .set_toast(Fit::Ok, "Saved prod.keys path.");
                                            }
                                        },
                                    );
                                }),
                            )
                            .into_any_element(),
                            p,
                            dm,
                        ))
                    }),
            )
    }

    fn render_step_ready(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let mono = self.state.fonts.mono.clone();
        let mode_label = match self.state.settings.app_mode {
            AppMode::Player => "Player (Play & Manage)",
            AppMode::Studio => "Studio (Build & Mod)",
        };
        let ws_ok = self.state.settings.workspace_root.is_some();
        let adb_ok = self.state.adb_path.is_some();
        let kc_ok = self.state.keychain.ok;
        let strip = vec![
            Fit::Ok,
            if ws_ok { Fit::Ok } else { Fit::Warn },
            if adb_ok { Fit::Ok } else { Fit::Off },
            if kc_ok { Fit::Ok } else { Fit::Warn },
        ];

        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_5()
            .child(section_head_icon(
                Some(Icon::Check),
                "Machine readiness",
                None,
                p,
            ))
            .child(
                rule_box(p)
                    .child(row_line_icon(
                        Some(match self.state.settings.app_mode {
                            AppMode::Player => Icon::ModePlayer,
                            AppMode::Studio => Icon::ModeStudio,
                        }),
                        "Starting mode",
                        mode_label,
                        fit_strip(&strip, p).into_any_element(),
                        p,
                        dm,
                    ))
                    .child(row_line_icon(
                        Some(Icon::Devices),
                        "Android Debug Bridge (ADB)",
                        self.state.adb_path.as_deref().unwrap_or(
                            "Not detected yet - install isolated Google platform-tools or skip",
                        ),
                        if adb_ok {
                            state_badge(Fit::Ok, "Detected", p).into_any_element()
                        } else {
                            btn_icon(
                                "setup-install-adb",
                                Some(Icon::Devices),
                                if self.state.devices_ui.installing_adb {
                                    "Installing..."
                                } else {
                                    "Install ADB"
                                },
                                BtnVariant::Secondary,
                                None,
                                self.state.devices_ui.installing_adb,
                                p,
                                dm,
                                &mono,
                                cx.listener(|this, _, _, cx| {
                                    this.trigger_adb_install(cx);
                                }),
                            )
                            .into_any_element()
                        },
                        p,
                        dm,
                    ))
                    .child(row_line_icon(
                        Some(Icon::Key),
                        "OS keychain",
                        self.state
                            .keychain
                            .message
                            .as_deref()
                            .unwrap_or("Ready for local signing keys"),
                        state_badge(
                            if kc_ok { Fit::Ok } else { Fit::Warn },
                            if kc_ok { "Ready" } else { "Unavailable" },
                            p,
                        )
                        .into_any_element(),
                        p,
                        dm,
                    )),
            )
            .child(div().flex().gap_2().child(btn_icon(
                "setup-recheck",
                Some(Icon::Refresh),
                "Re-check environment",
                BtnVariant::Secondary,
                None,
                false,
                p,
                dm,
                &mono,
                cx.listener(|this, _, _, cx| {
                    this.state.refresh_environment();
                    cx.notify();
                }),
            )))
    }

    fn render_setup_footer(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        step_idx: usize,
        total: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let mono = self.state.fonts.mono.clone();
        let is_first = step_idx == 0;
        let is_last = step_idx + 1 >= total;

        div()
            .w_full()
            .flex_none()
            .px_8()
            .py_4()
            .border_t_1()
            .border_color(p.rule)
            .bg(p.paper)
            .flex()
            .items_center()
            .justify_between()
            .child(div().flex().gap_2().when(!is_first, |d| {
                d.child(btn_icon(
                    "setup-back",
                    Some(Icon::ArrowLeft),
                    "Back",
                    BtnVariant::Secondary,
                    None,
                    false,
                    p,
                    dm,
                    &mono,
                    cx.listener(move |this, _, _, cx| {
                        this.state.set_setup_step(step_idx.saturating_sub(1));
                        cx.notify();
                    }),
                ))
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .when(!is_last, |d| {
                        d.child(btn_icon(
                            "setup-skip",
                            None,
                            "Skip setup",
                            BtnVariant::Ghost,
                            None,
                            false,
                            p,
                            dm,
                            &mono,
                            cx.listener(|this, _, _, cx| {
                                this.state.finish_setup();
                                cx.notify();
                            }),
                        ))
                    })
                    .child(btn_icon(
                        "setup-next",
                        Some(if is_last {
                            Icon::Check
                        } else {
                            Icon::ArrowRight
                        }),
                        if is_last { "Open Mistel" } else { "Continue" },
                        BtnVariant::Primary,
                        if is_last { Some("Enter") } else { None },
                        false,
                        p,
                        dm,
                        &mono,
                        cx.listener(move |this, _, _, cx| {
                            if is_last {
                                this.state.finish_setup();
                            } else {
                                this.state.set_setup_step(step_idx + 1);
                            }
                            cx.notify();
                        }),
                    )),
            )
    }
}

/// Helper trait on `Context<MistelApp>` for passing selected values cleanly from `segment`.
pub trait SegmentExt<T> {
    fn listener_val(
        &self,
        f: impl Fn(&mut MistelApp, T, &mut Window, &mut Context<MistelApp>) + 'static,
    ) -> impl Fn(T, &mut Window, &mut gpui::App) + Clone + 'static;
}

impl<T: 'static> SegmentExt<T> for Context<'_, MistelApp> {
    fn listener_val(
        &self,
        f: impl Fn(&mut MistelApp, T, &mut Window, &mut Context<MistelApp>) + 'static,
    ) -> impl Fn(T, &mut Window, &mut gpui::App) + Clone + 'static {
        let entity = self.entity().downgrade();
        let cb = std::rc::Rc::new(f);
        move |val: T, window: &mut Window, cx: &mut gpui::App| {
            let cb = cb.clone();
            let _ = entity.update(cx, |this, cx| cb(this, val, window, cx));
        }
    }
}
