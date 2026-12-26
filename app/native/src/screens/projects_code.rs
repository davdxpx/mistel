//! File Editor and Typed Patch Ops tabs for the Mistel Projects workbench.

use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use gpui::{div, prelude::*, px, Context, Div, SharedString};
use mistel_core::error::write_atomic;
use mistel_core::kit_workflows::AspectPatchDraft;
use mistel_core::profile_edit::{
    load_and_check_patches, load_runtime_profile, upsert_typed_patch_op, PatchOpDraft,
};
use mistel_runtime::studio;

use crate::app::MistelApp;
use crate::components::{
    btn_icon, copy_btn, kv_row, list_row, rule_box, section_head_icon, segment, state_badge,
    table_head, tag_chip, BtnVariant, Fit,
};
use crate::icons::Icon;
use crate::motion;
use crate::screens::projects::refresh_export_preflight;
use crate::setup::SegmentExt;
use crate::state::{InputId, ResizeDrag, WorkspaceTab};
use crate::text_input::{render_code_editor, render_text_field};
use crate::theme::{DensityMetrics, Palette};

const MAX_EDITABLE_BYTES: usize = 512 * 1024;

fn focus_input(
    cx: &Context<MistelApp>,
    id: InputId,
) -> impl Fn(&mut gpui::Window, &mut gpui::App) + 'static {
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

fn is_safe_rel_path(rel: &str) -> bool {
    let p = Path::new(rel);
    !rel.is_empty()
        && !p.is_absolute()
        && !p.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
}

fn is_non_text_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if meta.len() > MAX_EDITABLE_BYTES as u64 {
        return true;
    }
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    bytes.contains(&0) || std::str::from_utf8(&bytes).is_err()
}

fn patch_status_fit(status: &str) -> Fit {
    match status {
        "ok" | "matched" | "valid" => Fit::Ok,
        "no_dump" | "no_site" => Fit::Warn,
        _ => Fit::Bad,
    }
}

fn normalize_patch_op(raw: &str) -> &'static str {
    match raw.trim() {
        "nop" => "nop",
        "ret_const" => "ret_const",
        "mov_imm" => "mov_imm",
        "fmov_const" => "fmov_const",
        "branch_skip" => "branch_skip",
        "fps_interval" => "fps_interval",
        "fps_step" => "fps_step",
        "aspect_float" => "aspect_float",
        "drs_bound" => "drs_bound",
        "obs_anchor" => "obs_anchor",
        "engine_rule" => "engine_rule",
        _ => "nop",
    }
}

fn lang_label_for_rel(rel: &str) -> &'static str {
    let lower = rel.to_ascii_lowercase();
    if lower.ends_with(".toml") {
        "TOML"
    } else if lower.ends_with(".py") {
        "Python"
    } else if lower.ends_with(".tsv") {
        "TSV"
    } else if lower.ends_with(".md") {
        "Markdown"
    } else if lower.ends_with(".json") {
        "JSON"
    } else if lower.ends_with(".mncf") {
        "MNCF"
    } else {
        "Text"
    }
}

/// Loads a project-relative text file into `projects_ui.file_preview` and `file_editor`.
pub fn load_project_file_into_editor(app: &mut MistelApp, proj_dir: &Path, rel: &str) {
    let clean_rel = rel.replace('\\', "/");
    let full = proj_dir.join(&clean_rel);

    let text = if !is_safe_rel_path(&clean_rel) {
        format!("Refused to open unsafe relative path: {clean_rel}")
    } else {
        match std::fs::metadata(&full) {
            Ok(meta) if meta.len() > MAX_EDITABLE_BYTES as u64 => {
                format!(
                    "File {clean_rel} is {} bytes (limit is 512 KiB) and cannot be opened in the editor.",
                    meta.len()
                )
            }
            Ok(_) => match std::fs::read(&full) {
                Ok(bytes) => {
                    if bytes.contains(&0) {
                        format!(
                            "Binary file {clean_rel} ({} bytes) cannot be edited as text.",
                            bytes.len()
                        )
                    } else {
                        match String::from_utf8(bytes) {
                            Ok(s) => s.replace("\r\n", "\n"),
                            Err(_) => format!(
                                "Non-UTF-8 file {clean_rel} cannot be opened in the text editor."
                            ),
                        }
                    }
                }
                Err(e) => format!("Could not read {clean_rel}: {e}"),
            },
            Err(e) => format!("Could not read {clean_rel}: {e}"),
        }
    };

    app.state.projects_ui.open_file = Some(clean_rel);
    app.state.projects_ui.file_preview = text.clone();
    app.state.projects_ui.file_editor.set_value(text);
    app.state.projects_ui.file_editor.set_line_col(0, 0);
    app.state
        .projects_ui
        .file_editor_vscroll
        .set_offset(gpui::point(px(0.0), px(0.0)));
    app.state
        .projects_ui
        .file_editor_hscroll
        .set_offset(gpui::point(px(0.0), px(0.0)));
    app.state.projects_ui.file_dirty = false;
    app.state.projects_ui.file_external_conflict = false;
    app.state.projects_ui.file_saved_flash = false;
}

/// Saves the active project file buffer atomically, reloads the project tree, and resyncs studio state.
pub fn save_active_project_file(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    let Some(rel) = app.state.projects_ui.open_file.clone() else {
        app.state
            .set_toast(Fit::Warn, "No project file is currently open.");
        cx.notify();
        return;
    };
    let Some(proj) = app.state.projects_ui.project.clone() else {
        return;
    };

    let clean_rel = rel.replace('\\', "/");
    if !is_safe_rel_path(&clean_rel) {
        app.state
            .set_toast(Fit::Bad, format!("Refused unsafe file path: {clean_rel}"));
        cx.notify();
        return;
    }

    let pdir = PathBuf::from(&proj.project_dir);
    let full_path = pdir.join(&clean_rel);
    if !app.state.projects_ui.file_dirty && is_non_text_file(&full_path) {
        app.state.set_toast(
            Fit::Warn,
            "Binary or oversized files cannot be saved from the text editor.",
        );
        cx.notify();
        return;
    }

    let mut normalized = app
        .state
        .projects_ui
        .file_editor
        .value
        .replace("\r\n", "\n");
    if !normalized.ends_with('\n') {
        normalized.push('\n');
    }

    if let Some(parent) = full_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    if let Err(e) = write_atomic(&full_path, normalized.as_bytes()) {
        app.state
            .push_activity(Fit::Bad, "file", format!("Save {clean_rel} failed: {e}"));
        app.state
            .set_toast(Fit::Bad, format!("Could not save {clean_rel}: {e}"));
        cx.notify();
        return;
    }

    if app.state.projects_ui.file_editor.value != normalized {
        app.state
            .projects_ui
            .file_editor
            .set_value(normalized.clone());
    }
    app.state.projects_ui.file_preview = normalized;
    app.state.projects_ui.file_dirty = false;
    app.state.projects_ui.file_external_conflict = false;
    app.state.projects_ui.file_saved_flash = true;

    app.state.reload_project_tree_now();

    if matches!(
        clean_rel.as_str(),
        "mistel.toml" | "kit.toml" | "profile/runtime.toml" | "profile/patches.toml"
    ) {
        if matches!(clean_rel.as_str(), "mistel.toml" | "kit.toml") {
            if let Ok(info) = studio::open_project_with_links(&pdir, &app.state.paths.config_dir) {
                app.state.projects_ui.project = Some(info);
            }
        }
        let dump_opt = app
            .state
            .projects_ui
            .project
            .as_ref()
            .and_then(|p| p.dump.path.as_ref())
            .map(PathBuf::from)
            .or_else(|| proj.dump.path.as_ref().map(PathBuf::from));
        app.state.projects_ui.runtime_cfg = load_runtime_profile(&pdir).ok();
        app.state.projects_ui.patches_check =
            load_and_check_patches(&pdir, dump_opt.as_deref()).ok();
        refresh_export_preflight(app);
    }
    if clean_rel == "display/screen.toml" {
        if let Some(latest_proj) = app.state.projects_ui.project.clone() {
            crate::screens::projects_media::run_display_plan(app, &latest_proj);
        }
        refresh_export_preflight(app);
    }

    app.state
        .push_activity(Fit::Ok, "file", format!("Saved {clean_rel}"));
    app.state.set_toast(Fit::Ok, format!("Saved {clean_rel}."));
    cx.notify();

    cx.spawn(async move |this, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(1400))
            .await;
        let _ = this.update(cx, |app, cx| {
            if app.state.projects_ui.file_saved_flash {
                app.state.projects_ui.file_saved_flash = false;
                cx.notify();
            }
        });
    })
    .detach();
}

/// Renders the live Project File Editor tab with conflict banner, stats, and Save/Revert actions.
pub fn render_tab_file(
    app: &MistelApp,
    proj: &studio::StudioProjectInfo,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &Context<MistelApp>,
) -> Div {
    let rel = app
        .state
        .projects_ui
        .open_file
        .clone()
        .unwrap_or_else(|| "mistel.toml".to_string());
    let pdir = PathBuf::from(&proj.project_dir);
    let full = pdir.join(&rel);
    let full_copy = full.display().to_string();
    let is_mncf = rel.to_ascii_lowercase().ends_with(".mncf");
    let dirty = app.state.projects_ui.file_dirty;
    let saved_flash = app.state.projects_ui.file_saved_flash;
    let conflict = app.state.projects_ui.file_external_conflict;
    let motion_mode = app.state.settings.motion;
    let copied_tag = app.state.copied_tag.as_deref();
    let has_open_file = app.state.projects_ui.open_file.is_some();

    let editor_text = &app.state.projects_ui.file_editor.value;
    let byte_len = editor_text.len();
    let line_count = if editor_text.is_empty() {
        0
    } else {
        editor_text.lines().count().max(1)
    };
    let stats_chip = tag_chip(format!("{line_count} lines | {byte_len} B"), mono, p);

    let open_rel_editor = full.clone();
    let pdir_revert = pdir.clone();
    let rel_revert = rel.clone();
    let pdir_reload = pdir;
    let rel_reload = rel.clone();

    let mut left_meta = div()
        .min_w_0()
        .flex_1()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_family(mono.clone())
                .text_xs()
                .text_color(p.ink)
                .child(rel),
        )
        .child(stats_chip);

    if dirty {
        left_meta = left_meta.child(state_badge(Fit::Warn, "Unsaved", p));
    } else if saved_flash {
        left_meta = left_meta.child(state_badge(Fit::Ok, "Saved", p));
    }

    let toolbar = div()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(p.rule)
        .bg(p.wash)
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .child(left_meta)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(copy_btn(
                    "copy-proj-file-path",
                    "copy-proj-file-path",
                    copied_tag,
                    "Copy Path",
                    p,
                    dm,
                    motion_mode,
                    cx.listener(move |this, _, _, cx| {
                        this.trigger_copy_feedback("copy-proj-file-path", full_copy.clone(), cx);
                    }),
                ))
                .when(is_mncf, |d| {
                    d.child(btn_icon(
                        "proj-open-in-editor",
                        Some(Icon::Editor),
                        "Open in Cheat Editor",
                        BtnVariant::Secondary,
                        None,
                        false,
                        p,
                        dm,
                        mono,
                        cx.listener(move |this, _, _, cx| {
                            this.state.open_file_in_editor(open_rel_editor.clone());
                            cx.notify();
                        }),
                    ))
                })
                .child(btn_icon(
                    "proj-revert-file",
                    Some(Icon::Refresh),
                    "Revert",
                    BtnVariant::Secondary,
                    None,
                    !dirty,
                    p,
                    dm,
                    mono,
                    cx.listener(move |this, _, _, cx| {
                        load_project_file_into_editor(this, &pdir_revert, &rel_revert);
                        this.state
                            .set_toast(Fit::Ok, format!("Reverted {rel_revert}."));
                        cx.notify();
                    }),
                ))
                .child(btn_icon(
                    "proj-save-file",
                    Some(Icon::Save),
                    "Save",
                    BtnVariant::Primary,
                    Some("Ctrl+S"),
                    !has_open_file,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        save_active_project_file(this, cx);
                    }),
                )),
        );

    let conflict_banner = conflict.then(|| {
        let banner = div()
            .px_4()
            .py_2p5()
            .border_b_1()
            .border_color(p.warn_line)
            .bg(p.warn_bg)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .child(state_badge(Fit::Warn, "Disk Conflict", p))
                    .child(
                        div().text_xs().text_color(p.warn).child(
                            "This file changed on disk while your buffer had unsaved edits.",
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(btn_icon(
                        "proj-conflict-reload",
                        Some(Icon::Refresh),
                        "Reload from disk",
                        BtnVariant::Secondary,
                        None,
                        false,
                        p,
                        dm,
                        mono,
                        cx.listener(move |this, _, _, cx| {
                            load_project_file_into_editor(this, &pdir_reload, &rel_reload);
                            this.state
                                .set_toast(Fit::Ok, format!("Reloaded {rel_reload} from disk."));
                            cx.notify();
                        }),
                    ))
                    .child(btn_icon(
                        "proj-conflict-keep",
                        Some(Icon::Check),
                        "Keep my edits",
                        BtnVariant::Primary,
                        None,
                        false,
                        p,
                        dm,
                        mono,
                        cx.listener(|this, _, _, cx| {
                            this.state.projects_ui.file_external_conflict = false;
                            cx.notify();
                        }),
                    )),
            );

        motion::reveal(
            div().id("proj-file-conflict-box").child(banner),
            "proj-file-conflict-anim",
            motion_mode,
        )
    });

    let lang = lang_label_for_rel(&full.to_string_lossy());
    let entity_click = cx.entity().downgrade();
    let entity_wheel = cx.entity().downgrade();
    let entity_vdrag = cx.entity().downgrade();
    let entity_hdrag = cx.entity().downgrade();
    let dragging_v = matches!(app.state.active_drag, Some(ResizeDrag::ScrollbarV { .. }));
    let dragging_h = matches!(app.state.active_drag, Some(ResizeDrag::ScrollbarH { .. }));
    let editor_view = render_code_editor(
        "proj-file-editor",
        &app.state.projects_ui.file_editor,
        app.state.active_input == Some(InputId::ProjectsFileEditor),
        mono,
        lang,
        p,
        &app.state.projects_ui.file_editor_vscroll,
        &app.state.projects_ui.file_editor_hscroll,
        dragging_v,
        dragging_h,
        move |line, col, window, cx| {
            let _ = entity_click.update(cx, |this, cx| {
                let focus = this.focus_handle.clone();
                window.focus(&focus, cx);
                this.state.active_input = Some(InputId::ProjectsFileEditor);
                this.state.projects_ui.file_editor.set_line_col(line, col);
                this.state.reset_caret_blink();
                cx.notify();
            });
        },
        move |cx| {
            let _ = entity_wheel.update(cx, |_, cx| {
                cx.notify();
            });
        },
        move |start_mouse_y, start_scroll_y, max_y, travel, _, cx| {
            let _ = entity_vdrag.update(cx, |this, cx| {
                let handle = this.state.projects_ui.file_editor_vscroll.clone();
                this.state.active_drag = Some(ResizeDrag::ScrollbarV {
                    handle,
                    start_mouse_y,
                    start_scroll_y,
                    max_y,
                    travel,
                });
                cx.notify();
            });
        },
        move |start_mouse_x, start_scroll_x, max_x, travel, _, cx| {
            let _ = entity_hdrag.update(cx, |this, cx| {
                let handle = this.state.projects_ui.file_editor_hscroll.clone();
                this.state.active_drag = Some(ResizeDrag::ScrollbarH {
                    handle,
                    start_mouse_x,
                    start_scroll_x,
                    max_x,
                    travel,
                });
                cx.notify();
            });
        },
    );

    div()
        .size_full()
        .min_h_0()
        .flex()
        .flex_col()
        .child(toolbar)
        .when_some(conflict_banner, |d, banner| d.child(banner))
        .child(div().flex_1().min_h_0().w_full().child(editor_view))
}

/// Renders the Typed Patch Ops (`profile/patches.toml`) verification, builder, and inspector tab.
pub fn render_tab_patches(
    app: &MistelApp,
    proj: &studio::StudioProjectInfo,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &Context<MistelApp>,
) -> Div {
    let pdir = PathBuf::from(&proj.project_dir);
    let dump_opt = proj.dump.path.as_ref().map(PathBuf::from);
    let check = app.state.projects_ui.patches_check.as_ref();
    let add_open = app.state.projects_ui.patch_add_open;
    let motion_mode = app.state.settings.motion;
    let selected_idx = app.state.projects_ui.selected_patch_idx;

    let active_op = normalize_patch_op(&app.state.projects_ui.patch_op_kind);

    let pdir_check = pdir.clone();
    let dump_check = dump_opt.clone();
    let pdir_edit = pdir.clone();
    let pdir_add = pdir;
    let dump_add = dump_opt;

    let header_actions = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(btn_icon(
            "proj-check-patches",
            Some(Icon::Check),
            "Check patches.toml",
            BtnVariant::Primary,
            None,
            false,
            p,
            dm,
            mono,
            cx.listener(move |this, _, _, cx| {
                match load_and_check_patches(&pdir_check, dump_check.as_deref()) {
                    Ok(rep) => {
                        let count = rep.items.len();
                        this.state.push_activity(
                            if rep.valid { Fit::Ok } else { Fit::Warn },
                            "patches",
                            format!("{count} patch rule(s) checked"),
                        );
                        if this
                            .state
                            .projects_ui
                            .selected_patch_idx
                            .is_some_and(|idx| idx >= count)
                        {
                            this.state.projects_ui.selected_patch_idx = None;
                        }
                        this.state.projects_ui.patches_check = Some(rep);
                    }
                    Err(e) => {
                        this.state.set_toast(Fit::Bad, e.to_string());
                    }
                }
                cx.notify();
            }),
        ))
        .child(btn_icon(
            "proj-patch-add-toggle",
            Some(if add_open { Icon::WinClose } else { Icon::Plus }),
            if add_open { "Cancel" } else { "Add Patch Op" },
            BtnVariant::Secondary,
            None,
            false,
            p,
            dm,
            mono,
            cx.listener(|this, _, _, cx| {
                this.state.projects_ui.patch_add_open = !this.state.projects_ui.patch_add_open;
                cx.notify();
            }),
        ))
        .child(btn_icon(
            "proj-patch-edit-toml",
            Some(Icon::Editor),
            "Edit patches.toml",
            BtnVariant::Secondary,
            None,
            false,
            p,
            dm,
            mono,
            cx.listener(move |this, _, _, cx| {
                this.state.projects_ui.workspace_tab = WorkspaceTab::FilePreview;
                load_project_file_into_editor(this, &pdir_edit, "profile/patches.toml");
                cx.notify();
            }),
        ));

    let mut body = div()
        .id("proj-patches-scroll")
        .size_full()
        .min_h_0()
        .overflow_y_scroll()
        .p_5()
        .flex()
        .flex_col()
        .gap_4()
        .child(header_actions);

    if let Some(rep) = check {
        let strip = rule_box(p).px_4().py_2p5().gap_2().child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().text_xs().text_color(p.ink3).child("Typed Ops"))
                        .child(tag_chip(rep.typed_op_count.to_string(), mono, p))
                        .child(div().text_xs().text_color(p.ink3).child("Raw Cuts"))
                        .child(tag_chip(rep.raw_cut_count.to_string(), mono, p))
                        .child(div().text_xs().text_color(p.ink3).child("Matched"))
                        .child(tag_chip(rep.matched_count.to_string(), mono, p))
                        .child(div().text_xs().text_color(p.ink3).child("Failed"))
                        .child(tag_chip(rep.failed_count.to_string(), mono, p))
                        .child(div().text_xs().text_color(p.ink3).child("Conflicts"))
                        .child(tag_chip(rep.conflict_count.to_string(), mono, p)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().text_xs().text_color(p.ink3).child("Dump Checked"))
                        .child(state_badge(
                            if rep.dump_checked { Fit::Ok } else { Fit::Off },
                            if rep.dump_checked { "Yes" } else { "No" },
                            p,
                        )),
                ),
        );
        body = body.child(strip);

        if let Some(err) = &rep.parse_error {
            body = body.child(
                rule_box(p)
                    .px_4()
                    .py_2p5()
                    .gap_1p5()
                    .border_color(p.bad_line)
                    .bg(p.bad_bg)
                    .child(state_badge(Fit::Bad, "Parse Error", p))
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_xs()
                            .text_color(p.bad)
                            .child(err.clone()),
                    ),
            );
        }
    }

    if add_open {
        let form = rule_box(p)
            .p_4()
            .gap_3()
            .child(section_head_icon(
                Some(Icon::Plus),
                "Add Typed Patch Op (patch-ops/1)",
                None,
                p,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(div().text_xs().text_color(p.ink3).child("Op Kind"))
                    .child(segment(
                        "patch-op-kind-seg",
                        &[
                            ("nop", "nop"),
                            ("ret_const", "ret_const"),
                            ("mov_imm", "mov_imm"),
                            ("branch_skip", "branch_skip"),
                            ("fps_interval", "fps_interval"),
                            ("aspect_float", "aspect_float"),
                            ("obs_anchor", "obs_anchor"),
                        ],
                        active_op,
                        p,
                        motion_mode,
                        cx.listener_val(|this, val: &'static str, _, cx| {
                            this.state.projects_ui.patch_op_kind = val.to_string();
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(180.0))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.ink3).child("Rule ID"))
                            .child(render_text_field(
                                "patch-id-fld",
                                &app.state.projects_ui.patch_id,
                                app.state.active_input == Some(InputId::ProjectsPatchId),
                                Some(mono),
                                None,
                                p,
                                focus_input(cx, InputId::ProjectsPatchId),
                            )),
                    )
                    .child(
                        div()
                            .w(px(140.0))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.ink3).child("Module"))
                            .child(render_text_field(
                                "patch-module-fld",
                                &app.state.projects_ui.patch_module,
                                app.state.active_input == Some(InputId::ProjectsPatchModule),
                                Some(mono),
                                None,
                                p,
                                focus_input(cx, InputId::ProjectsPatchModule),
                            )),
                    )
                    .child(
                        div()
                            .w(px(160.0))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.ink3).child("Site Offset"))
                            .child(render_text_field(
                                "patch-offset-fld",
                                &app.state.projects_ui.patch_offset,
                                app.state.active_input == Some(InputId::ProjectsPatchOffset),
                                Some(mono),
                                None,
                                p,
                                focus_input(cx, InputId::ProjectsPatchOffset),
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(180.0))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.ink3).child("Builds (CSV)"))
                            .child(render_text_field(
                                "patch-builds-fld",
                                &app.state.projects_ui.patch_builds,
                                app.state.active_input == Some(InputId::ProjectsPatchBuilds),
                                Some(mono),
                                None,
                                p,
                                focus_input(cx, InputId::ProjectsPatchBuilds),
                            )),
                    ),
            )
            .when(active_op == "aspect_float", |d| {
                let f_val: &'static str = match app.state.projects_ui.patch_aspect_formula.as_str()
                {
                    "inv_ratio" => "inv_ratio",
                    "width_px" => "width_px",
                    "height_px" => "height_px",
                    _ => "ratio",
                };
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().text_xs().text_color(p.ink3).child("Aspect Formula"))
                        .child(segment(
                            "patch-aspect-formula-seg",
                            &[
                                ("ratio", "ratio"),
                                ("inv_ratio", "inv_ratio"),
                                ("width_px", "width_px"),
                                ("height_px", "height_px"),
                            ],
                            f_val,
                            p,
                            motion_mode,
                            cx.listener_val(|this, val: &'static str, _, cx| {
                                this.state.projects_ui.patch_aspect_formula = val.to_string();
                                cx.notify();
                            }),
                        )),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.0))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.ink3).child("Expect Hex Bytes"))
                            .child(render_text_field(
                                "patch-expect-fld",
                                &app.state.projects_ui.patch_expect,
                                app.state.active_input == Some(InputId::ProjectsPatchExpect),
                                Some(mono),
                                None,
                                p,
                                focus_input(cx, InputId::ProjectsPatchExpect),
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.0))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.ink3).child("Note (optional)"))
                            .child(render_text_field(
                                "patch-note-fld",
                                &app.state.projects_ui.patch_note,
                                app.state.active_input == Some(InputId::ProjectsPatchNote),
                                None,
                                None,
                                p,
                                focus_input(cx, InputId::ProjectsPatchNote),
                            )),
                    ),
            )
            .child(div().flex().justify_end().gap_2().child(btn_icon(
                "patch-append-verify",
                Some(Icon::Check),
                "Append & Verify",
                BtnVariant::Primary,
                None,
                false,
                p,
                dm,
                mono,
                cx.listener(move |this, _, _, cx| {
                    let id = this.state.projects_ui.patch_id.value.trim().to_string();
                    let module_raw = this.state.projects_ui.patch_module.value.trim();
                    let module = if module_raw.is_empty() {
                        "main".to_string()
                    } else {
                        module_raw.to_string()
                    };
                    let offset_raw = this.state.projects_ui.patch_offset.value.trim();
                    let expect = this.state.projects_ui.patch_expect.value.trim().to_string();
                    let _note = this.state.projects_ui.patch_note.value.trim().to_string();

                    if id.is_empty() {
                        this.state
                            .set_toast(Fit::Warn, "Rule ID must not be empty.");
                        cx.notify();
                        return;
                    }
                    let hex_part = offset_raw
                        .strip_prefix("0x")
                        .or_else(|| offset_raw.strip_prefix("0X"))
                        .unwrap_or(offset_raw);
                    let Ok(offset_val) = u64::from_str_radix(hex_part, 16) else {
                        this.state.set_toast(
                            Fit::Bad,
                            "Site offset must be a valid hex address (e.g. 0x112691C).",
                        );
                        cx.notify();
                        return;
                    };
                    if expect.is_empty() {
                        this.state.set_toast(
                            Fit::Warn,
                            "Expect hex bytes must not be empty (e.g. 1F 20 03 D5).",
                        );
                        cx.notify();
                        return;
                    }

                    let op_kind = normalize_patch_op(&this.state.projects_ui.patch_op_kind);
                    let builds: Vec<String> = this
                        .state
                        .projects_ui
                        .patch_builds
                        .value
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect();
                    let formula = this.state.projects_ui.patch_aspect_formula.clone();

                    let res = if op_kind == "aspect_float" {
                        let draft = AspectPatchDraft {
                            id: Some(id.clone()),
                            module: module.clone(),
                            offset: offset_val,
                            formula,
                            builds,
                            when: None,
                            expect_hex: (!expect.is_empty()).then_some(expect),
                        };
                        studio::save_aspect_patch(&pdir_add, &draft, dump_add.as_deref()).and_then(
                            |ar| {
                                ar.patch_check.ok_or_else(|| {
                                    mistel_core::Error::Value(
                                        "aspect patch saved without check report".into(),
                                    )
                                })
                            },
                        )
                    } else {
                        let draft = PatchOpDraft {
                            id: Some(id.clone()),
                            op: op_kind.to_string(),
                            module: module.clone(),
                            offset: offset_val,
                            builds,
                            when: None,
                            expect_hex: (!expect.is_empty()).then_some(expect),
                            params: std::collections::BTreeMap::new(),
                        };
                        upsert_typed_patch_op(&pdir_add, &draft, dump_add.as_deref())
                    };

                    match res {
                        Ok(rep) => {
                            let new_sel = rep.typed_op_count.checked_sub(1);
                            let valid = rep.valid;
                            let total = rep.items.len();
                            this.state.projects_ui.patches_check = Some(rep);
                            this.state.projects_ui.selected_patch_idx = new_sel;
                            this.state.projects_ui.patch_id.set_value("");
                            this.state.projects_ui.patch_module.set_value("main");
                            this.state.projects_ui.patch_offset.set_value("");
                            this.state.projects_ui.patch_builds.set_value("");
                            this.state.projects_ui.patch_expect.set_value("");
                            this.state.projects_ui.patch_note.set_value("");
                            this.state.projects_ui.patch_add_open = false;
                            this.state.reload_project_tree_now();
                            refresh_export_preflight(this);
                            let msg =
                                format!("Saved {op_kind} rule '{id}' ({total} rule(s) total).");
                            this.state.push_activity(
                                if valid { Fit::Ok } else { Fit::Warn },
                                "patches",
                                msg.clone(),
                            );
                            this.state
                                .set_toast(if valid { Fit::Ok } else { Fit::Warn }, msg);
                        }
                        Err(e) => {
                            this.state.push_activity(Fit::Bad, "patches", e.to_string());
                            this.state.set_toast(Fit::Bad, e.to_string());
                        }
                    }
                    cx.notify();
                }),
            )));

        body = body.child(motion::reveal(
            div().id("patch-add-form-box").child(form),
            "patch-add-form-anim",
            motion_mode,
        ));
    }

    if let Some(rep) = check {
        if rep.items.is_empty() {
            if rep.parse_error.is_none() {
                body = body.child(rule_box(p).p_4().child(
                    div().text_xs().text_color(p.ink3).child(
                        "No typed ops or raw cuts defined in profile/patches.toml yet. Click Add Patch Op above to append one.",
                    ),
                ));
            }
        } else {
            let mut table = rule_box(p).overflow_hidden().child(table_head(
                &[
                    ("Rule / ID", None, false),
                    ("Op", Some(120.0), false),
                    ("Module", Some(96.0), false),
                    ("Site", Some(180.0), false),
                    ("Status", Some(140.0), false),
                ],
                p,
            ));

            for (i, item) in rep.items.iter().enumerate() {
                let is_sel = selected_idx == Some(i);
                let label = item
                    .id
                    .clone()
                    .unwrap_or_else(|| format!("{} #{}", item.kind, i + 1));
                let fit = patch_status_fit(&item.status);
                table = table.child(
                    list_row(
                        ("patch-rule-row", i),
                        is_sel,
                        p,
                        dm,
                        cx.listener(move |this, _, _, cx| {
                            this.state.projects_ui.selected_patch_idx = Some(i);
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(mono.clone())
                            .text_xs()
                            .text_color(p.ink)
                            .child(label),
                    )
                    .child(
                        div()
                            .w(px(120.0))
                            .flex_none()
                            .truncate()
                            .font_family(mono.clone())
                            .text_xs()
                            .text_color(p.ink2)
                            .child(item.op_name.clone()),
                    )
                    .child(
                        div()
                            .w(px(96.0))
                            .flex_none()
                            .truncate()
                            .font_family(mono.clone())
                            .text_xs()
                            .text_color(p.ink2)
                            .child(item.module.clone()),
                    )
                    .child(
                        div()
                            .w(px(180.0))
                            .flex_none()
                            .truncate()
                            .font_family(mono.clone())
                            .text_xs()
                            .text_color(p.ink2)
                            .child(item.site_desc.clone()),
                    )
                    .child(div().w(px(140.0)).flex_none().child(state_badge(
                        fit,
                        item.status.clone(),
                        p,
                    ))),
                );
            }
            body = body.child(table);

            if let Some(sel_item) = selected_idx.and_then(|idx| rep.items.get(idx)) {
                let sel_fit = patch_status_fit(&sel_item.status);
                let sel_title = sel_item
                    .id
                    .as_deref()
                    .unwrap_or(sel_item.op_name.as_str())
                    .to_string();
                let resolved_str = sel_item
                    .resolved_offset
                    .map(|off| format!("0x{off:X}"))
                    .unwrap_or_else(|| "-".to_string());
                let expected_str = sel_item
                    .expected_hex
                    .clone()
                    .unwrap_or_else(|| "-".to_string());
                let actual_str = sel_item
                    .actual_hex
                    .clone()
                    .unwrap_or_else(|| "-".to_string());

                let insp = rule_box(p)
                    .p_4()
                    .gap_1p5()
                    .child(section_head_icon(
                        Some(Icon::Info),
                        format!("Patch Inspector: {sel_title}"),
                        Some(state_badge(sel_fit, sel_item.status.clone(), p).into_any_element()),
                        p,
                    ))
                    .child(kv_row(
                        "Kind / Op",
                        format!("{} / {}", sel_item.kind, sel_item.op_name),
                        mono,
                        p,
                    ))
                    .child(kv_row("Module", sel_item.module.clone(), mono, p))
                    .child(kv_row("Site", sel_item.site_desc.clone(), mono, p))
                    .child(kv_row("resolved_offset", resolved_str, mono, p))
                    .child(kv_row("expected_hex", expected_str, mono, p))
                    .child(kv_row("actual_hex", actual_str, mono, p))
                    .child(
                        div()
                            .pt_1p5()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(div().text_xs().text_color(p.ink3).child("detail"))
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .text_color(p.ink2)
                                    .child(sel_item.detail.clone()),
                            ),
                    );
                body = body.child(insp);
            }
        }
    } else {
        body = body.child(rule_box(p).p_4().child(
            div().text_xs().text_color(p.ink3).child(
                "Click 'Check patches.toml' above to parse profile/patches.toml and inspect rules against the linked dump.",
            ),
        ));
    }

    div().size_full().min_h_0().flex().flex_col().child(body)
}
