//! Global 40/60 first-run setup UI: 40% mistletoe green rail on the left, 60% paper/charcoal
//! decision surface on the right, with ease-out transitions and live theme preview.

use std::time::Duration;

use gpui::{
    div, ease_out_quint, prelude::*, px, svg, Animation, AnimationExt as _, Context, Div, Window,
};
use mistel_runtime::engines::EngineSupport;
use mistel_runtime::settings::{AppMode, DarkLeafStyle, ThemeMode};

use crate::app::MistelApp;
use crate::assets::{LOGO_DARK_SVG, LOGO_LIGHT_SVG};
use crate::components::{
    btn, fit_strip, kv_row, row_line, rule_box, section_head, segment, state_badge, BtnVariant, Fit,
};
use crate::state::SetupStep;
use crate::theme::{anim_duration_ms, DensityMetrics, Palette};

impl MistelApp {
    pub fn render_setup(
        &mut self,
        p: &Palette,
        morph_t: Option<f32>,
        win_width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let dm = self.density();
        let steps = self.state.active_setup_steps();
        let current = self.state.current_setup_step();
        let total = steps.len();
        let step_idx = self.state.setup_step_idx;

        let base_w = (win_width * 0.40).clamp(320.0, 540.0);
        let left_width = match morph_t {
            Some(t) => px(base_w + (216.0 - base_w) * t),
            None => px(base_w),
        };
        let morphing = morph_t.is_some();
        let logo_bytes = if p.deep_olive_leaf {
            LOGO_DARK_SVG
        } else {
            LOGO_LIGHT_SVG
        };
        let logo_size = match morph_t {
            Some(t) => px(56.0 + (22.0 - 56.0) * t),
            None => px(56.0),
        };

        let mut rail = div().flex().flex_col().gap_1p5();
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
            let dot_bg = if is_active {
                p.leaf_accent
            } else if is_done {
                p.leaf_ink
            } else {
                p.leaf_muted_ink
            };

            let mut row = div()
                .id(("setup-rail", idx))
                .px_3()
                .py_2()
                .rounded(px(5.0))
                .bg(item_bg)
                .text_color(item_fg)
                .flex()
                .items_center()
                .gap_3()
                .cursor_pointer()
                .hover(move |s| if is_active { s } else { s.bg(p.leaf_hover) })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.set_setup_step(idx);
                    cx.notify();
                }))
                .child(div().size(px(8.0)).rounded(px(2.0)).bg(dot_bg))
                .child(
                    div()
                        .text_sm()
                        .font_weight(if is_active {
                            gpui::FontWeight::BOLD
                        } else {
                            gpui::FontWeight::MEDIUM
                        })
                        .child(format!("{}. {}", idx + 1, step.rail_label())),
                );
            if is_done {
                row = row.child(div().ml_auto().text_xs().child("Done"));
            }
            rail = rail.child(row);
        }

        let left_panel = div()
            .w(left_width)
            .h_full()
            .flex_none()
            .bg(p.leaf)
            .border_r_1()
            .border_color(p.rule)
            .p(px(28.0))
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(svg().size(logo_size).data(logo_bytes))
                            .when(morphing, |d| {
                                d.child(
                                    div()
                                        .text_lg()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(p.leaf_ink)
                                        .child("Mistel"),
                                )
                            }),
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
                                        .text_2xl()
                                        .line_height(px(30.0))
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(p.leaf_ink)
                                        .child(current.headline()),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .line_height(px(20.0))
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
                        .pt_4()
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
            SetupStep::Welcome => self.render_step_welcome(p, &dm, cx),
            SetupStep::Workspace => self.render_step_workspace(p, &dm, cx),
            SetupStep::Engines => self.render_step_engines(p, &dm, cx),
            SetupStep::Ready => self.render_step_ready(p, &dm, cx),
        };

        let dur_ms = anim_duration_ms(self.state.settings.motion);
        let animated_body = if dur_ms > 0 && !morphing {
            right_content
                .id(("setup-step-anim", self.state.setup_anim_gen))
                .with_animation(
                    ("setup-step-slide", self.state.setup_anim_gen),
                    Animation::new(Duration::from_millis(dur_ms)).with_easing(ease_out_quint()),
                    |el, delta| {
                        let offset = px(18.0 * (1.0 - delta));
                        el.opacity(0.2 + 0.8 * delta).ml(offset)
                    },
                )
                .into_any_element()
        } else {
            right_content.into_any_element()
        };

        div()
            .size_full()
            .flex()
            .bg(p.paper)
            .child(left_panel)
            .when(!morphing, |wrap| {
                wrap.child(
                    div()
                        .flex_1()
                        .h_full()
                        .p(px(36.0))
                        .flex()
                        .flex_col()
                        .justify_between()
                        .child(
                            div()
                                .flex_1()
                                .max_w(px(660.0))
                                .flex()
                                .flex_col()
                                .gap_6()
                                .child(animated_body),
                        )
                        .child(self.render_setup_footer(p, &dm, step_idx, total, cx)),
                )
            })
    }

    fn render_step_welcome(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let mode = self.state.settings.app_mode;
        let theme = self.state.settings.theme;
        let leaf_style = self.state.settings.dark_leaf_style;

        let mode_card =
            |id: &'static str, target: AppMode, title: &'static str, desc: &'static str| {
                let active = mode == target;
                let bg = if active { p.sel } else { p.paper };
                let border = if active { p.ink } else { p.rule };
                div()
                    .id(id)
                    .flex_1()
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
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.ink)
                                    .child(title),
                            )
                            .child(state_badge(
                                if active { Fit::Ok } else { Fit::Off },
                                if active { "Selected" } else { "Choose" },
                                p,
                            )),
                    )
                    .child(div().text_xs().text_color(p.ink2).child(desc))
            };

        let wrap = div()
            .flex()
            .flex_col()
            .gap_6()
            .child(section_head(
                "How do you want to use Mistel?",
                Some("Player keeps things calm and focused on games and packs. Studio opens the full recompilation workbench."),
                p,
            ))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(mode_card(
                        "mode-player",
                        AppMode::Player,
                        "Play & Manage",
                        "3-step setup. Clean Library, Packs & Kits verification, and 1-click device sync.",
                    ))
                    .child(mode_card(
                        "mode-studio",
                        AppMode::Studio,
                        "Build & Mod (Studio)",
                        "4-step setup. Universal Recomp Workbench, profile & patch editing, Device Lab, and signing.",
                    )),
            )
            .child(section_head(
                "Choose your look",
                Some("Preview Light (Paper) or Dark (Olive-Charcoal) live right here."),
                p,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .flex_wrap()
                    .child(segment(
                        "setup-theme-seg",
                        &[
                            (ThemeMode::Light, "Light (Paper)"),
                            (ThemeMode::Dark, "Dark (Olive-Charcoal)"),
                            (ThemeMode::System, "System"),
                        ],
                        theme,
                        p,
                        cx.listener_val(|this, val: ThemeMode, _, cx| {
                            this.state.set_theme(val);
                            cx.notify();
                        }),
                    ))
                    .when(p.is_dark, |d| {
                        d.child(segment(
                            "setup-leaf-seg",
                            &[
                                (DarkLeafStyle::MutedLeaf, "Muted Leaf"),
                                (DarkLeafStyle::DeepOlive, "Deep Olive"),
                            ],
                            leaf_style,
                            p,
                            cx.listener_val(|this, val: DarkLeafStyle, _, cx| {
                                this.state.set_dark_leaf_style(val);
                                cx.notify();
                            }),
                        ))
                    }),
            );

        let _ = dm;
        wrap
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
            .flex()
            .flex_col()
            .gap_5()
            .child(section_head(
                "Workspace & local boundaries",
                Some("Mistel keeps console dumps and private keys strictly on your PC, separate from shareable project files."),
                p,
            ))
            .child(
                rule_box(p).child(row_line(
                    "Workspace folder",
                    ws,
                    btn(
                        "pick-workspace-btn",
                        "Choose folder",
                        BtnVariant::Secondary,
                        None,
                        false,
                        p,
                        dm,
                        &mono,
                        cx.listener(|this, _, _, cx| {
                            if let Some(folder) = rfd::FileDialog::new()
                                .set_title("Choose Mistel workspace folder")
                                .pick_folder()
                            {
                                this.state.set_workspace_root(folder);
                                cx.notify();
                            }
                        }),
                    )
                    .into_any_element(),
                    p,
                    dm,
                )),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(
                        rule_box(p)
                            .flex_1()
                            .p_3p5()
                            .gap_2()
                            .child(state_badge(Fit::Warn, "Private on this PC only", p))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.ink2)
                                    .child("Game dumps, ROM containers, keys, shader caches, and local lab logs never leave your machine or enter exports."),
                            ),
                    )
                    .child(
                        rule_box(p)
                            .flex_1()
                            .p_3p5()
                            .gap_2()
                            .child(state_badge(Fit::Ok, "Shareable work", p))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.ink2)
                                    .child("Projects, .pnk game kits, .mnmf content mods, and .mncf cheats stay clean and safe for Git or releases."),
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
            let eng_id_select = eng.id.clone();
            let eng_id_link = eng.id.clone();
            let eng_name = eng.name.clone();
            let badge = if eng.connected {
                state_badge(Fit::Ok, "Connected", p)
            } else if eng.support == EngineSupport::Preview {
                state_badge(Fit::Off, "Preview adapter", p)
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
                    .unwrap_or("Optional: link local folder or configure later")
            );

            let right = div()
                .flex()
                .items_center()
                .gap_2()
                .child(badge)
                .child(btn(
                    ("eng-select", idx),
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
                .child(btn(
                    ("eng-link", idx),
                    "Link folder",
                    BtnVariant::Ghost,
                    None,
                    false,
                    p,
                    dm,
                    &mono,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(folder) = rfd::FileDialog::new()
                            .set_title(format!("Locate local {eng_name} folder"))
                            .pick_folder()
                        {
                            this.state.link_engine_folder(&eng_id_link, folder);
                            cx.notify();
                        }
                    }),
                ))
                .into_any_element();

            list = list.child(row_line(eng.name, sub, right, p, dm));
        }

        let tc = &self.state.toolchain;
        let tc_fit = if tc.ready {
            Fit::Ok
        } else if tc.env_installed {
            Fit::Warn
        } else {
            Fit::Off
        };

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(section_head(
                "Target engines & build tools",
                Some("Choose a recompilation engine or skip and work with universal cheats and local projects right away."),
                p,
            ))
            .child(list)
            .child(
                rule_box(p)
                    .child(row_line(
                        "Managed build toolchain",
                        if tc.env_installed {
                            "Isolated Python, Git, CMake, and compiler detected."
                        } else {
                            "Optional: can be installed from Settings -> Engines & Toolchain."
                        },
                        state_badge(
                            tc_fit,
                            if tc.ready {
                                "Ready"
                            } else if tc.env_installed {
                                "Tools ready"
                            } else {
                                "Optional"
                            },
                            p,
                        )
                        .into_any_element(),
                        p,
                        dm,
                    ))
                    .when(needs_keys, |box_el| {
                        box_el.child(row_line(
                            "Switch prod.keys (only needed for Switch ingest)",
                            if tc.keys_configured {
                                "Configured locally. Never uploaded or exported."
                            } else {
                                "Optional during setup; needed only when reading .nsp/.xci files."
                            },
                            state_badge(
                                if tc.keys_configured { Fit::Ok } else { Fit::Off },
                                if tc.keys_configured { "Configured" } else { "Not set" },
                                p,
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
            .flex()
            .flex_col()
            .gap_5()
            .child(section_head(
                "Everything checked on this PC",
                Some("You can open Mistel now and change any of these settings later."),
                p,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(fit_strip(&strip, p))
                    .child(div().text_xs().text_color(p.ink2).child("Setup summary")),
            )
            .child(
                rule_box(p)
                    .child(kv_row("Mode", mode_label, false, p, &mono))
                    .child(kv_row(
                        "Workspace",
                        self.state
                            .settings
                            .workspace_root
                            .as_ref()
                            .map(|path| path.display().to_string())
                            .unwrap_or_else(|| "Default Mistel data folder".to_string()),
                        true,
                        p,
                        &mono,
                    ))
                    .child(kv_row(
                        "ADB device bridge",
                        self.state
                            .adb_path
                            .clone()
                            .unwrap_or_else(|| "Not detected (optional)".to_string()),
                        true,
                        p,
                        &mono,
                    ))
                    .child(kv_row(
                        "OS keychain",
                        if kc_ok {
                            format!("Ready ({} keys)", self.state.key_count)
                        } else {
                            "Unavailable right now".to_string()
                        },
                        false,
                        p,
                        &mono,
                    )),
            )
            .child(div().flex().gap_2().child(btn(
                "setup-recheck",
                "Refresh checks",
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
            .max_w(px(660.0))
            .pt_4()
            .border_t_1()
            .border_color(p.rule)
            .flex()
            .items_center()
            .justify_between()
            .child(div().flex().gap_2().when(!is_first, |d| {
                d.child(btn(
                    "setup-back",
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
                        d.child(btn(
                            "setup-skip",
                            "Skip setup",
                            BtnVariant::Ghost,
                            None,
                            false,
                            p,
                            dm,
                            &mono,
                            cx.listener(|this, _, window, cx| {
                                this.state.finish_setup();
                                window.request_animation_frame();
                                cx.notify();
                            }),
                        ))
                    })
                    .child(btn(
                        "setup-next",
                        if is_last { "Open Mistel" } else { "Continue" },
                        BtnVariant::Primary,
                        if is_last { Some("Enter") } else { None },
                        false,
                        p,
                        dm,
                        &mono,
                        cx.listener(move |this, _, window, cx| {
                            if is_last {
                                this.state.finish_setup();
                                window.request_animation_frame();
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
