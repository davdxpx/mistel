use std::path::PathBuf;

use gpui::{div, prelude::*, px, AnyElement, Context, Div, SharedString, Window};
use mistel_core::library::{FileEntry, FitState, Game, Index, VersionFit};
use mistel_runtime::library::{self, CopyItem};
use mistel_runtime::settings::{AppMode, Target};

use crate::app::MistelApp;
use crate::components::{
    btn_icon, fit_strip, inspector_shell, kv_row, list_row, page_head, resize_handle_v,
    row_line_icon, rule_box, section_head_icon, segment, state_badge, table_head, tag_chip,
    BtnVariant, Fit,
};
use crate::icons::Icon;
use crate::motion;
use crate::setup::SegmentExt;
use crate::state::{InputId, LibraryFitFilter, ResizeDrag, ScreenId, ToolsTab};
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

fn cheat_state_fit(state: FitState) -> Fit {
    match state {
        FitState::Fits => Fit::Ok,
        FitState::NeedsPort => Fit::Warn,
        FitState::StaysOff => Fit::Bad,
        FitState::NotThere => Fit::Off,
    }
}

fn version_fit_square(vf: &VersionFit) -> Fit {
    if vf.cheats.is_empty() {
        return Fit::Off;
    }
    let has_bad = vf.cheats.iter().any(|c| c.state == FitState::StaysOff);
    if has_bad {
        return Fit::Bad;
    }
    let has_port = vf.cheats.iter().any(|c| c.state == FitState::NeedsPort);
    if has_port {
        return Fit::Warn;
    }
    let all_not_there = vf.cheats.iter().all(|c| c.state == FitState::NotThere);
    if all_not_there {
        return Fit::Off;
    }
    let has_not_there = vf.cheats.iter().any(|c| c.state == FitState::NotThere);
    if has_not_there {
        Fit::Warn
    } else {
        Fit::Ok
    }
}

fn file_overall_fit(file: &FileEntry) -> (Fit, &'static str, Vec<Fit>) {
    if file.error.is_some() {
        return (Fit::Bad, "Error", Vec::new());
    }
    let build_fits: Vec<Fit> = file.fits.iter().map(version_fit_square).collect();
    if build_fits.is_empty() {
        return if file.warnings.is_empty() {
            (Fit::Off, "No builds", build_fits)
        } else {
            (Fit::Warn, "Warnings", build_fits)
        };
    }
    if build_fits.contains(&Fit::Bad) {
        (Fit::Bad, "Stays off", build_fits)
    } else if build_fits.contains(&Fit::Warn) {
        (Fit::Warn, "Needs port", build_fits)
    } else if !file.warnings.is_empty() {
        (Fit::Warn, "Warnings", build_fits)
    } else if build_fits.iter().all(|&f| f == Fit::Off) {
        (Fit::Off, "Not there", build_fits)
    } else {
        (Fit::Ok, "Fits", build_fits)
    }
}

fn find_game<'a>(idx: &'a Index, file_idx: usize, file: &FileEntry) -> Option<&'a Game> {
    idx.games.iter().find(|g| {
        g.files.contains(&file_idx) || (!file.game_id.is_empty() && g.game_id == file.game_id)
    })
}

fn file_display_name(file: &FileEntry) -> String {
    if !file.name.is_empty() {
        file.name.clone()
    } else if let Some(inner) = &file.in_pack {
        inner
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(inner)
            .to_string()
    } else {
        file.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| file.path.display().to_string())
    }
}

fn matches_filter(
    file: &FileEntry,
    game: Option<&Game>,
    query: &str,
    fit_filter: LibraryFitFilter,
    overall: Fit,
) -> bool {
    let fit_ok = match fit_filter {
        LibraryFitFilter::All => true,
        LibraryFitFilter::Ok => overall == Fit::Ok,
        LibraryFitFilter::Warn => overall == Fit::Warn,
        LibraryFitFilter::Bad => overall == Fit::Bad,
    };
    if !fit_ok {
        return false;
    }
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    let game_name = game
        .and_then(|g| g.name.as_deref())
        .or(file.game_name.as_deref())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let title_id = file.game_id.to_ascii_lowercase();
    let name = file_display_name(file).to_ascii_lowercase();
    let path_str = file.path.to_string_lossy().to_ascii_lowercase();
    let pack_inner = file
        .in_pack
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    game_name.contains(&q)
        || title_id.contains(&q)
        || name.contains(&q)
        || path_str.contains(&q)
        || pack_inner.contains(&q)
}

fn start_copy_to_target(
    app: &mut MistelApp,
    item: CopyItem,
    target_name: String,
    cx: &mut Context<MistelApp>,
) {
    if app.state.library_ui.copying {
        return;
    }
    app.state.library_ui.copying = true;
    app.state.library_ui.copy_msg = None;
    cx.notify();

    let runs = app.state.library_runs.clone();
    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { library::copy_run(&runs, &[item], &|_, _| {}) })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.library_ui.copying = false;
            match res {
                Ok(done) => {
                    let msg = if done.written > 0 {
                        format!("Copied {} file(s) to {target_name}.", done.written)
                    } else if !done.kept.is_empty() {
                        format!("Kept newer file already at {target_name}.")
                    } else if !done.others.is_empty() {
                        format!("Left existing file untouched at {target_name}.")
                    } else {
                        format!("Copy to {target_name} finished.")
                    };
                    app.state.library_ui.copy_msg = Some(msg.clone());
                    app.state.set_toast(Fit::Ok, msg);
                }
                Err(e) => {
                    let msg = format!("Copy failed: {e}");
                    app.state.library_ui.copy_msg = Some(msg.clone());
                    app.state.set_toast(Fit::Bad, msg);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn build_version_label(file: &FileEntry, game: Option<&Game>, build_id: &str) -> String {
    if let Some(b) = file
        .builds
        .iter()
        .find(|b| b.main.as_deref() == Some(build_id))
    {
        return b.version.clone();
    }
    if let Some(gv) = game
        .and_then(|g| g.versions.iter().find(|v| v.build_id == build_id))
        .filter(|gv| !gv.versions.is_empty())
    {
        return gv.versions.join(", ");
    }
    "Unknown version".to_string()
}

#[allow(clippy::too_many_arguments)]
fn render_inspector(
    app: &mut MistelApp,
    file_idx: usize,
    file: &FileEntry,
    game: Option<&Game>,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &mut Context<MistelApp>,
) -> AnyElement {
    let (overall_fit, fit_label, _) = file_overall_fit(file);
    let (sig_fit, sig_label) = signature_badge(&file.signature);
    let game_title = game
        .and_then(|g| g.name.as_deref())
        .or(file.game_name.as_deref())
        .unwrap_or("Unknown Game")
        .to_string();
    let title = file_display_name(file);
    let in_pack = file.in_pack.is_some();
    let file_path = file.path.clone();
    let file_in_pack = file.in_pack.clone();
    let copying = app.state.library_ui.copying;
    let copy_disabled = copying || file.error.is_some();
    let targets = app.state.settings.targets.clone();
    let active_input = app.state.active_input;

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
                                .child(title),
                        )
                        .child(state_badge(overall_fit, fit_label, p)),
                )
                .child(div().text_xs().text_color(p.ink2).child(game_title.clone())),
        );

    if let Some(err) = &file.error {
        pane = pane.child(
            div()
                .p_3()
                .rounded(px(5.0))
                .border_1()
                .border_color(p.bad_line)
                .bg(p.bad_bg)
                .text_xs()
                .text_color(p.bad)
                .child(err.to_string()),
        );
    }

    let mut meta_box = div()
        .flex()
        .flex_col()
        .child(section_head_icon(Some(Icon::File), "Metadata", None, p))
        .child(kv_row("Game", game_title, mono, p))
        .child(kv_row(
            "Title ID",
            if file.game_id.is_empty() {
                "-".to_string()
            } else {
                file.game_id.clone()
            },
            mono,
            p,
        ))
        .child(kv_row(
            "Version",
            file.file_version.clone().unwrap_or_else(|| "-".to_string()),
            mono,
            p,
        ))
        .child(kv_row("Cheats", file.cheats.len().to_string(), mono, p))
        .child(kv_row("Size", format_bytes(file.size), mono, p))
        .child(kv_row(
            "Source",
            if in_pack {
                "Pack entry"
            } else {
                "Standalone file"
            },
            mono,
            p,
        ))
        .child(kv_row("Path", file.path.display().to_string(), mono, p));

    if let Some(inner) = &file.in_pack {
        meta_box = meta_box.child(kv_row("In pack", inner.clone(), mono, p));
    }
    if !file.authors.is_empty() {
        meta_box = meta_box.child(kv_row("Authors", file.authors.join(", "), mono, p));
    }
    pane = pane.child(meta_box);

    if !file.warnings.is_empty() {
        let mut warn_box = div()
            .p_2p5()
            .rounded(px(5.0))
            .border_1()
            .border_color(p.warn_line)
            .bg(p.warn_bg)
            .flex()
            .flex_col()
            .gap_1();
        for w in &file.warnings {
            warn_box = warn_box.child(div().text_xs().text_color(p.warn).child(w.clone()));
        }
        pane = pane.child(warn_box);
    }

    let mut sig_box = div().flex().flex_col().gap_1p5().child(section_head_icon(
        Some(Icon::Shield),
        "Signature",
        Some(state_badge(sig_fit, sig_label, p).into_any_element()),
        p,
    ));
    if !file.key_ids.is_empty() {
        sig_box = sig_box.child(kv_row("Key IDs", file.key_ids.join(", "), mono, p));
    } else {
        sig_box = sig_box.child(
            div()
                .text_xs()
                .text_color(p.ink3)
                .child("No signing keys attached."),
        );
    }
    pane = pane.child(sig_box);

    if !file.fits.is_empty() {
        let mut fits_col = div().flex().flex_col().gap_2().child(section_head_icon(
            Some(Icon::Check),
            "Build fits",
            None,
            p,
        ));
        for vf in &file.fits {
            let ver = build_version_label(file, game, &vf.build_id);
            let cells: Vec<Fit> = vf.cheats.iter().map(|c| cheat_state_fit(c.state)).collect();
            let ok_count = vf
                .cheats
                .iter()
                .filter(|c| c.state == FitState::Fits)
                .count();
            let reasons: Vec<String> = vf
                .cheats
                .iter()
                .filter(|c| c.state != FitState::Fits && !c.reason.is_empty())
                .take(3)
                .map(|c| format!("{}: {}", c.cheat, c.reason))
                .collect();

            let mut row = rule_box(p)
                .p_2p5()
                .gap_1p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .child(ver),
                        )
                        .child(tag_chip(
                            if vf.checked { "dump" } else { "offsets" },
                            mono,
                            p,
                        )),
                )
                .child(
                    div()
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(p.ink3)
                        .child(format!("{} ({ok_count}/{})", vf.build_id, vf.cheats.len())),
                )
                .child(fit_strip(&cells, p));

            if !reasons.is_empty() {
                row = row.child(
                    div()
                        .text_xs()
                        .text_color(p.ink3)
                        .child(reasons.join(" | ")),
                );
            }
            fits_col = fits_col.child(row);
        }
        pane = pane.child(fits_col);
    }

    let editor_path = file_path.clone();
    let port_path = file_path.clone();
    let release_path = file_path.clone();
    pane = pane.child(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section_head_icon(Some(Icon::Editor), "Actions", None, p))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(btn_icon(
                        "lib-open-editor",
                        Some(Icon::Editor),
                        "Open in Editor",
                        BtnVariant::Primary,
                        None,
                        in_pack || file.error.is_some(),
                        p,
                        dm,
                        mono,
                        cx.listener(move |this, _, _, cx| {
                            this.state.open_file_in_editor(editor_path.clone());
                            cx.notify();
                        }),
                    ))
                    .child(btn_icon(
                        "lib-port-tools",
                        Some(Icon::Port),
                        "Port",
                        BtnVariant::Secondary,
                        None,
                        in_pack || file.error.is_some(),
                        p,
                        dm,
                        mono,
                        cx.listener(move |this, _, _, cx| {
                            this.state.tools_ui.port_source = Some(port_path.clone());
                            this.state.tools_ui.tab = ToolsTab::Port;
                            this.state.set_mode(AppMode::Studio);
                            this.state.go_screen(ScreenId::Tools);
                            cx.notify();
                        }),
                    ))
                    .child(btn_icon(
                        "lib-release-tools",
                        Some(Icon::Release),
                        "Release",
                        BtnVariant::Secondary,
                        None,
                        file.error.is_some(),
                        p,
                        dm,
                        mono,
                        cx.listener(move |this, _, _, cx| {
                            this.state.tools_ui.release_source = Some(release_path.clone());
                            this.state.tools_ui.tab = ToolsTab::Release;
                            this.state.set_mode(AppMode::Studio);
                            this.state.go_screen(ScreenId::Tools);
                            cx.notify();
                        }),
                    )),
            ),
    );

    let mut copy_col = div().flex().flex_col().gap_2().child(section_head_icon(
        Some(Icon::Copy),
        "Copy to target",
        None,
        p,
    ));

    if targets.is_empty() {
        copy_col = copy_col.child(
            div()
                .text_xs()
                .text_color(p.ink3)
                .child("No copy targets configured yet. Add one below."),
        );
    } else {
        let mut target_list = rule_box(p);
        for (t_idx, target) in targets.into_iter().enumerate() {
            let t_name = target.name.clone();
            let t_path = target.path.clone();
            let from = file_path.clone();
            let inner = file_in_pack.clone();
            target_list = target_list.child(row_line_icon(
                Some(Icon::Folder),
                target.name,
                target.path.display().to_string(),
                btn_icon(
                    ("lib-copy-target", t_idx),
                    Some(Icon::Copy),
                    if copying { "Copying..." } else { "Copy" },
                    BtnVariant::Secondary,
                    None,
                    copy_disabled,
                    p,
                    dm,
                    mono,
                    cx.listener(move |this, _, _, cx| {
                        let item = CopyItem {
                            from: from.clone(),
                            in_pack: inner.clone(),
                            to: t_path.clone(),
                            as_file: false,
                            keep_other: false,
                        };
                        start_copy_to_target(this, item, t_name.clone(), cx);
                    }),
                )
                .into_any_element(),
                p,
                dm,
            ));
        }
        copy_col = copy_col.child(target_list);
    }

    if let Some(msg) = &app.state.library_ui.copy_msg {
        copy_col = copy_col.child(div().text_xs().text_color(p.ink2).child(msg.clone()));
    }

    copy_col = copy_col.child(
        rule_box(p)
            .p_2p5()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(p.ink2)
                    .child("Add copy target"),
            )
            .child(render_text_field(
                "lib-target-name",
                &app.state.library_ui.target_name,
                active_input == Some(InputId::LibraryTargetName),
                None,
                None,
                p,
                focus_input(cx, InputId::LibraryTargetName),
            ))
            .child(render_text_field(
                "lib-target-path",
                &app.state.library_ui.target_path,
                active_input == Some(InputId::LibraryTargetPath),
                Some(mono),
                None,
                p,
                focus_input(cx, InputId::LibraryTargetPath),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(btn_icon(
                        "lib-pick-target-dir",
                        Some(Icon::Folder),
                        "Pick folder",
                        BtnVariant::Secondary,
                        None,
                        false,
                        p,
                        dm,
                        mono,
                        cx.listener(|this, _, _, cx| {
                            if let Some(folder) = rfd::FileDialog::new()
                                .set_title("Choose copy destination folder")
                                .pick_folder()
                            {
                                if this.state.library_ui.target_name.value.trim().is_empty() {
                                    if let Some(name) = folder.file_name().and_then(|n| n.to_str())
                                    {
                                        this.state.library_ui.target_name.set_value(name);
                                    }
                                }
                                this.state
                                    .library_ui
                                    .target_path
                                    .set_value(folder.display().to_string());
                                cx.notify();
                            }
                        }),
                    ))
                    .child(btn_icon(
                        "lib-add-target",
                        Some(Icon::Plus),
                        "Add target",
                        BtnVariant::Primary,
                        None,
                        false,
                        p,
                        dm,
                        mono,
                        cx.listener(|this, _, _, cx| {
                            let name = this.state.library_ui.target_name.value.trim().to_string();
                            let path_str =
                                this.state.library_ui.target_path.value.trim().to_string();
                            if name.is_empty() || path_str.is_empty() {
                                this.state.set_toast(
                                    Fit::Warn,
                                    "Enter both a target name and destination folder.",
                                );
                                cx.notify();
                                return;
                            }
                            this.state.settings.targets.push(Target {
                                name,
                                path: PathBuf::from(path_str),
                            });
                            this.state.library_ui.target_name.set_value("");
                            this.state.library_ui.target_path.set_value("");
                            this.state.active_input = None;
                            this.state.persist_settings();
                            this.state.set_toast(Fit::Ok, "Added copy target.");
                            cx.notify();
                        }),
                    )),
            ),
    );

    pane = pane.child(copy_col);

    motion::slide_in_x(
        pane,
        ("lib-insp-anim", file_idx),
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
    let motion_mode = app.state.settings.motion;
    let fit_filter = app.state.library_ui.fit_filter;
    let active_input = app.state.active_input;
    let search_focused = active_input == Some(InputId::LibrarySearch);
    let query = app.state.library_ui.search.value.clone();
    let selected_idx = app.state.library_ui.selected_idx;

    let subtitle = if scanning {
        "Scanning configured cheat and dump folders...".to_string()
    } else if let Some(idx) = &app.state.library_ui.index {
        format!(
            "{} files | {} games | {} packs | {} dump folders",
            idx.files.len(),
            idx.games.len(),
            idx.packs.len(),
            app.state.settings.dump_folders.len()
        )
    } else {
        format!(
            "{} cheat folders | {} dump folders",
            app.state.settings.folders.len(),
            app.state.settings.dump_folders.len()
        )
    };

    let right_actions = div()
        .flex()
        .items_center()
        .gap_2()
        .child(btn_icon(
            "lib-add-folder",
            Some(Icon::Folder),
            "Add Folder",
            BtnVariant::Secondary,
            None,
            false,
            p,
            dm,
            &mono,
            cx.listener(|this, _, _, cx| {
                if let Some(folder) = rfd::FileDialog::new()
                    .set_title("Add cheat or pack folder")
                    .pick_folder()
                {
                    if !this.state.settings.folders.contains(&folder) {
                        this.state.settings.folders.push(folder);
                        this.state.persist_settings();
                    }
                    this.trigger_library_scan(cx);
                }
            }),
        ))
        .child(btn_icon(
            "lib-add-dump",
            Some(Icon::Plus),
            "Add Dump",
            BtnVariant::Secondary,
            None,
            false,
            p,
            dm,
            &mono,
            cx.listener(|this, _, _, cx| {
                if let Some(folder) = rfd::FileDialog::new()
                    .set_title("Add game dump folder")
                    .pick_folder()
                {
                    if !this.state.settings.dump_folders.contains(&folder) {
                        this.state.settings.dump_folders.push(folder);
                        this.state.persist_settings();
                    }
                    this.trigger_library_scan(cx);
                }
            }),
        ))
        .child(btn_icon(
            "lib-rescan",
            Some(Icon::Refresh),
            if scanning { "Scanning..." } else { "Rescan" },
            BtnVariant::Primary,
            None,
            scanning,
            p,
            dm,
            &mono,
            cx.listener(|this, _, _, cx| {
                this.trigger_library_scan(cx);
            }),
        ))
        .into_any_element();

    let index_snapshot = app.state.library_ui.index.clone();
    let mut visible_rows: Vec<(usize, Fit, &'static str, Vec<Fit>)> = Vec::new();
    if let Some(idx) = &index_snapshot {
        for (file_idx, file) in idx.files.iter().enumerate() {
            let game = find_game(idx, file_idx, file);
            let (overall, label, build_fits) = file_overall_fit(file);
            if matches_filter(file, game, &query, fit_filter, overall) {
                visible_rows.push((file_idx, overall, label, build_fits));
            }
        }
    }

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
        .child(div().w(px(320.0)).min_w(px(180.0)).child(render_text_field(
            "lib-search",
            &app.state.library_ui.search,
            search_focused,
            Some(&mono),
            None,
            p,
            focus_input(cx, InputId::LibrarySearch),
        )))
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(segment(
                    "lib-fit-filter",
                    &[
                        (LibraryFitFilter::All, "All"),
                        (LibraryFitFilter::Ok, "Fits"),
                        (LibraryFitFilter::Warn, "Port"),
                        (LibraryFitFilter::Bad, "Issues"),
                    ],
                    fit_filter,
                    p,
                    motion_mode,
                    cx.listener_val(|this, val: LibraryFitFilter, _, cx| {
                        this.state.library_ui.fit_filter = val;
                        cx.notify();
                    }),
                ))
                .child(tag_chip(format!("{} shown", visible_rows.len()), &mono, p)),
        );

    let mut list_scroll = div()
        .id("lib-list-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .flex()
        .flex_col();

    if let Some(err) = &app.state.library_ui.scan_error {
        list_scroll = list_scroll.child(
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
                .child(format!("Last scan failed: {err}")),
        );
    }

    match &index_snapshot {
        None => {
            let msg = if app.state.settings.folders.is_empty() {
                "No cheat or pack folders configured. Click Add Folder to choose a folder."
            } else {
                "Library has not been scanned yet. Click Rescan to index your folders."
            };
            list_scroll =
                list_scroll.child(div().px_6().py_8().text_sm().text_color(p.ink3).child(msg));
        }
        Some(idx) => {
            if idx.files.is_empty() && idx.problems.is_empty() {
                list_scroll = list_scroll.child(
                    div()
                        .px_6()
                        .py_8()
                        .text_sm()
                        .text_color(p.ink3)
                        .child("No .mncf or .mncp files found in the configured folders."),
                );
            } else if visible_rows.is_empty() {
                list_scroll = list_scroll.child(
                    div()
                        .px_6()
                        .py_8()
                        .text_sm()
                        .text_color(p.ink3)
                        .child("No library entries match the current search or fit filter."),
                );
            } else {
                for (file_idx, overall, label, build_fits) in &visible_rows {
                    let file = &idx.files[*file_idx];
                    let game = find_game(idx, *file_idx, file);
                    let game_title = game
                        .and_then(|g| g.name.as_deref())
                        .or(file.game_name.as_deref())
                        .unwrap_or("Unknown Game")
                        .to_string();
                    let game_id = if file.game_id.is_empty() {
                        "-".to_string()
                    } else {
                        file.game_id.clone()
                    };
                    let name = file_display_name(file);
                    let path_text = if let Some(inner) = &file.in_pack {
                        format!("{} :: {inner}", file.path.display())
                    } else {
                        file.path.display().to_string()
                    };
                    let selected = selected_idx == Some(*file_idx);
                    let row_idx = *file_idx;

                    let builds_el = if build_fits.is_empty() {
                        div()
                            .font_family(mono.clone())
                            .text_xs()
                            .text_color(p.ink3)
                            .child("-")
                            .into_any_element()
                    } else {
                        fit_strip(build_fits, p).into_any_element()
                    };

                    let row = list_row(
                        ("lib-row", row_idx),
                        selected,
                        p,
                        dm,
                        cx.listener(move |this, _, _, cx| {
                            this.state.library_ui.selected_idx = Some(row_idx);
                            this.state.library_ui.copy_msg = None;
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .w(px(210.0))
                            .flex_none()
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
                                    .child(game_title),
                            )
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .text_color(p.ink3)
                                    .truncate()
                                    .child(game_id),
                            ),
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
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(p.ink)
                                            .truncate()
                                            .child(name),
                                    )
                                    .when(file.in_pack.is_some(), |d| {
                                        d.child(tag_chip("pack", &mono, p))
                                    })
                                    .when_some(file.file_version.clone(), |d, v| {
                                        d.child(tag_chip(v, &mono, p))
                                    }),
                            )
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .text_color(p.ink3)
                                    .truncate()
                                    .child(path_text),
                            ),
                    )
                    .child(
                        div()
                            .w(px(110.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .child(builds_el),
                    )
                    .child(
                        div()
                            .w(px(96.0))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .child(state_badge(*overall, *label, p)),
                    );

                    list_scroll = list_scroll.child(row);
                }
            }

            if !idx.problems.is_empty() {
                let mut probs_section =
                    div()
                        .px_6()
                        .py_4()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(section_head_icon(
                            Some(Icon::Info),
                            format!("Scan problems ({})", idx.problems.len()),
                            None,
                            p,
                        ));
                let mut probs_box = rule_box(p);
                for (p_idx, (prob_path, prob_msg)) in idx.problems.iter().enumerate() {
                    probs_box = probs_box.child(
                        div()
                            .id(("lib-prob-row", p_idx))
                            .w_full()
                            .px_3p5()
                            .py_2()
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
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .font_family(mono.clone())
                                            .text_xs()
                                            .text_color(p.ink)
                                            .truncate()
                                            .child(prob_path.display().to_string()),
                                    )
                                    .child(
                                        div().text_xs().text_color(p.bad).child(prob_msg.clone()),
                                    ),
                            )
                            .child(state_badge(Fit::Bad, "Unreadable", p)),
                    );
                }
                probs_section = probs_section.child(probs_box);
                list_scroll = list_scroll.child(probs_section);
            }
        }
    }

    let inspector = index_snapshot.as_ref().and_then(|idx| {
        let sel = selected_idx?;
        let file = idx.files.get(sel)?;
        let game = find_game(idx, sel, file);
        Some(render_inspector(app, sel, file, game, p, dm, &mono, cx))
    });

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
                ("Game", Some(210.0), false),
                ("File / Path", None, false),
                ("Builds", Some(110.0), false),
                ("Fit", Some(96.0), true),
            ],
            p,
        ))
        .child(list_scroll);

    let insp_dragging = matches!(app.state.active_drag, Some(ResizeDrag::Inspector { .. }));
    div()
        .size_full()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .child(page_head("Library", subtitle, Some(right_actions), p))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .flex()
                .child(main_col)
                .when_some(inspector, |d, insp| {
                    d.child(resize_handle_v(
                        "lib-insp-resize",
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
