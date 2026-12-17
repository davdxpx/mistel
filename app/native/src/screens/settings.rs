use std::path::Path;

use gpui::{div, prelude::*, px, Context, Div, FontWeight, Window};
use mistel_core::recomp::{load_recomp_env, save_recomp_env};
use mistel_core::trust::{read_key_file, TrustFile};
use mistel_core::Zeroizing;
use mistel_runtime::credits::{
    format_system_info, CONTRIBUTORS, LICENSE_SUMMARY, SOURCE_URL, THIRD_PARTY_NOTICES,
};
use mistel_runtime::device::install as adb_install;
use mistel_runtime::engines::EngineSupport;
use mistel_runtime::settings::{
    self, AppMode, Density, MotionMode, Target, ThemeMode, UpdateChannel, UpdateSchedule,
};
use mistel_runtime::updater::UpdateCheckResult;

use crate::app::MistelApp;
use crate::components::{
    btn_icon, btn_icon_spin, copy_btn, engine_icon, icon_segment, kv_row, page_head, row_line_icon,
    rule_box, section_head_icon, segment, state_badge, tag_chip, toggle_switch, BtnVariant, Fit,
};
use crate::icons::{icon, mistel_mark, Icon};
use crate::motion;
use crate::setup::SegmentExt;
use crate::state::{InputId, SettingsSection};
use crate::text_input::render_text_field;
use crate::theme::{DensityMetrics, Palette};

fn focus_input(
    cx: &Context<MistelApp>,
    id: InputId,
) -> impl Fn(&mut Window, &mut gpui::App) + 'static {
    let entity = cx.entity().downgrade();
    move |window, cx| {
        let _ = entity.update(cx, |this, cx| {
            let focus = this.focus_handle.clone();
            window.focus(&focus, cx);
            this.state.active_input = Some(id);
            cx.notify();
        });
    }
}

fn section_icon(section: SettingsSection) -> Icon {
    match section {
        SettingsSection::Workspace => Icon::Folder,
        SettingsSection::Engines => Icon::Engine,
        SettingsSection::Devices => Icon::Devices,
        SettingsSection::Signing => Icon::Key,
        SettingsSection::Appearance => Icon::Sparkles,
        SettingsSection::Updates => Icon::Update,
        SettingsSection::About => Icon::Info,
    }
}

fn folder_title(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.display().to_string())
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

fn key_state_badge(state: &str) -> (Fit, &'static str) {
    match state {
        "active" => (Fit::Ok, "Active"),
        "handing-over" => (Fit::Warn, "Handing over"),
        "retired" => (Fit::Off, "Retired"),
        "revoked" => (Fit::Bad, "Revoked"),
        _ => (Fit::Off, "Unknown"),
    }
}

pub fn render(
    app: &mut MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    cx: &mut Context<MistelApp>,
) -> Div {
    let active_section = app.state.settings_section;
    let active_idx = SettingsSection::ALL
        .iter()
        .position(|&s| s == active_section)
        .unwrap_or(0);
    let motion_mode = app.state.settings.motion;

    let mut rail = div()
        .w(px(216.0))
        .flex_none()
        .h_full()
        .min_h_0()
        .border_r_1()
        .border_color(p.rule)
        .bg(p.paper)
        .p_3()
        .flex()
        .flex_col()
        .gap_1();

    for (idx, &section) in SettingsSection::ALL.iter().enumerate() {
        let is_active = section == active_section;
        let bg = if is_active {
            p.sel
        } else {
            gpui::transparent_black()
        };
        let fg = if is_active { p.ink } else { p.ink2 };
        let hover_bg = if is_active { p.sel } else { p.wash };
        rail = rail.child(
            div()
                .id(("settings-nav", idx))
                .w_full()
                .px_3()
                .py_2()
                .rounded(px(5.0))
                .bg(bg)
                .text_color(fg)
                .text_sm()
                .font_weight(if is_active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .flex()
                .items_center()
                .gap_2p5()
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.settings_section = section;
                    this.state.active_input = None;
                    cx.notify();
                }))
                .child(icon(section_icon(section), 15.0, fg))
                .child(section.label()),
        );
    }

    let section_body = match active_section {
        SettingsSection::Workspace => render_workspace(app, p, dm, cx),
        SettingsSection::Engines => render_engines(app, p, dm, cx),
        SettingsSection::Devices => render_devices(app, p, dm, cx),
        SettingsSection::Signing => render_signing(app, p, dm, cx),
        SettingsSection::Appearance => render_appearance(app, p, dm, cx),
        SettingsSection::Updates => render_updates(app, p, dm, cx),
        SettingsSection::About => render_about(app, p, dm, cx),
    };

    let revealed = motion::reveal(
        div()
            .id(("settings-section-box", active_idx))
            .w_full()
            .max_w(px(1160.0))
            .flex()
            .flex_col()
            .gap_6()
            .child(section_body),
        ("settings-reveal", active_idx),
        motion_mode,
    );

    div()
        .size_full()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .child(page_head(
            "Settings",
            "Workspace, engines, devices, signing, look, updates, and credits.",
            None,
            p,
        ))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .w_full()
                .flex()
                .child(rail)
                .child(
                    div()
                        .id("settings-body-scroll")
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .h_full()
                        .overflow_y_scroll()
                        .px_6()
                        .py_5()
                        .child(revealed),
                ),
        )
}

fn render_workspace(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    cx: &mut Context<MistelApp>,
) -> Div {
    let mono = app.state.fonts.mono.clone();
    let ws_text = app
        .state
        .settings
        .workspace_root
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "Not set (using default Mistel data folder)".to_string());
    let has_ws = app.state.settings.workspace_root.is_some();

    let out_text = app
        .state
        .settings
        .output_folder
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "Not set (asked when exporting or releasing)".to_string());
    let has_out = app.state.settings.output_folder.is_some();

    let mut folders_box = rule_box(p);
    if app.state.settings.folders.is_empty() {
        folders_box = folders_box.child(row_line_icon(
            Some(Icon::Library),
            "No library folders added",
            "Add folders containing .mncf cheats, .mncp packs, or .pnk kits.",
            state_badge(Fit::Off, "Empty", p).into_any_element(),
            p,
            dm,
        ));
    } else {
        for (idx, path) in app.state.settings.folders.clone().into_iter().enumerate() {
            let title = folder_title(&path);
            let sub = path.display().to_string();
            folders_box = folders_box.child(row_line_icon(
                Some(Icon::Folder),
                title,
                sub,
                btn_icon(
                    ("ws-folder-rm", idx),
                    Some(Icon::Trash),
                    "Remove",
                    BtnVariant::Danger,
                    None,
                    false,
                    p,
                    dm,
                    &mono,
                    cx.listener(move |this, _, _, cx| {
                        if idx < this.state.settings.folders.len() {
                            this.state.settings.folders.remove(idx);
                            this.state.persist_settings();
                            this.state.set_toast(Fit::Ok, "Removed library folder.");
                            cx.notify();
                        }
                    }),
                )
                .into_any_element(),
                p,
                dm,
            ));
        }
    }

    let mut dumps_box = rule_box(p);
    if app.state.settings.dump_folders.is_empty() {
        dumps_box = dumps_box.child(row_line_icon(
            Some(Icon::Shield),
            "No dump folders added",
            "Local game dumps stay private on this computer and are never exported.",
            state_badge(Fit::Off, "Empty", p).into_any_element(),
            p,
            dm,
        ));
    } else {
        for (idx, path) in app
            .state
            .settings
            .dump_folders
            .clone()
            .into_iter()
            .enumerate()
        {
            let title = folder_title(&path);
            let sub = path.display().to_string();
            dumps_box = dumps_box.child(row_line_icon(
                Some(Icon::Shield),
                title,
                sub,
                btn_icon(
                    ("ws-dump-rm", idx),
                    Some(Icon::Trash),
                    "Remove",
                    BtnVariant::Danger,
                    None,
                    false,
                    p,
                    dm,
                    &mono,
                    cx.listener(move |this, _, _, cx| {
                        if idx < this.state.settings.dump_folders.len() {
                            this.state.settings.dump_folders.remove(idx);
                            this.state.persist_settings();
                            this.state.set_toast(Fit::Ok, "Removed dump folder.");
                            cx.notify();
                        }
                    }),
                )
                .into_any_element(),
                p,
                dm,
            ));
        }
    }

    let mut targets_box = rule_box(p);
    if app.state.settings.targets.is_empty() {
        targets_box = targets_box.child(row_line_icon(
            Some(Icon::Copy),
            "No copy targets saved",
            "Add a destination folder (e.g. SD card) to copy cheats and packs in one click.",
            state_badge(Fit::Off, "Empty", p).into_any_element(),
            p,
            dm,
        ));
    } else {
        for (idx, target) in app.state.settings.targets.clone().into_iter().enumerate() {
            let sub = target.path.display().to_string();
            targets_box = targets_box.child(row_line_icon(
                Some(Icon::Copy),
                target.name,
                sub,
                btn_icon(
                    ("ws-target-rm", idx),
                    Some(Icon::Trash),
                    "Remove",
                    BtnVariant::Danger,
                    None,
                    false,
                    p,
                    dm,
                    &mono,
                    cx.listener(move |this, _, _, cx| {
                        if idx < this.state.settings.targets.len() {
                            this.state.settings.targets.remove(idx);
                            this.state.persist_settings();
                            this.state.set_toast(Fit::Ok, "Removed copy target.");
                            cx.notify();
                        }
                    }),
                )
                .into_any_element(),
                p,
                dm,
            ));
        }
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_5()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::Folder),
                    "Workspace & output",
                    None,
                    p,
                ))
                .child(
                    rule_box(p)
                        .child(row_line_icon(
                            Some(Icon::Folder),
                            "Workspace root folder",
                            ws_text,
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(btn_icon(
                                    "ws-pick-root",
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
                                            "Choose Mistel workspace root",
                                            cx,
                                            |app, folder, _cx| {
                                                app.state.set_workspace_root(folder);
                                                app.state
                                                    .set_toast(Fit::Ok, "Workspace root updated.");
                                            },
                                        );
                                    }),
                                ))
                                .when(has_ws, |d| {
                                    d.child(btn_icon(
                                        "ws-clear-root",
                                        None,
                                        "Clear",
                                        BtnVariant::Ghost,
                                        None,
                                        false,
                                        p,
                                        dm,
                                        &mono,
                                        cx.listener(|this, _, _, cx| {
                                            this.state.settings.workspace_root = None;
                                            this.state.persist_settings();
                                            cx.notify();
                                        }),
                                    ))
                                })
                                .into_any_element(),
                            p,
                            dm,
                        ))
                        .child(row_line_icon(
                            Some(Icon::Save),
                            "Output folder",
                            out_text,
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(btn_icon(
                                    "ws-pick-output",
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
                                            "Choose release output folder",
                                            cx,
                                            |app, folder, _cx| {
                                                app.state.settings.output_folder = Some(folder);
                                                app.state.persist_settings();
                                                app.state
                                                    .set_toast(Fit::Ok, "Output folder updated.");
                                            },
                                        );
                                    }),
                                ))
                                .when(has_out, |d| {
                                    d.child(btn_icon(
                                        "ws-clear-output",
                                        None,
                                        "Clear",
                                        BtnVariant::Ghost,
                                        None,
                                        false,
                                        p,
                                        dm,
                                        &mono,
                                        cx.listener(|this, _, _, cx| {
                                            this.state.settings.output_folder = None;
                                            this.state.persist_settings();
                                            cx.notify();
                                        }),
                                    ))
                                })
                                .into_any_element(),
                            p,
                            dm,
                        )),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::Library),
                    "Library folders",
                    Some(
                        btn_icon(
                            "ws-add-folder",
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
                                    "Add library folder",
                                    cx,
                                    |app, folder, _cx| {
                                        if !app.state.settings.folders.contains(&folder) {
                                            app.state.settings.folders.push(folder);
                                            app.state.persist_settings();
                                            app.state.set_toast(Fit::Ok, "Added library folder.");
                                        }
                                    },
                                );
                            }),
                        )
                        .into_any_element(),
                    ),
                    p,
                ))
                .child(folders_box),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::Shield),
                    "Game dump folders",
                    Some(
                        btn_icon(
                            "ws-add-dump",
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
                                    "Add game dump folder",
                                    cx,
                                    |app, folder, _cx| {
                                        if !app.state.settings.dump_folders.contains(&folder) {
                                            app.state.settings.dump_folders.push(folder);
                                            app.state.persist_settings();
                                            app.state.set_toast(Fit::Ok, "Added dump folder.");
                                        }
                                    },
                                );
                            }),
                        )
                        .into_any_element(),
                    ),
                    p,
                ))
                .child(dumps_box),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::Copy),
                    "Copy targets",
                    Some(
                        btn_icon(
                            "ws-add-target",
                            Some(Icon::Plus),
                            "Add target",
                            BtnVariant::Secondary,
                            None,
                            false,
                            p,
                            dm,
                            &mono,
                            cx.listener(|this, _, _, cx| {
                                this.spawn_pick_folder(
                                    "Add copy target folder",
                                    cx,
                                    |app, folder, _cx| {
                                        let name = folder_title(&folder);
                                        let already = app
                                            .state
                                            .settings
                                            .targets
                                            .iter()
                                            .any(|t| t.path == folder);
                                        if !already {
                                            app.state
                                                .settings
                                                .targets
                                                .push(Target { name, path: folder });
                                            app.state.persist_settings();
                                            app.state.set_toast(Fit::Ok, "Added copy target.");
                                        }
                                    },
                                );
                            }),
                        )
                        .into_any_element(),
                    ),
                    p,
                ))
                .child(targets_box),
        )
}

fn render_engines(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    cx: &mut Context<MistelApp>,
) -> Div {
    let mono = app.state.fonts.mono.clone();
    let active_id = app
        .state
        .active_engine()
        .map(|e| e.id.clone())
        .unwrap_or_default();

    let mut engines_box = rule_box(p);
    for (idx, eng) in app.state.engines.clone().into_iter().enumerate() {
        let is_active = eng.id == active_id;
        let eng_id_use = eng.id.clone();
        let eng_id_link = eng.id.clone();
        let preview = eng.support == EngineSupport::Preview;
        let badge = if preview {
            tag_chip("Coming soon", &mono, p).into_any_element()
        } else if eng.connected {
            state_badge(Fit::Ok, "Connected", p).into_any_element()
        } else {
            state_badge(Fit::Warn, "Not linked", p).into_any_element()
        };
        let sub = format!(
            "{} -> {} | {}",
            eng.source_platform,
            eng.target_platform,
            eng.local_path.as_deref().unwrap_or(eng.summary.as_str())
        );

        let eng_icon = engine_icon(&eng.id);
        engines_box = engines_box.child(
            div()
                .opacity(if preview { 0.48 } else { 1.0 })
                .child(row_line_icon(
                    Some(eng_icon),
                    eng.name,
                    sub,
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .child(tag_chip(eng.artifact_format, &mono, p))
                        .child(badge)
                        .when(!preview, |d| {
                            d.child(btn_icon(
                                ("eng-use", idx),
                                if is_active { Some(Icon::Check) } else { None },
                                if is_active { "Active" } else { "Use" },
                                if is_active {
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
                                    this.state.select_engine(&eng_id_use);
                                    this.state.set_toast(
                                        Fit::Ok,
                                        format!("Selected engine {eng_id_use}."),
                                    );
                                    cx.notify();
                                }),
                            ))
                            .child(btn_icon(
                                ("eng-link", idx),
                                Some(Icon::Link),
                                "Link Folder",
                                BtnVariant::Ghost,
                                None,
                                false,
                                p,
                                dm,
                                &mono,
                                cx.listener(move |this, _, _, cx| {
                                    let eng_id = eng_id_link.clone();
                                    this.spawn_pick_folder(
                                        "Link local engine folder",
                                        cx,
                                        move |app, folder, _cx| {
                                            app.state.link_engine_folder(&eng_id, folder);
                                        },
                                    );
                                }),
                            ))
                        })
                        .into_any_element(),
                    p,
                    dm,
                )),
        );
    }

    let tc = &app.state.toolchain;
    let installing = app.state.settings_ui.toolchain_installing;
    let tc_action = if installing {
        btn_icon(
            "settings-tc-cancel",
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
                this.state.set_toast(Fit::Warn, "Cancellation requested.");
                cx.notify();
            }),
        )
        .into_any_element()
    } else {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(btn_icon(
                "settings-tc-recheck",
                Some(Icon::Refresh),
                "Refresh",
                BtnVariant::Ghost,
                None,
                false,
                p,
                dm,
                &mono,
                cx.listener(|this, _, _, cx| {
                    this.state.refresh_environment();
                    cx.notify();
                }),
            ))
            .child(btn_icon(
                "settings-tc-install",
                Some(Icon::Tools),
                "Install / Verify Toolchain",
                BtnVariant::Secondary,
                None,
                false,
                p,
                dm,
                &mono,
                cx.listener(|this, _, _, cx| {
                    this.trigger_toolchain_install(cx);
                }),
            ))
            .into_any_element()
    };

    let (done_b, total_b) = app.state.settings_ui.toolchain_progress;
    let stage_text = if installing {
        let base = app
            .state
            .settings_ui
            .toolchain_stage
            .as_deref()
            .unwrap_or("Installing...");
        if total_b > 0 {
            format!(
                "{base} ({} / {})",
                format_bytes(done_b),
                format_bytes(total_b)
            )
        } else {
            base.to_string()
        }
    } else if tc.ready {
        "Ready".to_string()
    } else if tc.env_installed {
        "Environment installed (check missing tools below)".to_string()
    } else {
        "Not installed".to_string()
    };

    let env_cfg = load_recomp_env(&app.state.paths.config_dir).unwrap_or_default();
    let keys_path_text = env_cfg.prod_keys.clone().unwrap_or_else(|| {
        "Not configured (only required for encrypted Switch ingest)".to_string()
    });
    let has_keys = env_cfg.prod_keys.is_some();

    let mut tc_box = rule_box(p).child(row_line_icon(
        Some(Icon::Tools),
        "Managed build toolchain",
        stage_text,
        state_badge(
            if tc.ready {
                Fit::Ok
            } else if installing {
                Fit::Warn
            } else {
                Fit::Off
            },
            if installing {
                "Running"
            } else if tc.ready {
                "Ready"
            } else {
                "Incomplete"
            },
            p,
        )
        .into_any_element(),
        p,
        dm,
    ));

    tc_box = tc_box.child(
        div()
            .px_3p5()
            .py_2()
            .flex()
            .flex_col()
            .child(kv_row(
                "micromamba",
                if tc.micromamba_installed {
                    "Installed"
                } else {
                    "Missing"
                },
                &mono,
                p,
            ))
            .child(kv_row(
                "Environment",
                if tc.env_installed {
                    "Installed"
                } else {
                    "Missing"
                },
                &mono,
                p,
            ))
            .child(kv_row(
                "Python",
                tc.python_path.as_deref().unwrap_or("Not found"),
                &mono,
                p,
            ))
            .child(kv_row(
                "CMake",
                tc.cmake_path.as_deref().unwrap_or("Not found"),
                &mono,
                p,
            ))
            .child(kv_row(
                "GCC",
                tc.gcc_path.as_deref().unwrap_or("Not found"),
                &mono,
                p,
            ))
            .child(kv_row(
                "nximport_cli",
                tc.importer_path.as_deref().unwrap_or("Not built"),
                &mono,
                p,
            )),
    );

    let logs = &app.state.settings_ui.toolchain_log;
    let mut log_box = rule_box(p);
    if !logs.is_empty() {
        let tail_start = logs.len().saturating_sub(14);
        let mut inner = div()
            .px_3p5()
            .py_2p5()
            .flex()
            .flex_col()
            .gap_1()
            .font_family(mono.clone())
            .text_xs()
            .text_color(p.ink2);
        for line in &logs[tail_start..] {
            inner = inner.child(div().child(line.clone()));
        }
        log_box = log_box.child(inner);
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_5()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::Engine),
                    "Universal engines",
                    None,
                    p,
                ))
                .child(engines_box),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::Tools),
                    "Toolchain & dependencies",
                    Some(tc_action),
                    p,
                ))
                .child(tc_box)
                .when(!logs.is_empty(), |d| d.child(log_box)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::Key),
                    "Switch prod.keys (local only)",
                    None,
                    p,
                ))
                .child(
                    rule_box(p).child(row_line_icon(
                        Some(Icon::Key),
                        "prod.keys file",
                        keys_path_text,
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(state_badge(
                                if tc.keys_configured {
                                    Fit::Ok
                                } else {
                                    Fit::Off
                                },
                                if tc.keys_configured {
                                    "Configured"
                                } else {
                                    "Not set"
                                },
                                p,
                            ))
                            .child(btn_icon(
                                "settings-pick-prod-keys",
                                Some(Icon::Key),
                                if has_keys { "Change" } else { "Select" },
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
                                        |app, file, _cx| match load_recomp_env(
                                            &app.state.paths.config_dir,
                                        ) {
                                            Ok(mut env) => {
                                                env.prod_keys = Some(file.display().to_string());
                                                match save_recomp_env(
                                                    &app.state.paths.config_dir,
                                                    &env,
                                                ) {
                                                    Ok(_) => {
                                                        app.state.refresh_environment();
                                                        app.state.set_toast(
                                                            Fit::Ok,
                                                            "Saved prod.keys path.",
                                                        );
                                                    }
                                                    Err(e) => {
                                                        app.state.set_toast(
                                                            Fit::Bad,
                                                            format!("Save failed: {e}"),
                                                        );
                                                    }
                                                }
                                            }
                                            Err(e) => {
                                                app.state.set_toast(
                                                    Fit::Bad,
                                                    format!("Could not load recomp-env: {e}"),
                                                );
                                            }
                                        },
                                    );
                                }),
                            ))
                            .when(has_keys, |d| {
                                d.child(btn_icon(
                                    "settings-clear-prod-keys",
                                    None,
                                    "Clear",
                                    BtnVariant::Ghost,
                                    None,
                                    false,
                                    p,
                                    dm,
                                    &mono,
                                    cx.listener(|this, _, _, cx| {
                                        if let Ok(mut env) =
                                            load_recomp_env(&this.state.paths.config_dir)
                                        {
                                            env.prod_keys = None;
                                            let _ =
                                                save_recomp_env(&this.state.paths.config_dir, &env);
                                            this.state.refresh_environment();
                                            this.state
                                                .set_toast(Fit::Ok, "Cleared prod.keys path.");
                                        }
                                        cx.notify();
                                    }),
                                ))
                            })
                            .into_any_element(),
                        p,
                        dm,
                    )),
                ),
        )
}

fn render_devices(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    cx: &mut Context<MistelApp>,
) -> Div {
    let mono = app.state.fonts.mono.clone();
    let motion_mode = app.state.settings.motion;
    let adb_status = &app.state.devices_ui.adb_status;
    let installing = app.state.devices_ui.installing_adb;
    let busy = app.state.devices_ui.busy;
    let managed_exists = adb_install::managed_dir(&app.state.paths.data_dir).exists();
    let custom_adb = app
        .state
        .settings
        .adb_path
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "Using Mistel-managed or system adb".to_string());
    let has_custom = app.state.settings.adb_path.is_some();
    let ask_unknown = app.state.settings.ask_unknown_keys;

    let adb_badge = if adb_status.found {
        state_badge(
            Fit::Ok,
            if adb_status.managed {
                "Managed ADB"
            } else {
                "Ready"
            },
            p,
        )
    } else if installing {
        state_badge(Fit::Warn, "Installing", p)
    } else {
        state_badge(Fit::Warn, "Missing", p)
    };

    let mut box_el = rule_box(p)
        .child(row_line_icon(
            Some(Icon::Devices),
            "Managed Android Platform Tools (ADB)",
            adb_status
                .path
                .as_deref()
                .unwrap_or("Not found in PATH or Mistel data directory."),
            div()
                .flex()
                .flex_wrap()
                .flex_none()
                .items_center()
                .gap_2()
                .child(adb_badge)
                .child(btn_icon(
                    "settings-install-adb",
                    Some(if managed_exists {
                        Icon::Check
                    } else {
                        Icon::Devices
                    }),
                    if installing {
                        "Installing..."
                    } else if managed_exists {
                        "Managed ADB Installed"
                    } else {
                        "Install Managed ADB"
                    },
                    BtnVariant::Secondary,
                    None,
                    installing || managed_exists,
                    p,
                    dm,
                    &mono,
                    cx.listener(|this, _, _, cx| {
                        this.trigger_adb_install(cx);
                    }),
                ))
                .when(managed_exists, |d| {
                    d.child(btn_icon(
                        "settings-uninstall-adb",
                        Some(Icon::Trash),
                        "Uninstall",
                        BtnVariant::Danger,
                        None,
                        installing,
                        p,
                        dm,
                        &mono,
                        cx.listener(|this, _, _, cx| {
                            match adb_install::uninstall_managed(&this.state.paths.data_dir) {
                                Ok(()) => {
                                    this.state.refresh_environment();
                                    this.state.set_toast(Fit::Ok, "Uninstalled managed ADB.");
                                }
                                Err(e) => {
                                    this.state.devices_ui.last_error = Some(e.clone());
                                    this.state.set_toast(Fit::Bad, e);
                                }
                            }
                            cx.notify();
                        }),
                    ))
                })
                .into_any_element(),
            p,
            dm,
        ))
        .child(row_line_icon(
            Some(Icon::File),
            "The adb program",
            custom_adb,
            div()
                .flex()
                .flex_wrap()
                .flex_none()
                .items_center()
                .gap_2()
                .child(btn_icon(
                    "settings-pick-adb",
                    Some(Icon::Folder),
                    "Choose adb...",
                    BtnVariant::Secondary,
                    None,
                    false,
                    p,
                    dm,
                    &mono,
                    cx.listener(|this, _, _, cx| {
                        this.spawn_pick_file(
                            "Select adb executable",
                            "Executable",
                            &["exe"],
                            cx,
                            |app, file, _cx| {
                                app.state.settings.adb_path = Some(file);
                                app.state.persist_settings();
                                app.state.refresh_environment();
                                app.state.set_toast(Fit::Ok, "Saved custom adb path.");
                            },
                        );
                    }),
                ))
                .child(btn_icon(
                    "settings-use-mistel-adb",
                    Some(Icon::Devices),
                    "Use Mistel ADB",
                    BtnVariant::Secondary,
                    None,
                    !has_custom,
                    p,
                    dm,
                    &mono,
                    cx.listener(|this, _, _, cx| {
                        this.state.settings.adb_path = None;
                        this.state.persist_settings();
                        this.state.refresh_environment();
                        this.state.set_toast(Fit::Ok, "Using Mistel default ADB.");
                        cx.notify();
                    }),
                ))
                .child(btn_icon_spin(
                    "settings-look-devices",
                    Icon::Refresh,
                    busy,
                    if busy {
                        "Scanning..."
                    } else {
                        "Look for devices"
                    },
                    BtnVariant::Primary,
                    busy || !adb_status.found,
                    p,
                    dm,
                    motion_mode,
                    cx.listener(|this, _, _, cx| {
                        crate::screens::devices::run_discover(this, cx);
                    }),
                ))
                .into_any_element(),
            p,
            dm,
        ));

    if !adb_status.looked.is_empty() {
        box_el = box_el.child(div().px_3p5().py_2().child(kv_row(
            "Searched paths",
            adb_status.looked.join(" | "),
            &mono,
            p,
        )));
    }

    if let Some(err) = &app.state.devices_ui.last_error {
        box_el = box_el.child(
            div()
                .px_3p5()
                .py_2()
                .text_xs()
                .text_color(p.bad)
                .child(err.clone()),
        );
    }

    let seen_devices = app
        .state
        .devices_ui
        .discovery
        .as_ref()
        .map(|d| d.devices.clone())
        .unwrap_or_default();
    let mut devices_box = rule_box(p);
    if seen_devices.is_empty() {
        devices_box = devices_box.child(row_line_icon(
            Some(Icon::Devices),
            "No devices seen yet",
            "Connect Android over USB or Wi-Fi and click Look for devices.",
            state_badge(Fit::Off, "Idle", p).into_any_element(),
            p,
            dm,
        ));
    } else {
        for dev in seen_devices {
            let title = dev.model.unwrap_or_else(|| dev.serial.clone());
            let fit = if dev.reach == mistel_runtime::device::adb::Reach::Ready {
                Fit::Ok
            } else {
                Fit::Warn
            };
            devices_box = devices_box.child(row_line_icon(
                Some(Icon::Devices),
                title,
                dev.serial,
                state_badge(fit, format!("{:?}", dev.reach), p).into_any_element(),
                p,
                dm,
            ));
        }
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_5()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::Devices),
                    "Device tools & ADB",
                    None,
                    p,
                ))
                .child(box_el),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::Devices),
                    "Detected devices & push prompt",
                    None,
                    p,
                ))
                .child(devices_box)
                .child(rule_box(p).child(row_line_icon(
                    Some(Icon::Shield),
                    "Ask before installing cheats from unknown keys",
                    "Prompt on device pushes when a pack signature belongs to an unfamiliar author.",
                    toggle_switch(
                        "settings-dev-ask-unknown",
                        ask_unknown,
                        p,
                        motion_mode,
                        cx.listener(|this, _, _, cx| {
                            this.state.settings.ask_unknown_keys =
                                !this.state.settings.ask_unknown_keys;
                            this.state.persist_settings();
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
                    p,
                    dm,
                ))),
        )
}

fn render_signing(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    cx: &mut Context<MistelApp>,
) -> Div {
    let mono = app.state.fonts.mono.clone();
    let motion_mode = app.state.settings.motion;
    let active_input = app.state.active_input;
    let kc = &app.state.keychain;
    let copied_tag = app.state.copied_tag.clone();
    let newly_added_kid = app.state.newly_added_key_id.clone();
    let ask_unknown = app.state.settings.ask_unknown_keys;
    let trust_all = app.state.settings.trust_all_authors;

    let mut own_keys_box = rule_box(p).child(
        div()
            .p_3p5()
            .border_b_1()
            .border_color(p.rule)
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(render_text_field(
                        "settings-key-name",
                        &app.state.settings_ui.key_name,
                        active_input == Some(InputId::SettingsKeyName),
                        None,
                        None,
                        p,
                        focus_input(cx, InputId::SettingsKeyName),
                    )))
                    .child(btn_icon(
                        "settings-gen-key",
                        Some(Icon::Plus),
                        "Generate New Key",
                        BtnVariant::Primary,
                        None,
                        !kc.ok,
                        p,
                        dm,
                        &mono,
                        cx.listener(|this, _, _, cx| {
                            let name = this.state.settings_ui.key_name.value.clone();
                            let keys = settings::app_keys(&this.state.paths.config_dir);
                            match keys.create(&name) {
                                Ok(info) => {
                                    this.state.settings_ui.key_name.set_value("");
                                    this.state.newly_added_key_id = Some(info.key_id.clone());
                                    this.state.refresh_environment();
                                    this.state.set_toast(
                                        Fit::Ok,
                                        format!("Generated signing key {}.", info.name),
                                    );
                                }
                                Err(e) => {
                                    this.state.set_toast(Fit::Bad, e.to_string());
                                }
                            }
                            cx.notify();
                        }),
                    ))
                    .child(btn_icon(
                        "settings-import-key",
                        Some(Icon::File),
                        "Import Key",
                        BtnVariant::Secondary,
                        None,
                        !kc.ok,
                        p,
                        dm,
                        &mono,
                        cx.listener(|this, _, _, cx| {
                            this.spawn_pick_file(
                                "Import secret signing key (.key)",
                                "Secret key",
                                &["key", "txt"],
                                cx,
                                |app, file, _cx| {
                                    let keys = settings::app_keys(&app.state.paths.config_dir);
                                    match settings::import(&keys, &file) {
                                        Ok(brought) => {
                                            app.state.newly_added_key_id =
                                                Some(brought.info.key_id.clone());
                                            app.state.refresh_environment();
                                            app.state.set_toast(
                                                Fit::Ok,
                                                format!("Imported key {}.", brought.info.name),
                                            );
                                        }
                                        Err(e) => {
                                            app.state.set_toast(Fit::Bad, e.to_string());
                                        }
                                    }
                                },
                            );
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(render_text_field(
                        "settings-key-pass",
                        &app.state.settings_ui.key_pass,
                        active_input == Some(InputId::SettingsKeyPass),
                        None,
                        None,
                        p,
                        focus_input(cx, InputId::SettingsKeyPass),
                    )))
                    .child(btn_icon(
                        "settings-restore-backup",
                        Some(Icon::Refresh),
                        "Restore Backup",
                        BtnVariant::Secondary,
                        None,
                        !kc.ok,
                        p,
                        dm,
                        &mono,
                        cx.listener(|this, _, _, cx| {
                            let pass = this.state.settings_ui.key_pass.value.clone();
                            if pass.is_empty() {
                                this.state.set_toast(
                                    Fit::Warn,
                                    "Enter the backup passphrase before selecting a backup file.",
                                );
                                cx.notify();
                                return;
                            }
                            this.spawn_pick_file(
                                "Restore encrypted key backup",
                                "Key backup",
                                &["keybackup", "txt"],
                                cx,
                                move |app, file, _cx| {
                                    let keys = settings::app_keys(&app.state.paths.config_dir);
                                    match settings::restore(&keys, &file, Zeroizing::new(pass)) {
                                        Ok(brought) => {
                                            app.state.settings_ui.key_pass.set_value("");
                                            app.state.newly_added_key_id =
                                                Some(brought.info.key_id.clone());
                                            app.state.refresh_environment();
                                            app.state.set_toast(
                                                Fit::Ok,
                                                format!("Restored key {}.", brought.info.name),
                                            );
                                        }
                                        Err(e) => {
                                            app.state.set_toast(Fit::Bad, e.to_string());
                                        }
                                    }
                                },
                            );
                        }),
                    )),
            ),
    );

    if app.state.settings_ui.key_rows.is_empty() {
        own_keys_box = own_keys_box.child(row_line_icon(
            Some(Icon::Key),
            "No signing keys yet",
            "Generate a key above or import an existing secret .key file to sign packs and kits.",
            state_badge(Fit::Off, "None", p).into_any_element(),
            p,
            dm,
        ));
    } else {
        for (idx, row) in app
            .state
            .settings_ui
            .key_rows
            .clone()
            .into_iter()
            .enumerate()
        {
            let (fit, label) = key_state_badge(&row.info.state);
            let is_revoked = row.info.state == "revoked";
            let is_new = newly_added_kid.as_ref() == Some(&row.info.key_id);
            let kid_copy = row.info.key_id.clone();
            let kid_export = row.info.key_id.clone();
            let kid_backup = row.info.key_id.clone();
            let kid_revoke = row.info.key_id.clone();
            let copy_tag = format!("pub-key-{}", row.info.key_id);
            let sub = format!(
                "{} | Created {} | Keychain: {}",
                row.info.key_id,
                row.info.created,
                if row.keychain { "ready" } else { "unavailable" }
            );

            let row_el = row_line_icon(
                Some(Icon::Key),
                row.info.name,
                sub,
                div()
                    .flex()
                    .flex_wrap()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .child(state_badge(fit, label, p))
                    .child(copy_btn(
                        match idx {
                            0 => "key-copy-0",
                            1 => "key-copy-1",
                            2 => "key-copy-2",
                            3 => "key-copy-3",
                            _ => "key-copy-n",
                        },
                        &copy_tag,
                        copied_tag.as_deref(),
                        "Copy Public Key",
                        p,
                        dm,
                        motion_mode,
                        cx.listener(move |this, _, _, cx| {
                            let keys = settings::app_keys(&this.state.paths.config_dir);
                            match keys.export_public(&kid_copy) {
                                Ok(pub_text) => {
                                    this.trigger_copy_feedback(
                                        &format!("pub-key-{kid_copy}"),
                                        pub_text,
                                        cx,
                                    );
                                }
                                Err(e) => {
                                    this.state.set_toast(Fit::Bad, e.to_string());
                                    cx.notify();
                                }
                            }
                        }),
                    ))
                    .child(btn_icon(
                        ("key-export", idx),
                        Some(Icon::Save),
                        "Save Public Key",
                        BtnVariant::Secondary,
                        None,
                        false,
                        p,
                        dm,
                        &mono,
                        cx.listener(move |this, _, _, cx| {
                            let kid = kid_export.clone();
                            this.spawn_save_file(
                                "Export public key (.pub)",
                                format!("{kid}.pub"),
                                "Public key",
                                &["pub"],
                                cx,
                                move |app, dest, _cx| {
                                    let keys = settings::app_keys(&app.state.paths.config_dir);
                                    match settings::save_public(&keys, &kid, &dest) {
                                        Ok(()) => {
                                            app.state.set_toast(
                                                Fit::Ok,
                                                format!("Saved public key to {}.", dest.display()),
                                            );
                                        }
                                        Err(e) => {
                                            app.state.set_toast(Fit::Bad, e.to_string());
                                        }
                                    }
                                },
                            );
                        }),
                    ))
                    .child(btn_icon(
                        ("key-backup", idx),
                        Some(Icon::Shield),
                        "Backup",
                        BtnVariant::Secondary,
                        None,
                        !row.keychain || is_revoked,
                        p,
                        dm,
                        &mono,
                        cx.listener(move |this, _, _, cx| {
                            let pass = this.state.settings_ui.key_pass.value.clone();
                            if pass.chars().count() < 8 {
                                this.state.set_toast(
                                    Fit::Warn,
                                    "Enter a backup passphrase (at least 8 characters) above first.",
                                );
                                cx.notify();
                                return;
                            }
                            let kid = kid_backup.clone();
                            this.spawn_save_file(
                                "Save encrypted key backup",
                                format!("{kid}.keybackup"),
                                "Key backup",
                                &["keybackup"],
                                cx,
                                move |app, dest, _cx| {
                                    let keys = settings::app_keys(&app.state.paths.config_dir);
                                    match settings::backup(
                                        &keys,
                                        &kid,
                                        Zeroizing::new(pass),
                                        &dest,
                                    ) {
                                        Ok(()) => {
                                            app.state.settings_ui.key_pass.set_value("");
                                            app.state.set_toast(
                                                Fit::Ok,
                                                format!("Encrypted backup saved to {}.", dest.display()),
                                            );
                                        }
                                        Err(e) => {
                                            app.state.set_toast(Fit::Bad, e.to_string());
                                        }
                                    }
                                },
                            );
                        }),
                    ))
                    .child(btn_icon(
                        ("key-revoke", idx),
                        Some(Icon::Trash),
                        if is_revoked { "Revoked" } else { "Revoke" },
                        BtnVariant::Danger,
                        None,
                        is_revoked,
                        p,
                        dm,
                        &mono,
                        cx.listener(move |this, _, _, cx| {
                            let keys = settings::app_keys(&this.state.paths.config_dir);
                            match keys.revoke(&kid_revoke) {
                                Ok(info) => {
                                    this.state.refresh_environment();
                                    this.state.set_toast(
                                        Fit::Warn,
                                        format!("Revoked key {}.", info.name),
                                    );
                                }
                                Err(e) => {
                                    this.state.set_toast(Fit::Bad, e.to_string());
                                }
                            }
                            cx.notify();
                        }),
                    ))
                    .into_any_element(),
                p,
                dm,
            );
            if is_new {
                own_keys_box = own_keys_box.child(motion::expand_panel(
                    row_el.id(("key-row-new", idx)),
                    ("key-new-anim", idx),
                    motion_mode,
                ));
            } else {
                own_keys_box = own_keys_box.child(row_el);
            }
        }
    }

    let mut trust_box = rule_box(p).child(
        div()
            .p_3p5()
            .border_b_1()
            .border_color(p.rule)
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().child(render_text_field(
                "settings-trust-text",
                &app.state.settings_ui.trust_text,
                active_input == Some(InputId::SettingsTrustText),
                Some(&mono),
                None,
                p,
                focus_input(cx, InputId::SettingsTrustText),
            )))
            .child(btn_icon(
                "settings-trust-add",
                Some(Icon::Plus),
                "Trust Key",
                BtnVariant::Primary,
                None,
                false,
                p,
                dm,
                &mono,
                cx.listener(|this, _, _, cx| {
                    let raw = this.state.settings_ui.trust_text.value.clone();
                    let keys = settings::app_keys(&this.state.paths.config_dir);
                    let trust_file = TrustFile::new(&this.state.paths.config_dir);
                    match settings::trust_add(&keys, &trust_file, &raw, None) {
                        Ok(added) => {
                            this.state.settings_ui.trust_text.set_value("");
                            if let Some(first) = added.first() {
                                this.state.newly_added_key_id = Some(first.key_id.clone());
                            }
                            this.state.refresh_environment();
                            this.state.set_toast(
                                Fit::Ok,
                                format!("Added {} trusted key(s).", added.len()),
                            );
                        }
                        Err(e) => {
                            this.state.set_toast(Fit::Bad, e.to_string());
                        }
                    }
                    cx.notify();
                }),
            ))
            .child(btn_icon(
                "settings-trust-file",
                Some(Icon::File),
                "Import .pub",
                BtnVariant::Secondary,
                None,
                false,
                p,
                dm,
                &mono,
                cx.listener(|this, _, _, cx| {
                    this.spawn_pick_file(
                        "Import public key (.pub) or trust list",
                        "Public keys",
                        &["pub", "txt"],
                        cx,
                        |app, file, _cx| match read_key_file(&file) {
                            Ok(text) => {
                                let keys = settings::app_keys(&app.state.paths.config_dir);
                                let trust_file = TrustFile::new(&app.state.paths.config_dir);
                                match settings::trust_add(&keys, &trust_file, &text, None) {
                                    Ok(added) => {
                                        if let Some(first) = added.first() {
                                            app.state.newly_added_key_id =
                                                Some(first.key_id.clone());
                                        }
                                        app.state.refresh_environment();
                                        app.state.set_toast(
                                            Fit::Ok,
                                            format!("Added {} trusted key(s).", added.len()),
                                        );
                                    }
                                    Err(e) => {
                                        app.state.set_toast(Fit::Bad, e.to_string());
                                    }
                                }
                            }
                            Err(e) => {
                                app.state.set_toast(Fit::Bad, e.to_string());
                            }
                        },
                    );
                }),
            )),
    );

    if app.state.settings_ui.trust_list.is_empty() {
        trust_box = trust_box.child(row_line_icon(
            Some(Icon::Shield),
            "No external trusted authors",
            "Your own keys are trusted automatically. Paste a .pub key or mncf-keys/1 list above.",
            state_badge(Fit::Off, "Empty", p).into_any_element(),
            p,
            dm,
        ));
    } else {
        for (idx, tk) in app
            .state
            .settings_ui
            .trust_list
            .clone()
            .into_iter()
            .enumerate()
        {
            let kid_rm = tk.key_id.clone();
            let is_new = newly_added_kid.as_ref() == Some(&tk.key_id);
            let row_el = row_line_icon(
                Some(Icon::Key),
                tk.name,
                tk.key_id,
                btn_icon(
                    ("trust-rm", idx),
                    Some(Icon::Trash),
                    "Remove",
                    BtnVariant::Danger,
                    None,
                    false,
                    p,
                    dm,
                    &mono,
                    cx.listener(move |this, _, _, cx| {
                        let trust_file = TrustFile::new(&this.state.paths.config_dir);
                        match trust_file.remove(&kid_rm) {
                            Ok(()) => {
                                this.state.refresh_environment();
                                this.state
                                    .set_toast(Fit::Ok, "Removed key from trust list.");
                            }
                            Err(e) => {
                                this.state.set_toast(Fit::Bad, e.to_string());
                            }
                        }
                        cx.notify();
                    }),
                )
                .into_any_element(),
                p,
                dm,
            );
            if is_new {
                trust_box = trust_box.child(motion::expand_panel(
                    row_el.id(("trust-row-new", idx)),
                    ("trust-new-anim", idx),
                    motion_mode,
                ));
            } else {
                trust_box = trust_box.child(row_el);
            }
        }
    }

    let policy_box = rule_box(p)
        .child(row_line_icon(
            Some(Icon::Shield),
            "Trust all authors",
            "Accept signed cheats and kits from any author key without checking your trust list.",
            toggle_switch(
                "settings-trust-all",
                trust_all,
                p,
                motion_mode,
                cx.listener(|this, _, _, cx| {
                    this.state.settings.trust_all_authors = !this.state.settings.trust_all_authors;
                    if this.state.settings.trust_all_authors {
                        this.state.settings.ask_unknown_keys = false;
                    }
                    this.state.persist_settings();
                    cx.notify();
                }),
            )
            .into_any_element(),
            p,
            dm,
        ))
        .child(row_line_icon(
            Some(Icon::Key),
            "Ask before unknown signing keys",
            "Show a confirmation prompt when verifying or pushing a pack signed by an unknown key.",
            toggle_switch(
                "settings-trust-ask-unknown",
                ask_unknown,
                p,
                motion_mode,
                cx.listener(|this, _, _, cx| {
                    this.state.settings.ask_unknown_keys = !this.state.settings.ask_unknown_keys;
                    if this.state.settings.ask_unknown_keys {
                        this.state.settings.trust_all_authors = false;
                    }
                    this.state.persist_settings();
                    cx.notify();
                }),
            )
            .into_any_element(),
            p,
            dm,
        ));

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_5()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::Shield),
                    "OS Keychain",
                    None,
                    p,
                ))
                .child(
                    rule_box(p).child(row_line_icon(
                        Some(Icon::Key),
                        "System secret store",
                        kc.message
                            .as_deref()
                            .unwrap_or("OS keychain is ready for Ed25519 signing keys."),
                        state_badge(
                            if kc.ok { Fit::Ok } else { Fit::Warn },
                            if kc.ok { "Ready" } else { "Unavailable" },
                            p,
                        )
                        .into_any_element(),
                        p,
                        dm,
                    )),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(Some(Icon::Key), "Signing keys", None, p))
                .child(own_keys_box),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::Shield),
                    "Trust list & policy",
                    None,
                    p,
                ))
                .child(policy_box)
                .child(trust_box),
        )
}

fn render_appearance(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    cx: &mut Context<MistelApp>,
) -> Div {
    let motion_mode = app.state.settings.motion;
    let hc = app.state.settings.high_contrast;

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_5()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::Sparkles),
                    "Theme & mode",
                    None,
                    p,
                ))
                .child(
                    rule_box(p)
                        .child(row_line_icon(
                            Some(if p.is_dark {
                                Icon::ThemeDark
                            } else {
                                Icon::ThemeLight
                            }),
                            "Theme",
                            "Paper light, Deep Olive dark, or match the OS appearance.",
                            icon_segment(
                                "settings-theme-seg",
                                &[
                                    (ThemeMode::Light, "Light", Some(Icon::ThemeLight)),
                                    (ThemeMode::Dark, "Dark", Some(Icon::ThemeDark)),
                                    (ThemeMode::System, "System", Some(Icon::ThemeSystem)),
                                ],
                                app.state.settings.theme,
                                p,
                                motion_mode,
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
                            Some(match app.state.settings.app_mode {
                                AppMode::Player => Icon::ModePlayer,
                                AppMode::Studio => Icon::ModeStudio,
                            }),
                            "Experience mode",
                            "Player focuses on library and packs; Studio opens Projects, Editor, and Tools.",
                            icon_segment(
                                "settings-mode-seg",
                                &[
                                    (AppMode::Player, "Player", Some(Icon::ModePlayer)),
                                    (AppMode::Studio, "Studio", Some(Icon::ModeStudio)),
                                ],
                                app.state.settings.app_mode,
                                p,
                                motion_mode,
                                cx.listener_val(|this, val: AppMode, _, cx| {
                                    this.state.set_mode(val);
                                    cx.notify();
                                }),
                            )
                            .into_any_element(),
                            p,
                            dm,
                        )),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::Eye),
                    "Density, motion & contrast",
                    None,
                    p,
                ))
                .child(
                    rule_box(p)
                        .child(row_line_icon(
                            None,
                            "Density",
                            "Adjust row height and control padding across lists and panels.",
                            segment(
                                "settings-density-seg",
                                &[
                                    (Density::Compact, "Compact"),
                                    (Density::Comfortable, "Comfortable"),
                                ],
                                app.state.settings.density,
                                p,
                                motion_mode,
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
                            "Scale spring slides and screen transitions, or turn animations off.",
                            segment(
                                "settings-motion-seg",
                                &[
                                    (MotionMode::Full, "Full"),
                                    (MotionMode::Reduced, "Reduced"),
                                    (MotionMode::Off, "Off"),
                                ],
                                app.state.settings.motion,
                                p,
                                motion_mode,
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
                            Some(Icon::Eye),
                            "High contrast",
                            "Strengthen hairline rules and secondary text contrast.",
                            toggle_switch(
                                "settings-hc-toggle",
                                hc,
                                p,
                                app.state.settings.motion,
                                cx.listener(|this, _, _, cx| {
                                    this.state.toggle_high_contrast();
                                    cx.notify();
                                }),
                            )
                            .into_any_element(),
                            p,
                            dm,
                        )),
                ),
        )
}

fn render_updates(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    cx: &mut Context<MistelApp>,
) -> Div {
    let mono = app.state.fonts.mono.clone();
    let motion_mode = app.state.settings.motion;
    let status_text = app.update_status_text();
    let checking = app.state.update_checking;
    let installing = app.state.settings_ui.update_installing;

    let (status_fit, status_word) = if checking {
        (Fit::Warn, "Checking")
    } else if app.state.update_error.is_some() {
        (Fit::Bad, "Error")
    } else {
        match &app.state.update_result {
            Some(UpdateCheckResult::Current) => (Fit::Ok, "Up to date"),
            Some(UpdateCheckResult::Available { .. }) => (Fit::Ok, "Available"),
            Some(UpdateCheckResult::Off) => (Fit::Off, "Disabled"),
            None => (Fit::Off, "Idle"),
        }
    };

    let downloaded_path = app.state.settings_ui.downloaded_update_path.clone();
    let progress_line = app.state.settings_ui.update_progress.map(|(done, total)| {
        let done_mb = done as f64 / (1024.0 * 1024.0);
        match total {
            Some(tot) if tot > 0 => {
                let tot_mb = tot as f64 / (1024.0 * 1024.0);
                format!("Downloading: {done_mb:.1} / {tot_mb:.1} MiB")
            }
            _ => format!("Downloading: {done_mb:.1} MiB"),
        }
    });

    let available_box = if let Some(UpdateCheckResult::Available {
        version,
        notes,
        url,
        signature,
        platform_key,
    }) = &app.state.update_result
    {
        let can_download = url.is_some() && signature.is_some();
        let notes_text = notes
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or("No release notes included for this build.")
            .to_string();
        let sub_line = match &progress_line {
            Some(prog) => prog.clone(),
            None => format!("Platform asset: {platform_key}"),
        };
        let mut actions = div().flex().items_center().gap_2().child(btn_icon(
            "settings-upd-download",
            Some(Icon::Update),
            if installing {
                "Downloading..."
            } else {
                "Download & Verify Update"
            },
            if downloaded_path.is_some() {
                BtnVariant::Secondary
            } else {
                BtnVariant::Primary
            },
            None,
            !can_download || installing,
            p,
            dm,
            &mono,
            cx.listener(|this, _, _, cx| {
                this.trigger_update_download(cx);
            }),
        ));
        if downloaded_path.is_some() {
            actions = actions.child(btn_icon(
                "settings-upd-launch",
                Some(Icon::Play),
                crate::app::update_restart_label(),
                BtnVariant::Primary,
                None,
                installing,
                p,
                dm,
                &mono,
                cx.listener(|this, _, _, cx| {
                    this.launch_downloaded_update(cx);
                }),
            ));
        }

        Some(
            rule_box(p)
                .child(row_line_icon(
                    Some(Icon::Update),
                    format!("Mistel {version}"),
                    sub_line,
                    actions.into_any_element(),
                    p,
                    dm,
                ))
                .child(
                    div()
                        .px_3p5()
                        .py_3()
                        .text_xs()
                        .text_color(p.ink2)
                        .child(notes_text),
                ),
        )
    } else {
        None
    };

    let update_logs = &app.state.settings_ui.update_log;

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_5()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::Update),
                    "Release channel & schedule",
                    None,
                    p,
                ))
                .child(
                    rule_box(p)
                        .child(row_line_icon(
                            None,
                            "Update channel",
                            "Choose Stable releases or Beta pre-releases.",
                            segment(
                                "settings-upd-channel",
                                &[
                                    (UpdateChannel::Stable, "Stable"),
                                    (UpdateChannel::Beta, "Beta"),
                                ],
                                app.state.settings.update_channel,
                                p,
                                motion_mode,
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
                            "Control when Mistel checks GitHub Releases over HTTPS.",
                            segment(
                                "settings-upd-schedule",
                                &[
                                    (UpdateSchedule::OnStart, "On start"),
                                    (UpdateSchedule::Daily, "Daily"),
                                    (UpdateSchedule::Manual, "Manual"),
                                ],
                                app.state.settings.update_schedule,
                                p,
                                motion_mode,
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
                            "Current status",
                            status_text,
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap_2()
                                .child(state_badge(status_fit, status_word, p))
                                .child(btn_icon_spin(
                                    "settings-upd-check",
                                    Icon::Refresh,
                                    checking,
                                    if checking { "Checking..." } else { "Check Now" },
                                    BtnVariant::Secondary,
                                    checking,
                                    p,
                                    dm,
                                    motion_mode,
                                    cx.listener(|this, _, _, cx| {
                                        this.trigger_update_check(cx);
                                    }),
                                ))
                                .into_any_element(),
                            p,
                            dm,
                        )),
                ),
        )
        .when_some(available_box, |d, box_el| {
            d.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(section_head_icon(
                        Some(Icon::Sparkles),
                        "Available release",
                        None,
                        p,
                    ))
                    .child(box_el),
            )
        })
        .when(!update_logs.is_empty(), |d| {
            let mut log_box = rule_box(p);
            let tail_start = update_logs.len().saturating_sub(10);
            let mut inner = div()
                .px_3p5()
                .py_2p5()
                .flex()
                .flex_col()
                .gap_1()
                .font_family(mono.clone())
                .text_xs()
                .text_color(p.ink2);
            for line in &update_logs[tail_start..] {
                inner = inner.child(div().child(line.clone()));
            }
            log_box = log_box.child(inner);
            d.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(section_head_icon(
                        Some(Icon::Terminal),
                        "Update log",
                        None,
                        p,
                    ))
                    .child(log_box),
            )
        })
}

fn render_about(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    cx: &mut Context<MistelApp>,
) -> Div {
    let mono = app.state.fonts.mono.clone();
    let version = env!("CARGO_PKG_VERSION");

    let mut contributors_box = rule_box(p);
    for c in CONTRIBUTORS {
        contributors_box = contributors_box.child(row_line_icon(
            Some(Icon::Info),
            format!("{} ({})", c.name, c.handle),
            c.role,
            tag_chip(c.handle, &mono, p).into_any_element(),
            p,
            dm,
        ));
    }

    let mut notices_box = rule_box(p);
    for notice in THIRD_PARTY_NOTICES {
        notices_box = notices_box.child(row_line_icon(
            None,
            notice.name,
            notice.note,
            tag_chip(notice.license, &mono, p).into_any_element(),
            p,
            dm,
        ));
    }

    let motion_mode = app.state.settings.motion;
    let copied_tag = app.state.copied_tag.as_deref();

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_5()
        .child(
            rule_box(p)
                .child(
                    div()
                        .p_4()
                        .border_b_1()
                        .border_color(p.rule)
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .child(
                            div()
                                .min_w(px(260.0))
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(mistel_mark(36.0, p))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .text_base()
                                                        .font_weight(FontWeight::BOLD)
                                                        .text_color(p.ink)
                                                        .child("Mistel"),
                                                )
                                                .child(tag_chip(format!("v{version}"), &mono, p)),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.ink2)
                                                .child(LICENSE_SUMMARY),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(copy_btn(
                                    "settings-copy-sysinfo",
                                    "about-sysinfo",
                                    copied_tag,
                                    "Copy System Info",
                                    p,
                                    dm,
                                    motion_mode,
                                    cx.listener(|this, _, _, cx| {
                                        let ver = env!("CARGO_PKG_VERSION");
                                        let info = format_system_info(
                                            ver,
                                            ver,
                                            std::env::consts::OS,
                                            std::env::consts::ARCH,
                                        );
                                        this.trigger_copy_feedback("about-sysinfo", info, cx);
                                    }),
                                ))
                                .child(btn_icon(
                                    "settings-rerun-setup",
                                    Some(Icon::Refresh),
                                    "Re-run Setup",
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
                                )),
                        ),
                )
                .child(
                    div()
                        .px_4()
                        .py_2()
                        .flex()
                        .flex_col()
                        .child(kv_row("Version", version, &mono, p))
                        .child(kv_row(
                            "Platform",
                            format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH),
                            &mono,
                            p,
                        ))
                        .child(kv_row("Source", SOURCE_URL, &mono, p)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(Some(Icon::Info), "Contributors", None, p))
                .child(contributors_box),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::File),
                    "Third-party notices",
                    None,
                    p,
                ))
                .child(notices_box),
        )
}
