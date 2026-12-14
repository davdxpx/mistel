use std::path::PathBuf;

use gpui::{div, prelude::*, px, AnyElement, Context, Div, SharedString, Window};
use mistel_core::library::PackEntry;
use mistel_runtime::library::{self, CopyItem, PackDetails, PackFileInfo};

use crate::app::MistelApp;
use crate::components::{
    btn_icon, btn_icon_spin, inspector_shell, kv_row, list_row, page_head, resize_handle_v,
    row_line_icon, rule_box, section_head_icon, state_badge, table_head, tag_chip, BtnVariant, Fit,
};
use crate::icons::Icon;
use crate::motion;
use crate::state::{InputId, ResizeDrag};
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

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn signature_badge(sig: &str) -> (Fit, &'static str) {
    match sig {
        "verified" => (Fit::Ok, "Verified"),
        "unknown-key" => (Fit::Warn, "Unknown key"),
        "invalid" => (Fit::Bad, "Invalid"),
        "revoked" => (Fit::Bad, "Revoked"),
        "unsigned" | "" => (Fit::Off, "Unsigned"),
        _ => (Fit::Off, "Other"),
    }
}

fn pack_file_status_badge(status: &str) -> (Fit, &'static str) {
    match status {
        "ok" => (Fit::Ok, "OK"),
        "hash" => (Fit::Bad, "Hash mismatch"),
        "missing" => (Fit::Warn, "Missing"),
        _ => (Fit::Off, "Unknown"),
    }
}

fn pack_matches_filter(pack: &PackEntry, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    let name = pack.name.to_ascii_lowercase();
    let path = pack.path.to_string_lossy().to_ascii_lowercase();
    let id = pack.id.as_deref().unwrap_or_default().to_ascii_lowercase();
    let has_file = pack
        .files
        .iter()
        .any(|(f, _)| f.to_ascii_lowercase().contains(&q));
    name.contains(&q) || path.contains(&q) || id.contains(&q) || has_file
}

fn embedded_matches_filter(file: &PackFileInfo, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    let path = file.path.to_ascii_lowercase();
    let game_id = file
        .game_id
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let game_name = file
        .game_name
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    path.contains(&q) || game_id.contains(&q) || game_name.contains(&q)
}

fn start_read_pack(
    app: &mut MistelApp,
    path: PathBuf,
    pack_idx: Option<usize>,
    cx: &mut Context<MistelApp>,
) {
    app.state.packs_ui.selected_pack_idx = pack_idx;
    app.state.packs_ui.selected_file_idx = 0;
    app.state.packs_ui.loading = true;
    app.state.packs_ui.pack_error = None;
    cx.notify();

    let config_dir = app.state.paths.config_dir.clone();
    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { library::read_pack(&path, &config_dir) })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.packs_ui.loading = false;
            match res {
                Ok(details) => {
                    app.state.packs_ui.details = Some(details);
                    app.state.packs_ui.pack_error = None;
                    app.state.packs_ui.selected_file_idx = 0;
                }
                Err(e) => {
                    let msg = e.to_string();
                    app.state.packs_ui.pack_error = Some(msg.clone());
                    app.state
                        .set_toast(Fit::Bad, format!("Could not read pack: {msg}"));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn start_copy_pack_items(
    app: &mut MistelApp,
    items: Vec<CopyItem>,
    target_label: String,
    cx: &mut Context<MistelApp>,
) {
    if app.state.library_ui.copying || items.is_empty() {
        return;
    }
    app.state.library_ui.copying = true;
    cx.notify();

    let runs = app.state.library_runs.clone();
    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { library::copy_run(&runs, &items, &|_, _| {}) })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.library_ui.copying = false;
            match res {
                Ok(done) => {
                    let msg = if done.written > 0 {
                        format!("Copied {} file(s) to {target_label}.", done.written)
                    } else if !done.kept.is_empty() {
                        format!(
                            "Kept {} newer file(s) already at {target_label}.",
                            done.kept.len()
                        )
                    } else if !done.others.is_empty() {
                        format!(
                            "Left {} existing file(s) untouched at {target_label}.",
                            done.others.len()
                        )
                    } else {
                        format!("Copy to {target_label} finished.")
                    };
                    app.state.set_toast(Fit::Ok, msg);
                }
                Err(e) => {
                    app.state.set_toast(Fit::Bad, format!("Copy failed: {e}"));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn copy_items_for_pack(details: &PackDetails, dest_dir: PathBuf) -> Vec<CopyItem> {
    details
        .files
        .iter()
        .filter(|f| f.status == "ok")
        .map(|f| CopyItem {
            from: details.path.clone(),
            in_pack: Some(f.path.clone()),
            to: dest_dir.clone(),
            as_file: false,
            keep_other: false,
        })
        .collect()
}

fn render_inspector(
    app: &MistelApp,
    details: &PackDetails,
    selected_file_idx: usize,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &mut Context<MistelApp>,
) -> AnyElement {
    let (sig_fit, sig_label) = signature_badge(&details.signature);
    let copying = app.state.library_ui.copying;
    let targets = app.state.settings.targets.clone();
    let valid_count = details.files.iter().filter(|f| f.status == "ok").count();
    let selected_file = details.files.get(selected_file_idx).cloned();
    let anim_key = app.state.packs_ui.selected_pack_idx.unwrap_or(9999);

    let mut pane = inspector_shell(app.state.inspector_width, p)
        .p_4()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .text_base()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(p.ink)
                                .child(details.name.clone()),
                        )
                        .child(state_badge(sig_fit, sig_label, p)),
                )
                .when_some(details.about.clone(), |d, about| {
                    d.child(div().text_xs().text_color(p.ink2).child(about))
                }),
        );

    let authors_text = if details.authors.is_empty() {
        "-".to_string()
    } else {
        details.authors.join(", ")
    };

    let mut manifest_col = div()
        .flex()
        .flex_col()
        .child(section_head_icon(
            Some(Icon::Packs),
            "Pack manifest",
            None,
            p,
        ))
        .child(kv_row("Name", details.name.clone(), mono, p))
        .child(kv_row(
            "Version",
            details
                .file_version
                .clone()
                .unwrap_or_else(|| "-".to_string()),
            mono,
            p,
        ))
        .child(kv_row("Authors", authors_text, mono, p))
        .child(kv_row("Signature", details.signature.clone(), mono, p))
        .child(kv_row(
            "Pack ID",
            details.id.clone().unwrap_or_else(|| "-".to_string()),
            mono,
            p,
        ))
        .child(kv_row("Size", format_bytes(details.size), mono, p))
        .child(kv_row("Path", details.path.display().to_string(), mono, p));

    if !details.signers.is_empty() {
        manifest_col = manifest_col.child(kv_row("Signers", details.signers.join(", "), mono, p));
    }
    if !details.key_ids.is_empty() {
        manifest_col = manifest_col.child(kv_row("Key IDs", details.key_ids.join(", "), mono, p));
    }
    pane = pane.child(manifest_col);

    if !details.warnings.is_empty() {
        let mut warn_box = div()
            .p_2p5()
            .rounded(px(5.0))
            .border_1()
            .border_color(p.warn_line)
            .bg(p.warn_bg)
            .flex()
            .flex_col()
            .gap_1();
        for w in &details.warnings {
            warn_box = warn_box.child(div().text_xs().text_color(p.warn).child(w.clone()));
        }
        pane = pane.child(warn_box);
    }

    if !details.changes.is_empty() {
        let mut changes_col = div().flex().flex_col().gap_1p5().child(section_head_icon(
            Some(Icon::Info),
            "Changes",
            None,
            p,
        ));
        for ch in &details.changes {
            let mut ch_row = rule_box(p).p_2p5().gap_1().child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(tag_chip(ch.version.clone(), mono, p))
                    .when_some(ch.date.clone(), |d, date| {
                        d.child(
                            div()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.ink3)
                                .child(date),
                        )
                    }),
            );
            if let Some(text) = &ch.text {
                ch_row = ch_row.child(div().text_xs().text_color(p.ink2).child(text.clone()));
            }
            changes_col = changes_col.child(ch_row);
        }
        pane = pane.child(changes_col);
    }

    if let Some(f) = &selected_file {
        let (f_fit, f_status) = pack_file_status_badge(&f.status);
        let mut file_col = div()
            .flex()
            .flex_col()
            .child(section_head_icon(
                Some(Icon::File),
                "Selected file",
                Some(state_badge(f_fit, f_status, p).into_any_element()),
                p,
            ))
            .child(kv_row("Path", f.path.clone(), mono, p))
            .child(kv_row(
                "Game",
                f.game_name.clone().unwrap_or_else(|| "-".to_string()),
                mono,
                p,
            ))
            .child(kv_row(
                "Title ID",
                f.game_id.clone().unwrap_or_else(|| "-".to_string()),
                mono,
                p,
            ))
            .child(kv_row(
                "Version",
                f.file_version.clone().unwrap_or_else(|| "-".to_string()),
                mono,
                p,
            ))
            .child(kv_row(
                "Signature",
                f.signature.clone().unwrap_or_else(|| "-".to_string()),
                mono,
                p,
            ))
            .child(kv_row("Size", format_bytes(f.size), mono, p))
            .child(kv_row(
                "SHA-256",
                if f.sha256.chars().count() > 16 {
                    let prefix: String = f.sha256.chars().take(16).collect();
                    format!("{prefix}...")
                } else {
                    f.sha256.clone()
                },
                mono,
                p,
            ));

        if !f.authors.is_empty() {
            file_col = file_col.child(kv_row("Authors", f.authors.join(", "), mono, p));
        }
        pane = pane.child(file_col);
    }

    let mut copy_col = div().flex().flex_col().gap_2().child(section_head_icon(
        Some(Icon::Copy),
        "Copy pack files to target",
        Some(tag_chip(format!("{valid_count} ready"), mono, p).into_any_element()),
        p,
    ));

    if targets.is_empty() {
        copy_col =
            copy_col.child(div().text_xs().text_color(p.ink3).child(
                "No targets configured yet. Add targets in Library or pick a folder below.",
            ));
    } else {
        let mut target_box = rule_box(p);
        for (t_idx, target) in targets.into_iter().enumerate() {
            let t_name_all = target.name.clone();
            let t_path_all = target.path.clone();
            let details_all = details.clone();

            let t_name_one = target.name.clone();
            let t_path_one = target.path.clone();
            let sel_ok = selected_file.as_ref().filter(|f| f.status == "ok").cloned();
            let pack_path_one = details.path.clone();

            let mut btns = div().flex().items_center().gap_1p5();
            if let Some(sel_f) = sel_ok {
                let inner_path = sel_f.path.clone();
                btns = btns.child(btn_icon(
                    ("packs-copy-one", t_idx),
                    None,
                    "1 file",
                    BtnVariant::Ghost,
                    None,
                    copying,
                    p,
                    dm,
                    mono,
                    cx.listener(move |this, _, _, cx| {
                        let item = CopyItem {
                            from: pack_path_one.clone(),
                            in_pack: Some(inner_path.clone()),
                            to: t_path_one.clone(),
                            as_file: false,
                            keep_other: false,
                        };
                        start_copy_pack_items(this, vec![item], t_name_one.clone(), cx);
                    }),
                ));
            }
            btns = btns.child(btn_icon(
                ("packs-copy-all", t_idx),
                Some(Icon::Copy),
                if copying { "Copying..." } else { "Copy all" },
                BtnVariant::Secondary,
                None,
                copying || valid_count == 0,
                p,
                dm,
                mono,
                cx.listener(move |this, _, _, cx| {
                    let items = copy_items_for_pack(&details_all, t_path_all.clone());
                    start_copy_pack_items(this, items, t_name_all.clone(), cx);
                }),
            ));

            target_box = target_box.child(row_line_icon(
                Some(Icon::Folder),
                target.name,
                target.path.display().to_string(),
                btns.into_any_element(),
                p,
                dm,
            ));
        }
        copy_col = copy_col.child(target_box);
    }

    let details_pick = details.clone();
    copy_col = copy_col.child(btn_icon(
        "packs-copy-pick-all",
        Some(Icon::Folder),
        "Copy pack files to folder...",
        BtnVariant::Primary,
        None,
        copying || valid_count == 0,
        p,
        dm,
        mono,
        cx.listener(move |this, _, _, cx| {
            let details_clone = details_pick.clone();
            this.spawn_pick_folder(
                "Choose destination folder for pack files",
                cx,
                move |app, folder, cx| {
                    let label = folder.display().to_string();
                    let items = copy_items_for_pack(&details_clone, folder);
                    start_copy_pack_items(app, items, label, cx);
                },
            );
        }),
    ));

    pane = pane.child(copy_col);

    motion::slide_in_x(
        pane,
        ("packs-insp-anim", anim_key),
        16.0,
        app.state.settings.motion,
    )
}

pub fn render(
    app: &mut MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    cx: &mut Context<MistelApp>,
) -> Div {
    let mono = app.state.fonts.mono.clone();
    let scanning = app.state.library_ui.scanning;
    let loading = app.state.packs_ui.loading;
    let active_input = app.state.active_input;
    let filter_focused = active_input == Some(InputId::PacksFilter);
    let query = app.state.packs_ui.filter.value.clone();
    let selected_pack_idx = app.state.packs_ui.selected_pack_idx;
    let selected_file_idx = app.state.packs_ui.selected_file_idx;

    let packs = app
        .state
        .library_ui
        .index
        .as_ref()
        .map(|i| i.packs.clone())
        .unwrap_or_default();
    let details_opt = app.state.packs_ui.details.clone();

    let subtitle = if loading {
        "Reading pack manifest and verifying embedded files...".to_string()
    } else if let Some(d) = &details_opt {
        format!(
            "{} packs indexed | Viewing {} ({} files)",
            packs.len(),
            d.name,
            d.files.len()
        )
    } else {
        format!("{} signed or unsigned .mncp packs indexed", packs.len())
    };

    let motion_mode = app.state.settings.motion;
    let right_actions = div()
        .flex()
        .items_center()
        .gap_2()
        .child(btn_icon_spin(
            "packs-rescan",
            Icon::Refresh,
            scanning,
            if scanning { "Scanning..." } else { "Rescan" },
            BtnVariant::Secondary,
            scanning,
            p,
            dm,
            motion_mode,
            cx.listener(|this, _, _, cx| {
                this.trigger_library_scan(cx);
            }),
        ))
        .child(btn_icon(
            "packs-open-file",
            Some(Icon::Packs),
            "Open Pack File...",
            BtnVariant::Primary,
            None,
            loading,
            p,
            dm,
            &mono,
            cx.listener(|this, _, _, cx| {
                this.spawn_pick_file(
                    "Open .mncp pack file",
                    "Mistel Pack",
                    &["mncp"],
                    cx,
                    |app, path, cx| {
                        start_read_pack(app, path, None, cx);
                    },
                );
            }),
        ))
        .into_any_element();

    let visible_packs: Vec<(usize, &PackEntry)> = packs
        .iter()
        .enumerate()
        .filter(|(_, pk)| pack_matches_filter(pk, &query))
        .collect();

    let visible_files: Vec<(usize, &PackFileInfo)> = details_opt
        .as_ref()
        .map(|d| {
            d.files
                .iter()
                .enumerate()
                .filter(|(_, f)| embedded_matches_filter(f, &query))
                .collect()
        })
        .unwrap_or_default();

    let toolbar = div()
        .w_full()
        .px_6()
        .py_2p5()
        .border_b_1()
        .border_color(p.rule)
        .bg(p.paper)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(div().w(px(340.0)).min_w(px(180.0)).child(render_text_field(
            "packs-filter",
            &app.state.packs_ui.filter,
            filter_focused,
            Some(&mono),
            None,
            p,
            focus_input(cx, InputId::PacksFilter),
        )))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(tag_chip(format!("{} packs", visible_packs.len()), &mono, p))
                .when_some(details_opt.as_ref(), |d, det| {
                    d.child(tag_chip(format!("{} files", det.files.len()), &mono, p))
                }),
        );

    let mut packs_scroll = div()
        .id("packs-list-scroll")
        .max_h(px(220.0))
        .w_full()
        .overflow_y_scroll()
        .flex()
        .flex_col();

    if packs.is_empty() {
        packs_scroll = packs_scroll.child(
            div()
                .px_6()
                .py_5()
                .text_xs()
                .text_color(p.ink3)
                .child("No .mncp packs found in library folders. Click Open Pack File... to inspect a pack directly."),
        );
    } else if visible_packs.is_empty() {
        packs_scroll = packs_scroll.child(
            div()
                .px_6()
                .py_5()
                .text_xs()
                .text_color(p.ink3)
                .child("No indexed packs match the filter."),
        );
    } else {
        for (pack_idx, pack) in visible_packs {
            let (sig_fit, sig_label) = if pack.error.is_some() {
                (Fit::Bad, "Error")
            } else {
                signature_badge(&pack.signature)
            };
            let title = if pack.name.is_empty() {
                pack.path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| pack.path.display().to_string())
            } else {
                pack.name.clone()
            };
            let selected = selected_pack_idx == Some(pack_idx);
            let click_path = pack.path.clone();

            packs_scroll = packs_scroll.child(
                list_row(
                    ("pack-row", pack_idx),
                    selected,
                    p,
                    dm,
                    cx.listener(move |this, _, _, cx| {
                        start_read_pack(this, click_path.clone(), Some(pack_idx), cx);
                    }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .truncate()
                                .child(title),
                        )
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.ink3)
                                .truncate()
                                .child(pack.path.display().to_string()),
                        ),
                )
                .child(
                    div()
                        .w(px(80.0))
                        .flex_none()
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(p.ink2)
                        .child(pack.file_version.clone().unwrap_or_else(|| "-".to_string())),
                )
                .child(
                    div()
                        .w(px(64.0))
                        .flex_none()
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(p.ink2)
                        .flex()
                        .justify_end()
                        .child(pack.files.len().to_string()),
                )
                .child(
                    div()
                        .w(px(110.0))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .child(state_badge(sig_fit, sig_label, p)),
                ),
            );
        }
    }

    let files_header_label = if loading {
        "Embedded files (loading...)".to_string()
    } else if let Some(det) = &details_opt {
        format!("Embedded files - {}", det.name)
    } else {
        "Embedded files".to_string()
    };

    let mut files_scroll = div()
        .id("pack-files-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .flex()
        .flex_col();

    if let Some(err) = &app.state.packs_ui.pack_error {
        files_scroll = files_scroll.child(
            div()
                .mx_6()
                .mt_3()
                .p_3()
                .rounded(px(5.0))
                .border_1()
                .border_color(p.bad_line)
                .bg(p.bad_bg)
                .text_xs()
                .text_color(p.bad)
                .child(err.clone()),
        );
    }

    match &details_opt {
        None => {
            files_scroll = files_scroll
                .child(div().px_6().py_8().text_sm().text_color(p.ink3).child(
                "Select a pack above or click Open Pack File... to inspect embedded .mncf files.",
            ));
        }
        Some(det) => {
            if det.files.is_empty() {
                files_scroll = files_scroll.child(
                    div()
                        .px_6()
                        .py_8()
                        .text_sm()
                        .text_color(p.ink3)
                        .child("This pack contains no embedded files."),
                );
            } else if visible_files.is_empty() {
                files_scroll = files_scroll.child(
                    div()
                        .px_6()
                        .py_8()
                        .text_sm()
                        .text_color(p.ink3)
                        .child("No embedded files match the filter."),
                );
            } else {
                for (f_idx, f) in visible_files {
                    let (st_fit, st_label) = pack_file_status_badge(&f.status);
                    let game_label = f
                        .game_name
                        .as_deref()
                        .or(f.game_id.as_deref())
                        .unwrap_or("-")
                        .to_string();
                    let selected = selected_file_idx == f_idx;

                    files_scroll = files_scroll.child(
                        list_row(
                            ("pack-file-row", f_idx),
                            selected,
                            p,
                            dm,
                            cx.listener(move |this, _, _, cx| {
                                this.state.packs_ui.selected_file_idx = f_idx;
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .font_family(mono.clone())
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(p.ink)
                                        .truncate()
                                        .child(f.path.clone()),
                                )
                                .when_some(f.file_version.clone(), |d, v| {
                                    d.child(
                                        div()
                                            .font_family(mono.clone())
                                            .text_xs()
                                            .text_color(p.ink3)
                                            .child(format!("v{v}")),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .w(px(160.0))
                                .flex_none()
                                .min_w_0()
                                .text_xs()
                                .text_color(p.ink2)
                                .truncate()
                                .child(game_label),
                        )
                        .child(
                            div()
                                .w(px(96.0))
                                .flex_none()
                                .child(state_badge(st_fit, st_label, p)),
                        )
                        .child(
                            div()
                                .w(px(76.0))
                                .flex_none()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.ink3)
                                .flex()
                                .justify_end()
                                .child(format_bytes(f.size)),
                        ),
                    );
                }
            }
        }
    }

    let inspector = details_opt
        .as_ref()
        .map(|det| render_inspector(app, det, selected_file_idx, p, dm, &mono, cx));

    let main_col = div()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .h_full()
        .flex()
        .flex_col()
        .child(toolbar)
        .child(table_head(
            &[
                ("Pack", None, false),
                ("Version", Some(80.0), false),
                ("Files", Some(64.0), true),
                ("Signature", Some(110.0), true),
            ],
            p,
        ))
        .child(packs_scroll)
        .child(
            div()
                .w_full()
                .px_6()
                .py_2()
                .border_t_1()
                .border_color(p.rule)
                .bg(p.paper)
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(p.ink3)
                .child(files_header_label.to_ascii_uppercase()),
        )
        .child(table_head(
            &[
                ("Embedded File", None, false),
                ("Game", Some(160.0), false),
                ("Status", Some(96.0), false),
                ("Size", Some(76.0), true),
            ],
            p,
        ))
        .child(files_scroll);

    let insp_dragging = matches!(app.state.active_drag, Some(ResizeDrag::Inspector { .. }));
    div()
        .size_full()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .child(page_head("Packs & Kits", subtitle, Some(right_actions), p))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .flex()
                .child(main_col)
                .when_some(inspector, |d, insp| {
                    d.child(resize_handle_v(
                        "packs-insp-resize",
                        insp_dragging,
                        p,
                        cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                            this.state.active_drag = Some(ResizeDrag::Inspector {
                                start_x: f32::from(ev.position.x),
                                start_w: this.state.inspector_width,
                            });
                            cx.notify();
                        }),
                    ))
                    .child(insp)
                }),
        )
}
