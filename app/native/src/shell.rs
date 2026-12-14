//! Main Mistel shell: 216px mistletoe sidebar with custom icons and live Player/Studio switch,
//! Projects/Library hubs, 7-section Settings (Appearance, Engines, Updates, About/Credits),
//! Ctrl+K Command Palette, and Status Bar.

use std::time::Duration;

use gpui::{
    div, ease_out_quint, prelude::*, px, Animation, AnimationExt as _, ClipboardItem, Context, Div,
    Stateful, Window,
};
use mistel_core::targets::TargetRegistry;
use mistel_runtime::credits::{
    format_system_info, CONTRIBUTORS, LICENSE_SUMMARY, SOURCE_URL, THIRD_PARTY_NOTICES,
};
use mistel_runtime::engines::EngineSupport;
use mistel_runtime::settings::{
    AppMode, Density, MotionMode, ThemeMode, UpdateChannel, UpdateSchedule,
};

use crate::app::MistelApp;
use crate::components::{
    btn_icon, fit_strip, icon_segment, kv_row, row_line_icon, rule_box, section_head_icon, segment,
    state_badge, BtnVariant, Fit,
};
use crate::icons::{icon, Icon};
use crate::setup::SegmentExt;
use crate::state::{filter_palette_actions, ScreenId, SettingsSection};
use crate::theme::{anim_duration_ms, DensityMetrics, Palette};

fn screen_icon(screen: ScreenId) -> Icon {
    match screen {
        ScreenId::Projects => Icon::Projects,
        ScreenId::Library => Icon::Library,
        ScreenId::Packs => Icon::Packs,
        ScreenId::Devices => Icon::Devices,
        ScreenId::Tools => Icon::Tools,
        ScreenId::Settings => Icon::Settings,
    }
}

fn settings_icon(sec: SettingsSection) -> Icon {
    match sec {
        SettingsSection::Workspace => Icon::Folder,
        SettingsSection::Engines => Icon::Engine,
        SettingsSection::Devices => Icon::Devices,
        SettingsSection::Signing => Icon::Key,
        SettingsSection::Appearance => Icon::ThemeDark,
        SettingsSection::Updates => Icon::Update,
        SettingsSection::About => Icon::Info,
    }
}

impl MistelApp {
    pub fn render_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette(window);
        let dm = self.density();

        let sidebar = self.render_sidebar(&p, cx);
        let content = self.render_active_screen(&p, &dm, cx);

        let dur_ms = anim_duration_ms(self.state.settings.motion);
        let animated_content = if dur_ms > 0 {
            content
                .id(("shell-view", self.state.screen_anim_gen))
                .with_animation(
                    ("shell-fade", self.state.screen_anim_gen),
                    Animation::new(Duration::from_millis(dur_ms)).with_easing(ease_out_quint()),
                    |el, delta| el.opacity(0.35 + 0.65 * delta).mt(px(6.0 * (1.0 - delta))),
                )
                .into_any_element()
        } else {
            content.into_any_element()
        };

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
                    .flex()
                    .flex_col()
                    .bg(p.paper)
                    .child(animated_content),
            )
    }

    fn render_sidebar(&mut self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let mode = self.state.settings.app_mode;
        let items = ScreenId::for_mode(mode);
        let active = self.state.screen;

        let mut nav_list = div().flex().flex_col().gap_1();
        for &screen in items {
            nav_list = nav_list.child(self.sidebar_item(screen, active == screen, p, cx));
        }

        let mode_pill = |idx: usize, target: AppMode, ic: Icon, label: &'static str| {
            let on = mode == target;
            let bg = if on {
                p.paper
            } else {
                gpui::transparent_black()
            };
            let fg = if on { p.ink } else { p.leaf_ink };
            div()
                .id(("sb-mode", idx))
                .flex_1()
                .h(px(26.0))
                .rounded(px(4.0))
                .bg(bg)
                .text_color(fg)
                .text_xs()
                .font_weight(if on {
                    gpui::FontWeight::BOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .flex()
                .items_center()
                .justify_center()
                .gap_1p5()
                .cursor_pointer()
                .hover(move |s| if on { s } else { s.bg(p.leaf_hover) })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.set_mode(target);
                    cx.notify();
                }))
                .child(icon(ic, 13.0, fg))
                .child(label)
        };

        div()
            .w(px(216.0))
            .h_full()
            .min_h_0()
            .flex_none()
            .bg(p.leaf)
            .border_r_1()
            .border_color(p.rule)
            .pl(px(10.0))
            .pb(px(12.0))
            .pt(px(10.0))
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
                            .mr(px(10.0))
                            .p(px(3.0))
                            .rounded(px(5.0))
                            .bg(p.leaf_hover)
                            .flex()
                            .gap_1()
                            .child(mode_pill(0, AppMode::Player, Icon::ModePlayer, "Player"))
                            .child(mode_pill(1, AppMode::Studio, Icon::ModeStudio, "Studio")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .px_2()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(p.leaf_muted_ink)
                                    .child(match mode {
                                        AppMode::Player => "Your games",
                                        AppMode::Studio => "Workbench",
                                    }),
                            )
                            .child(nav_list),
                    ),
            )
            .child(div().flex().flex_col().gap_1().child(self.sidebar_item(
                ScreenId::Settings,
                active == ScreenId::Settings,
                p,
                cx,
            )))
    }

    fn sidebar_item(
        &self,
        screen: ScreenId,
        active: bool,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let bg = if active {
            p.paper
        } else {
            gpui::transparent_black()
        };
        let fg = if active { p.ink } else { p.leaf_ink };
        let ic_col = if active { p.ink } else { p.leaf_accent };
        let marker = if active {
            p.leaf_accent
        } else {
            gpui::transparent_black()
        };

        let mut row = div()
            .id(("sb-nav", screen as usize))
            .h(px(34.0))
            .px_2()
            .flex()
            .items_center()
            .gap_2p5()
            .bg(bg)
            .text_color(fg)
            .text_sm()
            .font_weight(if active {
                gpui::FontWeight::BOLD
            } else {
                gpui::FontWeight::MEDIUM
            })
            .cursor_pointer()
            .hover(move |s| if active { s } else { s.bg(p.leaf_hover) })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state.go_screen(screen);
                cx.notify();
            }))
            .child(div().w(px(3.0)).h(px(14.0)).rounded(px(2.0)).bg(marker))
            .child(icon(screen_icon(screen), 16.0, ic_col))
            .child(screen.label());

        if active {
            row = row.rounded_tl(px(5.0)).rounded_bl(px(5.0));
        } else {
            row = row.mr(px(10.0)).rounded(px(5.0));
        }
        row
    }

    fn page_header(
        &self,
        lead_icon: Icon,
        title: &'static str,
        subtitle: &str,
        right: Option<gpui::AnyElement>,
        p: &Palette,
        dm: &DensityMetrics,
    ) -> Div {
        div()
            .w_full()
            .min_w_0()
            .px(dm.pad_x)
            .py(dm.pad_y)
            .border_b_1()
            .border_color(p.rule)
            .flex()
            .flex_wrap()
            .items_end()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .child(icon(lead_icon, 22.0, p.ink))
                            .child(
                                div()
                                    .text_2xl()
                                    .line_height(px(28.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.ink)
                                    .child(title),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.ink2)
                            .child(subtitle.to_string()),
                    ),
            )
            .when_some(right, |d, el| d.child(el))
    }

    fn render_active_screen(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        match self.state.screen {
            ScreenId::Projects => self.render_projects_screen(p, dm, cx),
            ScreenId::Library => self.render_library_screen(p, dm, cx),
            ScreenId::Packs => self.render_packs_screen(p, dm, cx),
            ScreenId::Devices => self.render_devices_screen(p, dm, cx),
            ScreenId::Tools => self.render_tools_screen(p, dm, cx),
            ScreenId::Settings => self.render_settings_screen(p, dm, cx),
        }
    }

    fn render_projects_screen(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let mono = self.state.fonts.mono.clone();
        let right = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(btn_icon(
                "proj-setup-btn",
                Some(Icon::Sparkles),
                "Setup assistant",
                BtnVariant::Secondary,
                None,
                false,
                p,
                dm,
                &mono,
                cx.listener(|this, _, _, cx| {
                    this.state.reopen_setup();
                    cx.notify();
                }),
            ))
            .child(btn_icon(
                "proj-ws-btn",
                Some(Icon::Folder),
                "Open workspace folder",
                BtnVariant::Primary,
                None,
                false,
                p,
                dm,
                &mono,
                cx.listener(|this, _, _, cx| {
                    if let Some(folder) = rfd::FileDialog::new()
                        .set_title("Open game project or workspace")
                        .pick_folder()
                    {
                        this.state.set_workspace_root(folder);
                        cx.notify();
                    }
                }),
            ))
            .into_any_element();

        let phases = [
            (
                Icon::Folder,
                "1. Intake & Survey",
                "Probe .nsp/.xci/.z64/.xex containers, extract metadata, and inspect SDK modules.",
            ),
            (
                Icon::Engine,
                "2. Recomp & Profile",
                "Run build pipelines, configure runtime options, and edit ARM64/code patches.",
            ),
            (
                Icon::Sparkles,
                "3. Extend",
                "Layer BYML/text content recipes, display layouts, and portable .mncf cheats.",
            ),
            (
                Icon::Devices,
                "4. Device Lab",
                "Push safely to test builds with isolated saves, stream logs, and diagnose crashes.",
            ),
            (
                Icon::Shield,
                "5. Release & Port",
                "Verify archives, sign with Ed25519 keychain keys, and port cleanly to new game updates.",
            ),
        ];

        let mut phase_strip = div().w_full().min_w_0().flex().gap_2().flex_wrap();
        for (ic, title, desc) in phases {
            phase_strip = phase_strip.child(
                rule_box(p)
                    .flex_1()
                    .min_w(px(180.0))
                    .p_3()
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(icon(ic, 14.0, p.ink))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(p.ink)
                                    .child(title),
                            ),
                    )
                    .child(div().text_xs().text_color(p.ink2).child(desc)),
            );
        }

        let mut engines_box = rule_box(p);
        for (idx, eng) in self.state.engines.clone().into_iter().enumerate() {
            let eng_id = eng.id.clone();
            let badge = if eng.connected {
                state_badge(Fit::Ok, "Connected", p)
            } else if eng.support == EngineSupport::Preview {
                state_badge(Fit::Off, "Planned adapter", p)
            } else {
                state_badge(Fit::Warn, "Ready to link", p)
            };
            let right_row = div()
                .flex()
                .items_center()
                .gap_3()
                .child(badge)
                .child(btn_icon(
                    ("hub-eng", idx),
                    if eng.active { Some(Icon::Check) } else { None },
                    if eng.active { "Active" } else { "Select" },
                    if eng.active {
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
                        this.state.select_engine(&eng_id);
                        cx.notify();
                    }),
                ))
                .into_any_element();

            engines_box = engines_box.child(row_line_icon(
                Some(Icon::Engine),
                format!(
                    "{} ({} -> {})",
                    eng.name, eng.source_platform, eng.target_platform
                ),
                eng.summary,
                right_row,
                p,
                dm,
            ));
        }

        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(self.page_header(
                Icon::Projects,
                "Projects",
                "One project per game, guided from container intake to signed release and update porting.",
                Some(right),
                p,
                dm,
            ))
            .child(
                div()
                    .id("proj-scroll")
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scroll()
                    .p(dm.pad_x)
                    .flex()
                    .flex_col()
                    .gap_6()
                    .child(section_head_icon(
                        Some(Icon::ModeStudio),
                        "End-to-end recompilation lifecycle",
                        Some("Milestone 0 establishes the native shell and universal engine layer; Milestones 2 and 3 wire every project phase live."),
                        p,
                    ))
                    .child(phase_strip)
                    .child(section_head_icon(
                        Some(Icon::Engine),
                        "Registered target engines",
                        Some("Mistel keeps the workbench runtime-agnostic across console-to-Android and desktop recompilations."),
                        p,
                    ))
                    .child(engines_box),
            )
    }

    fn render_library_screen(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let mono = self.state.fonts.mono.clone();
        let folders = &self.state.settings.folders;
        let right = btn_icon(
            "lib-add-folder",
            Some(Icon::Folder),
            "Add cheat or kit folder",
            BtnVariant::Primary,
            None,
            false,
            p,
            dm,
            &mono,
            cx.listener(|this, _, _, cx| {
                if let Some(folder) = rfd::FileDialog::new()
                    .set_title("Add folder with .mncf, .mncp, or .pnk files")
                    .pick_folder()
                {
                    if !this.state.settings.folders.contains(&folder) {
                        this.state.settings.folders.push(folder);
                        this.state.persist_settings();
                    }
                    cx.notify();
                }
            }),
        )
        .into_any_element();

        let mut box_el = rule_box(p);
        if folders.is_empty() {
            box_el = box_el.child(row_line_icon(
                Some(Icon::Folder),
                "No library folders added yet",
                "Add a folder containing .mncf cheats, .mncp packs, or .pnk kits to index them by game and build.",
                state_badge(Fit::Off, "Empty", p).into_any_element(),
                p,
                dm,
            ));
        } else {
            for f in folders {
                box_el = box_el.child(row_line_icon(
                    Some(Icon::Folder),
                    f.display().to_string(),
                    if f.is_dir() {
                        "Folder accessible"
                    } else {
                        "Folder not found on disk"
                    },
                    state_badge(
                        if f.is_dir() { Fit::Ok } else { Fit::Warn },
                        if f.is_dir() { "Ready" } else { "Missing" },
                        p,
                    )
                    .into_any_element(),
                    p,
                    dm,
                ));
            }
        }

        let sample_strip = [Fit::Ok, Fit::Ok, Fit::Ok, Fit::Warn, Fit::Ok, Fit::Off];

        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(self.page_header(
                Icon::Library,
                "Library",
                "Calm player view of your games, version compatibility squares, and synced packs.",
                Some(right),
                p,
                dm,
            ))
            .child(
                div()
                    .id("lib-scroll")
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scroll()
                    .p(dm.pad_x)
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(
                        rule_box(p)
                            .p_4()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(p.ink)
                                            .child("Compatibility legend (one square = one cheat or patch)"),
                                    )
                                    .child(fit_strip(&sample_strip, p)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_5()
                                    .flex_wrap()
                                    .child(state_badge(Fit::Ok, "Fits current build", p))
                                    .child(state_badge(Fit::Warn, "Needs a port", p))
                                    .child(state_badge(Fit::Bad, "Expect mismatch", p))
                                    .child(state_badge(Fit::Off, "Not in this version", p)),
                            ),
                    )
                    .child(box_el),
            )
    }

    fn render_packs_screen(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        _cx: &mut Context<Self>,
    ) -> Div {
        let mono = self.state.fonts.mono.clone();
        let targets = TargetRegistry::with_defaults().list_targets();
        let mut box_el = rule_box(p);
        for t in targets {
            box_el = box_el.child(row_line_icon(
                Some(Icon::Packs),
                format!("{} (.{})", t.name, t.extension),
                t.description,
                div()
                    .font_family(mono.clone())
                    .text_xs()
                    .text_color(p.ink2)
                    .child(t.domain)
                    .into_any_element(),
                p,
                dm,
            ));
        }

        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(self.page_header(
                Icon::Packs,
                "Packs & Kits",
                "Inspect signed .pnk game kits, .mnmf content mods, and .mncp cheat packs.",
                None,
                p,
                dm,
            ))
            .child(
                div()
                    .id("packs-scroll")
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scroll()
                    .p(dm.pad_x)
                    .child(box_el),
            )
    }

    fn render_devices_screen(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let mono = self.state.fonts.mono.clone();
        let right = btn_icon(
            "dev-refresh",
            Some(Icon::Refresh),
            "Refresh ADB",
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
        )
        .into_any_element();

        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(self.page_header(
                Icon::Devices,
                "Devices",
                "Sync cheats and test kits over USB or wireless ADB with isolated save protection.",
                Some(right),
                p,
                dm,
            ))
            .child(
                div()
                    .id("dev-scroll")
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scroll()
                    .p(dm.pad_x)
                    .child(
                        rule_box(p)
                            .child(kv_row(
                                "ADB binary",
                                self.state.adb_path.clone().unwrap_or_else(|| {
                                    "Not found (install in Settings or PATH)".into()
                                }),
                                true,
                                p,
                                &mono,
                            ))
                            .child(kv_row(
                                "Configured output targets",
                                self.state.settings.targets.len().to_string(),
                                true,
                                p,
                                &mono,
                            )),
                    ),
            )
    }

    fn render_tools_screen(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        _cx: &mut Context<Self>,
    ) -> Div {
        let mono = self.state.fonts.mono.clone();
        let box_el = rule_box(p)
            .child(kv_row(
                "mistel-core",
                "Check, Convert, Port, Release, Sign, Content, Display, Lab",
                false,
                p,
                &mono,
            ))
            .child(kv_row(
                "mistel-cli / MCP",
                "Local stdio MCP bridge and headless CLI in app/cli",
                true,
                p,
                &mono,
            ))
            .child(kv_row(
                "Supported formats",
                "mncf/1, mncp, pnk/1, mistel-content-patch/1",
                true,
                p,
                &mono,
            ));

        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(self.page_header(
                Icon::Tools,
                "Tools",
                "Standalone utilities: format conversion, archive verification, and CLI / MCP status.",
                None,
                p,
                dm,
            ))
            .child(
                div()
                    .id("tools-scroll")
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scroll()
                    .p(dm.pad_x)
                    .child(box_el),
            )
    }

    fn render_settings_screen(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let active_sec = self.state.settings_section;
        let mut sec_nav = div()
            .w(px(210.0))
            .flex_none()
            .border_r_1()
            .border_color(p.rule)
            .py_3()
            .flex()
            .flex_col();

        for &sec in SettingsSection::ALL {
            let on = sec == active_sec;
            sec_nav = sec_nav.child(
                div()
                    .id(("set-sec", sec as usize))
                    .h(px(36.0))
                    .px_4()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .bg(if on { p.sel } else { gpui::transparent_black() })
                    .text_color(p.ink)
                    .text_sm()
                    .font_weight(if on {
                        gpui::FontWeight::BOLD
                    } else {
                        gpui::FontWeight::NORMAL
                    })
                    .cursor_pointer()
                    .hover(move |s| if on { s } else { s.bg(p.wash) })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.settings_section = sec;
                        cx.notify();
                    }))
                    .child(icon(
                        settings_icon(sec),
                        15.0,
                        if on { p.ink } else { p.ink2 },
                    ))
                    .child(sec.label()),
            );
        }

        let body = match active_sec {
            SettingsSection::Workspace => self.render_settings_workspace(p, dm, cx),
            SettingsSection::Engines => self.render_settings_engines(p, dm, cx),
            SettingsSection::Devices => self.render_settings_devices(p, dm, cx),
            SettingsSection::Signing => self.render_settings_signing(p, dm, cx),
            SettingsSection::Appearance => self.render_settings_appearance(p, dm, cx),
            SettingsSection::Updates => self.render_settings_updates(p, dm, cx),
            SettingsSection::About => self.render_settings_about(p, dm, cx),
        };

        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(self.page_header(
                Icon::Settings,
                "Settings",
                "Workspace paths, universal engines, appearance, native updates, and Mistel credits.",
                None,
                p,
                dm,
            ))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .child(sec_nav)
                    .child(
                        div()
                            .id("set-scroll")
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_y_scroll()
                            .p(px(24.0))
                            .child(
                                div()
                                    .w_full()
                                    .max_w(px(760.0))
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_5()
                                    .child(body),
                            ),
                    ),
            )
    }

    fn render_settings_workspace(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let mono = self.state.fonts.mono.clone();
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_4()
            .child(section_head_icon(
                Some(Icon::Folder),
                "Workspace & Storage",
                Some("Standard OS folders used by Mistel for settings, data, and cache."),
                p,
            ))
            .child(
                rule_box(p)
                    .child(row_line_icon(
                        Some(Icon::Folder),
                        "Workspace root",
                        self.state
                            .settings
                            .workspace_root
                            .as_ref()
                            .map(|v| v.display().to_string())
                            .unwrap_or_else(|| "Not set".into()),
                        btn_icon(
                            "set-ws-btn",
                            Some(Icon::Folder),
                            "Choose folder",
                            BtnVariant::Secondary,
                            None,
                            false,
                            p,
                            dm,
                            &mono,
                            cx.listener(|this, _, _, cx| {
                                if let Some(folder) = rfd::FileDialog::new()
                                    .set_title("Select Mistel workspace folder")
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
                    ))
                    .child(kv_row(
                        "Config directory",
                        self.state.paths.config_dir.display().to_string(),
                        true,
                        p,
                        &mono,
                    ))
                    .child(kv_row(
                        "Data directory",
                        self.state.paths.data_dir.display().to_string(),
                        true,
                        p,
                        &mono,
                    ))
                    .child(kv_row(
                        "Cache directory",
                        self.state.paths.cache_dir.display().to_string(),
                        true,
                        p,
                        &mono,
                    )),
            )
    }

    fn render_settings_engines(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let mono = self.state.fonts.mono.clone();
        let mut eng_box = rule_box(p);
        for (idx, eng) in self.state.engines.clone().into_iter().enumerate() {
            let eng_id = eng.id.clone();
            let eng_name = eng.name.clone();
            eng_box = eng_box.child(row_line_icon(
                Some(Icon::Engine),
                format!(
                    "{} ({} -> {})",
                    eng.name, eng.source_platform, eng.target_platform
                ),
                eng.local_path
                    .unwrap_or_else(|| "No local folder linked".to_string()),
                btn_icon(
                    ("set-eng-link", idx),
                    Some(Icon::Link),
                    "Link folder",
                    BtnVariant::Secondary,
                    None,
                    false,
                    p,
                    dm,
                    &mono,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(folder) = rfd::FileDialog::new()
                            .set_title(format!("Locate {eng_name} folder"))
                            .pick_folder()
                        {
                            this.state.link_engine_folder(&eng_id, folder);
                            cx.notify();
                        }
                    }),
                )
                .into_any_element(),
                p,
                dm,
            ));
        }

        let tc = &self.state.toolchain;
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_4()
            .child(section_head_icon(
                Some(Icon::Engine),
                "Engines & Toolchain",
                Some("Universal target adapters and isolated local build tools."),
                p,
            ))
            .child(eng_box)
            .child(
                rule_box(p)
                    .child(kv_row(
                        "Toolchain root",
                        tc.toolchain_dir.clone(),
                        true,
                        p,
                        &mono,
                    ))
                    .child(kv_row(
                        "Python / Git / CMake / GCC",
                        if tc.env_installed {
                            "All detected"
                        } else {
                            "Incomplete or not installed"
                        },
                        false,
                        p,
                        &mono,
                    ))
                    .child(kv_row(
                        "Importer binary",
                        tc.importer_path
                            .clone()
                            .unwrap_or_else(|| "Not built yet".into()),
                        true,
                        p,
                        &mono,
                    )),
            )
    }

    fn render_settings_devices(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let mono = self.state.fonts.mono.clone();
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_4()
            .child(section_head_icon(
                Some(Icon::Devices),
                "Devices & Lab",
                Some("Device runs always target test builds with copied saves, never release apps or real user saves."),
                p,
            ))
            .child(rule_box(p).child(row_line_icon(
                Some(Icon::Devices),
                "Android Debug Bridge (adb)",
                self.state
                    .adb_path
                    .clone()
                    .unwrap_or_else(|| "Not detected".into()),
                btn_icon(
                    "set-adb-refresh",
                    Some(Icon::Refresh),
                    "Refresh",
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
                )
                .into_any_element(),
                p,
                dm,
            )))
    }

    fn render_settings_signing(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let mono = self.state.fonts.mono.clone();
        let ask = self.state.settings.ask_unknown_keys;
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_4()
            .child(section_head_icon(
                Some(Icon::Key),
                "Signing & Trust",
                Some("Private Ed25519 keys live only in the OS keychain and never leave your machine."),
                p,
            ))
            .child(
                rule_box(p)
                    .child(kv_row(
                        "OS keychain status",
                        if self.state.keychain.ok {
                            "Ready".to_string()
                        } else {
                            self.state
                                .keychain
                                .message
                                .clone()
                                .unwrap_or_else(|| "Unavailable".into())
                        },
                        false,
                        p,
                        &mono,
                    ))
                    .child(kv_row(
                        "Own signing keys",
                        self.state.key_count.to_string(),
                        true,
                        p,
                        &mono,
                    ))
                    .child(row_line_icon(
                        Some(Icon::Shield),
                        "Ask before deploying unsigned or unknown-key cheats",
                        "Recommended guard when pushing packs to a device.",
                        segment(
                            "set-ask-unknown",
                            &[(true, "Ask"), (false, "Allow")],
                            ask,
                            p,
                            cx.listener_val(|this, val: bool, _, cx| {
                                this.state.settings.ask_unknown_keys = val;
                                this.state.persist_settings();
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                        p,
                        dm,
                    )),
            )
    }

    fn render_settings_appearance(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = &self.state.settings;
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_4()
            .child(section_head_icon(
                Some(if p.is_dark { Icon::ThemeDark } else { Icon::ThemeLight }),
                "Appearance & Motion",
                Some("Switch between Light Paper and Dark Deep Olive, and tune spacing and motion."),
                p,
            ))
            .child(
                rule_box(p)
                    .child(row_line_icon(
                        Some(match s.app_mode {
                            AppMode::Player => Icon::ModePlayer,
                            AppMode::Studio => Icon::ModeStudio,
                        }),
                        "Mode",
                        "Choose Player for calm library management or Studio for full recompilation work.",
                        icon_segment(
                            "set-mode",
                            &[
                                (AppMode::Player, "Player", Some(Icon::ModePlayer)),
                                (AppMode::Studio, "Studio", Some(Icon::ModeStudio)),
                            ],
                            s.app_mode,
                            p,
                            cx.listener_val(|this, val: AppMode, _, cx| {
                                this.state.set_mode(val);
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                        p,
                        dm,
                    ))
                    .child(row_line_icon(
                        Some(if p.is_dark { Icon::ThemeDark } else { Icon::ThemeLight }),
                        "Theme",
                        "Mistel Paper (light), Deep Olive (dark), or follow OS appearance.",
                        icon_segment(
                            "set-theme",
                            &[
                                (ThemeMode::Light, "Light", Some(Icon::ThemeLight)),
                                (ThemeMode::Dark, "Dark", Some(Icon::ThemeDark)),
                                (ThemeMode::System, "System", Some(Icon::ThemeSystem)),
                            ],
                            s.theme,
                            p,
                            cx.listener_val(|this, val: ThemeMode, _, cx| {
                                this.state.set_theme(val);
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                        p,
                        dm,
                    ))
                    .child(row_line_icon(
                        None,
                        "Density",
                        "Compact fits more rows and sections on screen at once.",
                        segment(
                            "set-density",
                            &[
                                (Density::Comfortable, "Comfortable"),
                                (Density::Compact, "Compact"),
                            ],
                            s.density,
                            p,
                            cx.listener_val(|this, val: Density, _, cx| {
                                this.state.set_density(val);
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                        p,
                        dm,
                    ))
                    .child(row_line_icon(
                        None,
                        "Motion",
                        "Controls setup morphs, step slides, and screen transitions.",
                        segment(
                            "set-motion",
                            &[
                                (MotionMode::Full, "Full"),
                                (MotionMode::Reduced, "Reduced"),
                                (MotionMode::Off, "Off"),
                            ],
                            s.motion,
                            p,
                            cx.listener_val(|this, val: MotionMode, _, cx| {
                                this.state.set_motion(val);
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                        p,
                        dm,
                    ))
                    .child(row_line_icon(
                        None,
                        "High contrast",
                        "Strengthens quiet inks and 1px rules.",
                        segment(
                            "set-contrast",
                            &[(false, "Standard"), (true, "High")],
                            s.high_contrast,
                            p,
                            cx.listener_val(|this, val: bool, _, cx| {
                                if this.state.settings.high_contrast != val {
                                    this.state.toggle_high_contrast();
                                    cx.notify();
                                }
                            }),
                        )
                        .into_any_element(),
                        p,
                        dm,
                    )),
            )
    }

    fn render_settings_updates(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let mono = self.state.fonts.mono.clone();
        let status_text = self.update_status_text();
        let channel = self.state.settings.update_channel;
        let schedule = self.state.settings.update_schedule;
        let checking = self.state.update_checking;

        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_4()
            .child(section_head_icon(
                Some(Icon::Update),
                "Updates",
                Some("Mistel verifies every release installer with an offline minisign signature before installing."),
                p,
            ))
            .child(
                rule_box(p)
                    .child(kv_row(
                        "Installed version",
                        env!("CARGO_PKG_VERSION"),
                        true,
                        p,
                        &mono,
                    ))
                    .child(kv_row("Status", status_text, false, p, &mono))
                    .child(row_line_icon(
                        None,
                        "Release channel",
                        "Stable for tested releases, Beta for early builds.",
                        segment(
                            "set-upd-chan",
                            &[
                                (UpdateChannel::Stable, "Stable"),
                                (UpdateChannel::Beta, "Beta"),
                            ],
                            channel,
                            p,
                            cx.listener_val(|this, val: UpdateChannel, _, cx| {
                                this.state.set_update_channel(val);
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                        p,
                        dm,
                    ))
                    .child(row_line_icon(
                        None,
                        "Check schedule",
                        "When Mistel checks GitHub releases in the background.",
                        segment(
                            "set-upd-sched",
                            &[
                                (UpdateSchedule::OnStart, "On start"),
                                (UpdateSchedule::Daily, "Daily"),
                                (UpdateSchedule::Manual, "Manual"),
                            ],
                            schedule,
                            p,
                            cx.listener_val(|this, val: UpdateSchedule, _, cx| {
                                this.state.set_update_schedule(val);
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                        p,
                        dm,
                    ))
                    .child(row_line_icon(
                        Some(Icon::Update),
                        "Check now",
                        self.state.update_endpoint(),
                        btn_icon(
                            "set-upd-check",
                            Some(Icon::Refresh),
                            if checking { "Checking..." } else { "Look now" },
                            BtnVariant::Primary,
                            None,
                            checking,
                            p,
                            dm,
                            &mono,
                            cx.listener(|this, _, _, cx| {
                                this.trigger_update_check(cx);
                            }),
                        )
                        .into_any_element(),
                        p,
                        dm,
                    )),
            )
    }

    fn render_settings_about(
        &mut self,
        p: &Palette,
        dm: &DensityMetrics,
        cx: &mut Context<Self>,
    ) -> Div {
        let mono = self.state.fonts.mono.clone();
        let mut contrib_box = rule_box(p);
        for c in CONTRIBUTORS {
            contrib_box = contrib_box.child(kv_row(
                format!("{} ({})", c.name, c.handle),
                c.role,
                false,
                p,
                &mono,
            ));
        }

        let mut notices_box = rule_box(p);
        for n in THIRD_PARTY_NOTICES {
            notices_box = notices_box.child(row_line_icon(
                Some(Icon::Info),
                format!("{} ({})", n.name, n.license),
                n.note,
                div().into_any_element(),
                p,
                dm,
            ));
        }

        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_4()
            .child(section_head_icon(
                Some(Icon::Info),
                "About & Credits",
                Some("Authorship, dual-licensing, fonts, and open-source Rust components."),
                p,
            ))
            .child(
                rule_box(p)
                    .child(kv_row("Mistel", env!("CARGO_PKG_VERSION"), true, p, &mono))
                    .child(kv_row("UI engine", "Native GPUI (0.3.0)", false, p, &mono))
                    .child(kv_row(
                        "Fonts",
                        if self.state.fonts.bundled_sans_loaded
                            && self.state.fonts.bundled_mono_loaded
                        {
                            "Familjen Grotesk + IBM Plex Mono (bundled)"
                        } else if self.state.fonts.bundled_sans_loaded {
                            "Familjen Grotesk (bundled) + system mono"
                        } else {
                            "System fallback (run fetch_fonts.py for Familjen Grotesk + IBM Plex Mono)"
                        },
                        false,
                        p,
                        &mono,
                    ))
                    .child(kv_row("Source", SOURCE_URL, true, p, &mono))
                    .child(kv_row("License", LICENSE_SUMMARY, false, p, &mono)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(btn_icon(
                        "about-copy-info",
                        Some(Icon::Copy),
                        "Copy system info",
                        BtnVariant::Secondary,
                        None,
                        false,
                        p,
                        dm,
                        &mono,
                        cx.listener(|this, _, _, cx| {
                            let info = format_system_info(
                                env!("CARGO_PKG_VERSION"),
                                env!("CARGO_PKG_VERSION"),
                                std::env::consts::OS,
                                std::env::consts::ARCH,
                            );
                            cx.write_to_clipboard(ClipboardItem::new_string(info));
                            this.state.status_notice =
                                Some("Copied Mistel system info to clipboard.".to_string());
                            cx.notify();
                        }),
                    ))
                    .child(btn_icon(
                        "about-rerun-setup",
                        Some(Icon::Sparkles),
                        "Run setup assistant again",
                        BtnVariant::Primary,
                        None,
                        false,
                        p,
                        dm,
                        &mono,
                        cx.listener(|this, _, _, cx| {
                            this.state.reopen_setup();
                            cx.notify();
                        }),
                    )),
            )
            .child(section_head_icon(None, "Author & Contributors", None, p))
            .child(contrib_box)
            .child(section_head_icon(None, "Open-Source Notices", None, p))
            .child(notices_box)
    }

    pub fn render_status_bar(&self, p: &Palette) -> Div {
        let mode_str = match self.state.settings.app_mode {
            AppMode::Player => "Mode: Player",
            AppMode::Studio => "Mode: Studio",
        };
        let eng_str = self
            .state
            .active_engine()
            .map(|e| format!("Engine: {}", e.name))
            .unwrap_or_else(|| "Engine: None".into());
        let adb_str = if self.state.adb_path.is_some() {
            "ADB: Ready"
        } else {
            "ADB: Not found"
        };
        let notice = self.state.status_notice.as_deref().unwrap_or("Native GPUI");

        div()
            .h(px(26.0))
            .w_full()
            .flex_none()
            .bg(p.bar_bg)
            .border_t_1()
            .border_color(p.bar_rule)
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .text_xs()
            .text_color(p.bar_text)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(mode_str)
                    .child(eng_str)
                    .child(adb_str),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .font_family(self.state.fonts.mono.clone())
                    .child(notice.to_string())
                    .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
            )
    }

    pub fn render_command_palette(&mut self, p: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let items = filter_palette_actions(&self.state.palette_query);
        let selected = self
            .state
            .palette_selected
            .min(items.len().saturating_sub(1));

        let mut list = div()
            .id("pal-list")
            .max_h(px(340.0))
            .overflow_y_scroll()
            .flex()
            .flex_col();
        if items.is_empty() {
            list = list.child(
                div()
                    .p_4()
                    .text_sm()
                    .text_color(p.ink3)
                    .child("No matching command"),
            );
        } else {
            for (idx, act) in items.into_iter().enumerate() {
                let is_sel = idx == selected;
                let id = act.id;
                list = list.child(
                    div()
                        .id(("pal-item", idx))
                        .px_4()
                        .py_2p5()
                        .bg(if is_sel { p.sel } else { p.paper })
                        .border_b_1()
                        .border_color(p.rule)
                        .flex()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .hover(move |s| s.bg(p.wash))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.run_palette_action(id, cx);
                        }))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(if is_sel {
                                    gpui::FontWeight::BOLD
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .text_color(p.ink)
                                .child(act.label),
                        )
                        .child(div().text_xs().text_color(p.ink3).child(act.category)),
                );
            }
        }

        div()
            .id("palette-scrim")
            .absolute()
            .inset_0()
            .bg(gpui::rgba(0x14171088))
            .flex()
            .justify_center()
            .pt(px(88.0))
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.palette_open = false;
                cx.notify();
            }))
            .child(
                div()
                    .id("palette-box")
                    .w(px(560.0))
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(p.rule2)
                    .bg(p.paper)
                    .flex()
                    .flex_col()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .px_4()
                            .py_3()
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
                                    .gap_2p5()
                                    .child(icon(Icon::Search, 15.0, p.ink3))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(if self.state.palette_query.is_empty() {
                                                p.ink3
                                            } else {
                                                p.ink
                                            })
                                            .child(if self.state.palette_query.is_empty() {
                                                "Type to filter commands...".to_string()
                                            } else {
                                                self.state.palette_query.clone()
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(self.state.fonts.mono.clone())
                                    .text_xs()
                                    .text_color(p.ink3)
                                    .child("Esc"),
                            ),
                    )
                    .child(list),
            )
    }
}
