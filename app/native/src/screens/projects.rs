//! Universal Studio Workbench: Project Hub + Resizable 3-Pane IDE with Live File Watcher.

use std::path::{Path, PathBuf};

use gpui::{div, prelude::*, px, AnyElement, Context, Div, SharedString};
use mistel_core::dump_link::DumpLinkState;
use mistel_core::keystore::Keys;
use mistel_core::kit_workflows::FpsConfigDoc;
use mistel_core::profile_edit::{
    compile_runtime_profile, load_and_check_patches, load_runtime_profile, save_runtime_profile,
};
use mistel_core::project::{ensure_output_outside_project, validate_project_tree};
use mistel_core::recomp::{load_recomp_env, recomp_next};
use mistel_runtime::engines::EngineSupport;
use mistel_runtime::studio;

use crate::app::MistelApp;
use crate::components::{
    btn_icon, btn_icon_spin, copy_btn, engine_icon, inspector_shell, kv_row, list_row, page_head,
    resize_handle_v, row_line_icon, rule_box, section_head_icon, segment, state_badge, tag_chip,
    BtnVariant, Fit,
};
use crate::icons::{icon, Icon};
use crate::motion;
use crate::setup::SegmentExt;
use crate::state::{
    AppDialog, ExportPreflight, InputId, ProjectDialogKind, ResizeDrag, ScreenId, ToolsTab,
    WorkspaceTab,
};
use crate::text_input::render_text_field;
use crate::theme::{DensityMetrics, Palette};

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

pub fn render(
    app: &mut MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    cx: &mut Context<MistelApp>,
) -> Div {
    if app.state.projects_ui.project.is_none() {
        return render_project_hub(app, p, dm, cx);
    }
    render_workbench(app, p, dm, cx)
}

fn render_project_hub(
    app: &mut MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    cx: &mut Context<MistelApp>,
) -> Div {
    let mono = app.state.fonts.mono.clone();
    let recents = app.state.projects_ui.recent_projects.clone();

    let actions = div()
        .flex()
        .items_center()
        .gap_2()
        .child(btn_icon(
            "hub-open-proj",
            Some(Icon::Folder),
            "Open Project...",
            BtnVariant::Secondary,
            None,
            false,
            p,
            dm,
            &mono,
            cx.listener(|this, _, _, cx| {
                this.spawn_pick_folder("Open Mistel project folder", cx, |app, folder, cx| {
                    open_project_folder(app, folder, cx);
                });
            }),
        ))
        .child(btn_icon(
            "hub-new-proj",
            Some(Icon::Plus),
            "New Project",
            BtnVariant::Primary,
            None,
            false,
            p,
            dm,
            &mono,
            cx.listener(|this, _, _, cx| {
                this.state.projects_ui.new_proj_step = 0;
                this.state.open_dialog(AppDialog::NewProject);
                cx.notify();
            }),
        ));

    let mut body = div()
        .id("hub-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .p_6()
        .flex()
        .flex_col()
        .gap_6();

    // Active engines overview (with official Peanuts Native emblem)
    let mut eng_list = rule_box(p);
    for (idx, eng) in app.state.engines.iter().enumerate() {
        let implemented = eng.support != EngineSupport::Preview;
        let sub = format!(
            "{} -> {} | Output: {}",
            eng.source_platform, eng.target_platform, eng.artifact_format
        );
        let right = if implemented {
            state_badge(
                if eng.connected { Fit::Ok } else { Fit::Warn },
                if eng.connected { "Ready" } else { "Available" },
                p,
            )
            .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(icon(Icon::Lock, 12.0, p.ink3))
                .child(tag_chip("Coming soon", &mono, p))
                .into_any_element()
        };
        let _ = idx;
        eng_list = eng_list.child(div().opacity(if implemented { 1.0 } else { 0.48 }).child(
            row_line_icon(
                Some(engine_icon(&eng.id)),
                eng.name.clone(),
                sub,
                right,
                p,
                dm,
            ),
        ));
    }

    let mut recent_section = div().flex().flex_col().gap_2().child(section_head_icon(
        Some(Icon::FolderTree),
        "Recent Projects",
        None,
        p,
    ));

    if recents.is_empty() {
        recent_section = recent_section.child(
            rule_box(p)
                .p_4()
                .gap_1p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .child("No project opened yet"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.ink2)
                        .child("Start with New Project to choose an engine and inspect a dump, or Open Project to attach Mistel's live file watcher to an existing workspace."),
                ),
        );
    } else {
        let mut rbox = rule_box(p);
        for (idx, path) in recents.into_iter().enumerate() {
            let open_p = path.clone();
            let title = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Project")
                .to_string();
            rbox = rbox.child(
                list_row(
                    ("recent-proj", idx),
                    false,
                    p,
                    dm,
                    cx.listener(move |this, _, _, cx| {
                        open_project_folder(this, open_p.clone(), cx);
                    }),
                )
                .child(icon(Icon::Folder, 14.0, p.ink2))
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .child(title),
                )
                .child(
                    div()
                        .flex_1()
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(p.ink3)
                        .child(path.display().to_string()),
                ),
            );
        }
        recent_section = recent_section.child(rbox);
    }

    body = body.child(recent_section).child(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section_head_icon(
                Some(Icon::EnginePeanuts),
                "Supported Target Runtimes",
                None,
                p,
            ))
            .child(eng_list),
    );

    div()
        .size_full()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .child(page_head(
            "Projects",
            "Open a workspace or initialize a new project with live external-change tracking.",
            Some(actions.into_any_element()),
            p,
        ))
        .child(body)
}

fn render_workbench(
    app: &mut MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    cx: &mut Context<MistelApp>,
) -> Div {
    let mono = app.state.fonts.mono.clone();
    let motion_mode = app.state.settings.motion;
    let proj = app
        .state
        .projects_ui
        .project
        .clone()
        .expect("project checked above");

    let release_open = app.state.projects_ui.release_studio_open;
    let top_bar = render_workspace_bar(app, &proj, p, dm, &mono, cx);
    let center_pane = render_center_pane(app, &proj, p, dm, &mono, motion_mode, cx);

    let insp_dragging = matches!(app.state.active_drag, Some(ResizeDrag::Inspector { .. }));
    let right_handle = resize_handle_v(
        "proj-insp-resize",
        insp_dragging,
        p,
        cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
            this.state.active_drag = Some(ResizeDrag::Inspector {
                start_x: f32::from(ev.position.x),
                start_w: this.state.inspector_width,
            });
            cx.notify();
        }),
    );
    let right_inspector = render_project_inspector(app, &proj, p, dm, &mono, cx);

    let mut body = div().flex_1().min_h_0().min_w_0().w_full().flex();

    if !release_open {
        let left_explorer = render_file_explorer(app, &proj, p, dm, &mono, cx);
        let exp_dragging = matches!(app.state.active_drag, Some(ResizeDrag::Explorer { .. }));
        let left_handle = resize_handle_v(
            "proj-exp-resize",
            exp_dragging,
            p,
            cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                this.state.active_drag = Some(ResizeDrag::Explorer {
                    start_x: f32::from(ev.position.x),
                    start_w: this.state.explorer_width,
                });
                cx.notify();
            }),
        );
        body = body.child(left_explorer).child(left_handle);
    }

    div()
        .size_full()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .child(top_bar)
        .child(
            body.child(center_pane)
                .child(right_handle)
                .child(right_inspector),
        )
}

fn render_workspace_bar(
    app: &MistelApp,
    proj: &studio::StudioProjectInfo,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &Context<MistelApp>,
) -> Div {
    let watching = app.state.watcher_active;
    let dump_ok = proj.dump.state == DumpLinkState::Linked;
    let busy = app.state.projects_ui.busy || app.state.projects_ui.export_busy;
    let motion_mode = app.state.settings.motion;
    let on_release = app.state.projects_ui.release_studio_open;

    div()
        .w_full()
        .h(px(46.0))
        .px_4()
        .border_b_1()
        .border_color(p.rule)
        .bg(p.wash)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2p5()
                .min_w_0()
                .child(icon(engine_icon(&proj.engine), 18.0, p.ink))
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.ink)
                        .child(proj.name.clone()),
                )
                .child(tag_chip(proj.title_id.clone(), mono, p))
                .child(state_badge(
                    if dump_ok { Fit::Ok } else { Fit::Warn },
                    if dump_ok {
                        "Dump linked"
                    } else {
                        "Dump missing"
                    },
                    p,
                ))
                .when(busy, |d| {
                    d.child(btn_icon_spin(
                        "wb-busy-ind",
                        Icon::Refresh,
                        true,
                        "Running...",
                        BtnVariant::Ghost,
                        true,
                        p,
                        dm,
                        motion_mode,
                        |_, _, _| {},
                    ))
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .id("wb-watch-toggle")
                        .px_2p5()
                        .h(px(26.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(p.rule2)
                        .bg(p.paper)
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .cursor_pointer()
                        .hover(|s| s.bg(p.sel))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.watcher_active = !this.state.watcher_active;
                            cx.notify();
                        }))
                        .child(div().size(px(7.0)).rounded(px(4.0)).bg(if watching {
                            p.cell_ok
                        } else {
                            p.cell_off
                        }))
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.ink2)
                                .child(if watching { "Live watch" } else { "Paused" }),
                        ),
                )
                .child(btn_icon(
                    "wb-dlg-survey",
                    Some(Icon::Search),
                    "Survey",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        this.state
                            .open_dialog(AppDialog::ProjectAction(ProjectDialogKind::SurveyIngest));
                        cx.notify();
                    }),
                ))
                .child(btn_icon(
                    "wb-dlg-build",
                    Some(Icon::Tools),
                    "Build",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        this.state
                            .open_dialog(AppDialog::ProjectAction(ProjectDialogKind::BuildPack));
                        cx.notify();
                    }),
                ))
                .child(btn_icon(
                    "wb-dlg-smoke",
                    Some(Icon::Play),
                    "Smoke",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        this.state
                            .open_dialog(AppDialog::ProjectAction(ProjectDialogKind::SmokeTest));
                        cx.notify();
                    }),
                ))
                .child(btn_icon(
                    "wb-open-release",
                    Some(Icon::Release),
                    if on_release {
                        "Back to Editor"
                    } else {
                        "Release Studio"
                    },
                    if on_release {
                        BtnVariant::Secondary
                    } else {
                        BtnVariant::Primary
                    },
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        this.state.projects_ui.release_studio_open =
                            !this.state.projects_ui.release_studio_open;
                        if this.state.projects_ui.release_studio_open {
                            if matches!(this.state.active_drag, Some(ResizeDrag::Explorer { .. })) {
                                this.state.active_drag = None;
                            }
                            this.state.projects_ui.export_target = "peanuts".to_string();
                            refresh_export_preflight(this);
                        }
                        cx.notify();
                    }),
                ))
                .child(btn_icon(
                    "wb-close-proj",
                    Some(Icon::WinClose),
                    "Close",
                    BtnVariant::Ghost,
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        this.state.projects_ui.project = None;
                        this.state.projects_ui.release_studio_open = false;
                        this.state.projects_ui.tree_files.clear();
                        this.state.projects_ui.file_snapshot.clear();
                        cx.notify();
                    }),
                )),
        )
}

fn render_file_explorer(
    app: &MistelApp,
    proj: &studio::StudioProjectInfo,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &Context<MistelApp>,
) -> Div {
    let w = app.state.explorer_width;
    let open_rel = app.state.projects_ui.open_file.as_deref();
    let files = &app.state.projects_ui.tree_files;
    let proj_dir = proj.project_dir.clone();

    let mut list = div()
        .id("proj-tree-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll();

    for (idx, node) in files.iter().enumerate() {
        let is_open = open_rel == Some(node.rel_path.as_str());
        let rel = node.rel_path.clone();
        let pdir = proj_dir.clone();
        let is_dir = node.is_dir;
        let indent = px(10.0 + node.depth as f32 * 14.0);

        let mut row = div()
            .id(("tree-node", idx))
            .w_full()
            .h(px(28.0))
            .pl(indent)
            .pr_2p5()
            .bg(if is_open { p.sel } else { p.paper })
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .cursor_pointer()
            .hover(move |s| s.bg(if is_open { p.sel } else { p.wash }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .child(icon(
                        if is_dir { Icon::Folder } else { Icon::File },
                        13.0,
                        if is_dir { p.ink3 } else { p.ink2 },
                    ))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(if is_open {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(if is_dir { p.ink2 } else { p.ink })
                            .child(node.name.clone()),
                    ),
            );

        if node.modified_recently {
            row = row.child(
                div()
                    .font_family(mono.clone())
                    .text_xs()
                    .text_color(p.ok)
                    .child("MOD"),
            );
        }

        if !is_dir {
            row = row.on_click(cx.listener(move |this, _, _, cx| {
                crate::screens::projects_code::load_project_file_into_editor(
                    this,
                    Path::new(&pdir),
                    &rel,
                );
                this.state.projects_ui.workspace_tab = WorkspaceTab::FilePreview;
                this.state.projects_ui.release_studio_open = false;
                cx.notify();
            }));
        }

        list = list.child(row);
    }

    div()
        .w(px(w))
        .h_full()
        .min_h_0()
        .flex_none()
        .bg(p.paper)
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(34.0))
                .px_3()
                .border_b_1()
                .border_color(p.rule)
                .bg(p.wash)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.ink3)
                        .child("FILES"),
                )
                .child(btn_icon(
                    "proj-tree-refresh",
                    Some(Icon::Refresh),
                    "",
                    BtnVariant::Ghost,
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        this.state.reload_project_tree_now();
                        cx.notify();
                    }),
                )),
        )
        .child(list)
}

fn render_center_pane(
    app: &mut MistelApp,
    proj: &studio::StudioProjectInfo,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    motion_mode: mistel_runtime::settings::MotionMode,
    cx: &mut Context<MistelApp>,
) -> Div {
    if app.state.projects_ui.release_studio_open {
        let header = div()
            .h(px(40.0))
            .px_4()
            .border_b_1()
            .border_color(p.rule)
            .bg(p.wash)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon(Icon::Release, 15.0, p.ink))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child("Release Studio"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.ink3)
                            .child("Preflight, sign, and bundle your Peanuts Native Kit (.pnk)"),
                    ),
            )
            .child(btn_icon(
                "rel-back-to-ws",
                Some(Icon::ArrowLeft),
                "Back to Workspace",
                BtnVariant::Secondary,
                Some("Esc"),
                false,
                p,
                dm,
                mono,
                cx.listener(|this, _, _, cx| {
                    this.state.projects_ui.release_studio_open = false;
                    cx.notify();
                }),
            ));

        let release_body = motion::reveal(
            div()
                .id("ws-release-body")
                .flex_1()
                .min_h_0()
                .w_full()
                .child(render_tab_release(app, proj, p, dm, mono, motion_mode, cx)),
            "ws-release-anim",
            motion_mode,
        );

        return div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .bg(p.paper)
            .flex()
            .flex_col()
            .child(header)
            .child(release_body);
    }

    let tab = app.state.projects_ui.workspace_tab;
    let tab_bar = segment(
        "proj-ws-tabs",
        &[
            (WorkspaceTab::FilePreview, "File"),
            (WorkspaceTab::Profile, "Profile"),
            (WorkspaceTab::Patches, "Patches"),
            (WorkspaceTab::Display, "Display"),
            (WorkspaceTab::Content, "Content"),
            (WorkspaceTab::Lab, "Lab"),
        ],
        tab,
        p,
        motion_mode,
        cx.listener_val(|this, val: WorkspaceTab, _, cx| {
            this.state.projects_ui.workspace_tab = val;
            cx.notify();
        }),
    );

    let tab_body = match tab {
        WorkspaceTab::FilePreview => {
            crate::screens::projects_code::render_tab_file(app, proj, p, dm, mono, cx)
        }
        WorkspaceTab::Profile => render_tab_profile(app, proj, p, dm, mono, motion_mode, cx),
        WorkspaceTab::Patches => {
            crate::screens::projects_code::render_tab_patches(app, proj, p, dm, mono, cx)
        }
        WorkspaceTab::Display => {
            crate::screens::projects_media::render_tab_display(app, proj, p, dm, mono, cx)
        }
        WorkspaceTab::Content => {
            crate::screens::projects_media::render_tab_content(app, proj, p, dm, mono, cx)
        }
        WorkspaceTab::Lab => {
            crate::screens::projects_lab::render_tab_lab(app, proj, p, dm, mono, cx)
        }
    };

    let revealed = motion::reveal(
        div()
            .id(("ws-tab-body", tab as usize))
            .flex_1()
            .min_h_0()
            .w_full()
            .child(tab_body),
        ("ws-tab-anim", tab as usize),
        motion_mode,
    );

    div()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .h_full()
        .bg(p.paper)
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(40.0))
                .px_4()
                .border_b_1()
                .border_color(p.rule)
                .flex()
                .items_center()
                .justify_between()
                .child(tab_bar),
        )
        .child(revealed)
}

fn render_tab_profile(
    app: &MistelApp,
    proj: &studio::StudioProjectInfo,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    motion_mode: mistel_runtime::settings::MotionMode,
    cx: &Context<MistelApp>,
) -> Div {
    let pdir = PathBuf::from(&proj.project_dir);
    let rt = app.state.projects_ui.runtime_cfg.clone();

    let mut body = div()
        .id("proj-prof-scroll")
        .size_full()
        .min_h_0()
        .overflow_y_scroll()
        .p_5()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(btn_icon(
                    "prof-load",
                    Some(Icon::Refresh),
                    "Load runtime.toml",
                    BtnVariant::Secondary,
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener({
                        let pdir = pdir.clone();
                        move |this, _, _, cx| {
                            match load_runtime_profile(&pdir) {
                                Ok(doc) => {
                                    this.state.projects_ui.runtime_cfg = Some(doc);
                                    this.state.set_toast(Fit::Ok, "Loaded runtime.toml");
                                }
                                Err(e) => {
                                    this.state.set_toast(Fit::Bad, e.to_string());
                                }
                            }
                            cx.notify();
                        }
                    }),
                ))
                .child(btn_icon(
                    "prof-compile",
                    Some(Icon::Play),
                    "Save & Compile Profile",
                    BtnVariant::Primary,
                    None,
                    rt.is_none(),
                    p,
                    dm,
                    mono,
                    cx.listener({
                        let pdir = pdir.clone();
                        move |this, _, _, cx| {
                            if let Some(doc) = this.state.projects_ui.runtime_cfg.as_ref() {
                                let dump_val =
                                    this.state.projects_ui.dump_dir.value.trim().to_string();
                                let out_path = if !dump_val.is_empty() {
                                    PathBuf::from(&dump_val).join("profile.bin")
                                } else {
                                    let name = pdir
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("project");
                                    pdir.parent()
                                        .unwrap_or(pdir.as_path())
                                        .join(format!("{name}-profile.bin"))
                                };
                                let res = save_runtime_profile(&pdir, doc)
                                    .and_then(|_| compile_runtime_profile(&pdir, Some(&out_path)));
                                match res {
                                    Ok(rep) => {
                                        let msg = format!(
                                            "Compiled profile ({} bytes) -> {}",
                                            rep.byte_len,
                                            rep.output_path.as_deref().unwrap_or("-")
                                        );
                                        this.state.push_activity(Fit::Ok, "profile", msg.clone());
                                        this.state.set_toast(Fit::Ok, msg);
                                    }
                                    Err(e) => {
                                        this.state.push_activity(
                                            Fit::Bad,
                                            "profile",
                                            e.to_string(),
                                        );
                                        this.state.set_toast(Fit::Bad, e.to_string());
                                    }
                                }
                            }
                            cx.notify();
                        }
                    }),
                )),
        );

    if let Some(doc) = rt {
        let mem_mode = doc.mem_mode.as_deref().unwrap_or("standard");
        let mem_mode_val: &'static str = match mem_mode {
            "large_pool" => "large_pool",
            "sparse_heavy" => "sparse_heavy",
            _ => "standard",
        };
        body = body.child(
            rule_box(p)
                .child(row_line_icon(
                    Some(Icon::Engine),
                    "Memory Allocation Mode",
                    format!("Active mem_mode: {mem_mode}"),
                    segment(
                        "prof-mem-seg",
                        &[
                            ("standard", "Standard"),
                            ("large_pool", "Large Pool"),
                            ("sparse_heavy", "Sparse Heavy"),
                        ],
                        mem_mode_val,
                        p,
                        motion_mode,
                        cx.listener_val(|this, val: &'static str, _, cx| {
                            if let Some(d) = this.state.projects_ui.runtime_cfg.as_mut() {
                                d.mem_mode = Some(val.to_string());
                            }
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
                    p,
                    dm,
                ))
                .child(row_line_icon(
                    Some(Icon::Sparkles),
                    "Engine Family & Preset",
                    format!(
                        "family: {} | preset: {}",
                        doc.engine_family,
                        doc.engine_preset.as_deref().unwrap_or("default")
                    ),
                    tag_chip(doc.engine_family.clone(), mono, p).into_any_element(),
                    p,
                    dm,
                ))
                .when(doc.arch == Some(32), |el| {
                    el.child(row_line_icon(
                        None,
                        "Architecture",
                        "32-bit guest code (requires arch.arm32 in [abi].needs)",
                        tag_chip("32-bit".to_string(), mono, p).into_any_element(),
                        p,
                        dm,
                    ))
                })
                .child(
                    div()
                        .px_3p5()
                        .py_2()
                        .flex()
                        .flex_col()
                        .child(kv_row(
                            "mem_reserve",
                            doc.mem_reserve
                                .map(|b| {
                                    format!(
                                        "{b} bytes (0x{b:X}, {:.2} GiB)",
                                        b as f64 / 1_073_741_824.0
                                    )
                                })
                                .unwrap_or_else(|| "default".to_string()),
                            mono,
                            p,
                        ))
                        .child(kv_row(
                            "mem_alias",
                            doc.mem_alias
                                .map(|b| {
                                    format!(
                                        "{b} bytes (0x{b:X}, {:.2} GiB)",
                                        b as f64 / 1_073_741_824.0
                                    )
                                })
                                .unwrap_or_else(|| "default".to_string()),
                            mono,
                            p,
                        ))
                        .child(kv_row(
                            "sys_resource",
                            doc.sys_resource
                                .map(|b| {
                                    format!(
                                        "{b} bytes (0x{b:X}, {:.2} GiB)",
                                        b as f64 / 1_073_741_824.0
                                    )
                                })
                                .unwrap_or_else(|| "default".to_string()),
                            mono,
                            p,
                        ))
                        .child(kv_row(
                            "app_pool_bytes",
                            doc.app_pool_bytes
                                .map(|b| {
                                    format!("{b} bytes ({:.2} GiB)", b as f64 / 1_073_741_824.0)
                                })
                                .unwrap_or_else(|| "default".to_string()),
                            mono,
                            p,
                        ))
                        .child(kv_row(
                            "spin_budget_us",
                            doc.spin_budget_us
                                .map(|v| format!("{v} us"))
                                .unwrap_or_else(|| "default".to_string()),
                            mono,
                            p,
                        ))
                        .child(kv_row(
                            "engine_baseline",
                            doc.engine_baseline
                                .map(|v| v.to_string())
                                .unwrap_or_else(|| "none".to_string()),
                            mono,
                            p,
                        )),
                ),
        );
    } else {
        body = body.child(
            rule_box(p)
                .p_4()
                .child(div().text_xs().text_color(p.ink3).child(
                "Click 'Load runtime.toml' above to inspect and toggle runtime profile settings.",
            )),
        );
    }

    let dump_opt = proj.dump.path.as_ref().map(PathBuf::from);
    let fps_present_val: &'static str = if app.state.projects_ui.fps_present_interval == "display" {
        "display"
    } else {
        "game"
    };
    let fps_audio_val: &'static str = match app.state.projects_ui.fps_audio_clock.as_str() {
        "own" => "own",
        "wall" => "wall",
        "hybrid" => "hybrid",
        _ => "frames",
    };

    let build_fps_doc = |ui: &crate::state::ProjectsUiState| -> Result<FpsConfigDoc, String> {
        let parse_u16 = |s: &str, name: &str| -> Result<u16, String> {
            let t = s.trim();
            if t.is_empty() {
                Ok(0)
            } else {
                t.parse::<u16>()
                    .map_err(|_| format!("{name} must be a whole number (0..=65535)"))
            }
        };
        let mut modes = Vec::new();
        for tok in ui
            .fps_modes
            .value
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            modes.push(
                tok.parse::<u16>()
                    .map_err(|_| format!("Invalid fps_modes entry {tok:?}"))?,
            );
        }
        Ok(FpsConfigDoc {
            fps_limit: parse_u16(&ui.fps_limit.value, "fps_limit")?,
            fps_limit_max: parse_u16(&ui.fps_limit_max.value, "fps_limit_max")?,
            fps_limit_min: parse_u16(&ui.fps_limit_min.value, "fps_limit_min")?,
            fps_modes: modes,
            present_interval: ui.fps_present_interval.clone(),
            audio_clock: ui.fps_audio_clock.clone(),
            ..FpsConfigDoc::default()
        })
    };

    let mut fps_box = rule_box(p)
        .p_4()
        .gap_3()
        .child(section_head_icon(
            Some(Icon::Play),
            "Custom FPS Workflow",
            app.state.projects_ui.fps_report.as_ref().map(|rep| {
                state_badge(
                    if rep.ok { Fit::Ok } else { Fit::Bad },
                    if rep.ok {
                        if rep.written {
                            "Saved"
                        } else {
                            "Valid"
                        }
                    } else {
                        "Invalid"
                    },
                    p,
                )
                .into_any_element()
            }),
            p,
        ))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_2p5()
                .child(
                    div()
                        .w(px(110.0))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().text_color(p.ink3).child("fps_limit"))
                        .child(render_text_field(
                            "fps-limit-fld",
                            &app.state.projects_ui.fps_limit,
                            app.state.active_input == Some(InputId::ProjectsFpsLimit),
                            Some(mono),
                            None,
                            p,
                            focus_input(cx, InputId::ProjectsFpsLimit),
                        )),
                )
                .child(
                    div()
                        .w(px(110.0))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().text_color(p.ink3).child("fps_limit_max"))
                        .child(render_text_field(
                            "fps-max-fld",
                            &app.state.projects_ui.fps_limit_max,
                            app.state.active_input == Some(InputId::ProjectsFpsMax),
                            Some(mono),
                            None,
                            p,
                            focus_input(cx, InputId::ProjectsFpsMax),
                        )),
                )
                .child(
                    div()
                        .w(px(110.0))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().text_color(p.ink3).child("fps_limit_min"))
                        .child(render_text_field(
                            "fps-min-fld",
                            &app.state.projects_ui.fps_limit_min,
                            app.state.active_input == Some(InputId::ProjectsFpsMin),
                            Some(mono),
                            None,
                            p,
                            focus_input(cx, InputId::ProjectsFpsMin),
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(150.0))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().text_color(p.ink3).child("fps_modes (CSV)"))
                        .child(render_text_field(
                            "fps-modes-fld",
                            &app.state.projects_ui.fps_modes,
                            app.state.active_input == Some(InputId::ProjectsFpsModes),
                            Some(mono),
                            None,
                            p,
                            focus_input(cx, InputId::ProjectsFpsModes),
                        )),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().text_xs().text_color(p.ink3).child("present_interval"))
                        .child(segment(
                            "fps-present-seg",
                            &[("game", "game"), ("display", "display")],
                            fps_present_val,
                            p,
                            motion_mode,
                            cx.listener_val(|this, val: &'static str, _, cx| {
                                this.state.projects_ui.fps_present_interval = val.to_string();
                                cx.notify();
                            }),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().text_xs().text_color(p.ink3).child("audio_clock"))
                        .child(segment(
                            "fps-audio-seg",
                            &[
                                ("frames", "frames"),
                                ("own", "own"),
                                ("wall", "wall"),
                                ("hybrid", "hybrid"),
                            ],
                            fps_audio_val,
                            p,
                            motion_mode,
                            cx.listener_val(|this, val: &'static str, _, cx| {
                                this.state.projects_ui.fps_audio_clock = val.to_string();
                                cx.notify();
                            }),
                        )),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(btn_icon(
                    "fps-load-btn",
                    Some(Icon::Refresh),
                    "Load FPS",
                    BtnVariant::Secondary,
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener({
                        let pdir = pdir.clone();
                        move |this, _, _, cx| {
                            match studio::load_fps_config(&pdir) {
                                Ok(doc) => {
                                    this.state
                                        .projects_ui
                                        .fps_limit
                                        .set_value(doc.fps_limit.to_string());
                                    this.state
                                        .projects_ui
                                        .fps_limit_max
                                        .set_value(doc.fps_limit_max.to_string());
                                    this.state
                                        .projects_ui
                                        .fps_limit_min
                                        .set_value(doc.fps_limit_min.to_string());
                                    let modes_csv = doc
                                        .fps_modes
                                        .iter()
                                        .map(|m| m.to_string())
                                        .collect::<Vec<_>>()
                                        .join(",");
                                    this.state.projects_ui.fps_modes.set_value(modes_csv);
                                    this.state.projects_ui.fps_present_interval =
                                        doc.present_interval;
                                    this.state.projects_ui.fps_audio_clock = doc.audio_clock;
                                    this.state.set_toast(Fit::Ok, "Loaded FPS config");
                                }
                                Err(e) => this.state.set_toast(Fit::Bad, e.to_string()),
                            }
                            cx.notify();
                        }
                    }),
                ))
                .child(btn_icon(
                    "fps-preview-btn",
                    Some(Icon::Eye),
                    "Preview FPS",
                    BtnVariant::Secondary,
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener({
                        let pdir = pdir.clone();
                        let dump_opt = dump_opt.clone();
                        move |this, _, _, cx| {
                            let mut doc = match build_fps_doc(&this.state.projects_ui) {
                                Ok(d) => d,
                                Err(e) => {
                                    this.state.set_toast(Fit::Bad, e);
                                    cx.notify();
                                    return;
                                }
                            };
                            if let Ok(cur) = studio::load_fps_config(&pdir) {
                                doc.fps_target = cur.fps_target;
                                doc.fps_limit_present = cur.fps_limit_present;
                                doc.fps_hold = cur.fps_hold;
                                doc.fps_decouple = cur.fps_decouple;
                                doc.fps_owned_default = cur.fps_owned_default;
                                doc.fps_step_elapsed = cur.fps_step_elapsed;
                                doc.audio_feeder_ring = cur.audio_feeder_ring;
                            }
                            match studio::preview_fps_config(&pdir, &doc, dump_opt.as_deref()) {
                                Ok(rep) => {
                                    let fit = if rep.ok { Fit::Ok } else { Fit::Bad };
                                    this.state.set_toast(
                                        fit,
                                        if rep.ok {
                                            "FPS preview valid".to_string()
                                        } else {
                                            format!("{} error(s) in FPS config", rep.errors.len())
                                        },
                                    );
                                    this.state.projects_ui.fps_report = Some(rep);
                                }
                                Err(e) => this.state.set_toast(Fit::Bad, e.to_string()),
                            }
                            cx.notify();
                        }
                    }),
                ))
                .child(btn_icon(
                    "fps-save-btn",
                    Some(Icon::Check),
                    "Save FPS",
                    BtnVariant::Primary,
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener({
                        let pdir = pdir.clone();
                        let dump_opt = dump_opt.clone();
                        move |this, _, _, cx| {
                            let mut doc = match build_fps_doc(&this.state.projects_ui) {
                                Ok(d) => d,
                                Err(e) => {
                                    this.state.set_toast(Fit::Bad, e);
                                    cx.notify();
                                    return;
                                }
                            };
                            if let Ok(cur) = studio::load_fps_config(&pdir) {
                                doc.fps_target = cur.fps_target;
                                doc.fps_limit_present = cur.fps_limit_present;
                                doc.fps_hold = cur.fps_hold;
                                doc.fps_decouple = cur.fps_decouple;
                                doc.fps_owned_default = cur.fps_owned_default;
                                doc.fps_step_elapsed = cur.fps_step_elapsed;
                                doc.audio_feeder_ring = cur.audio_feeder_ring;
                            }
                            match studio::save_fps_config(&pdir, &doc, dump_opt.as_deref()) {
                                Ok(rep) => {
                                    this.state.projects_ui.fps_report = Some(rep);
                                    this.state.projects_ui.runtime_cfg =
                                        load_runtime_profile(&pdir).ok();
                                    refresh_export_preflight(this);
                                    this.state
                                        .set_toast(Fit::Ok, "Saved FPS settings round-trip-safely");
                                }
                                Err(e) => this.state.set_toast(Fit::Bad, e.to_string()),
                            }
                            cx.notify();
                        }
                    }),
                )),
        );

    if let Some(rep) = &app.state.projects_ui.fps_report {
        if let Some(pc) = &rep.patch_check {
            fps_box = fps_box.child(kv_row(
                "Patches Check",
                format!(
                    "ops={}, matched={}, failed={}, conflicts={}",
                    pc.typed_op_count, pc.matched_count, pc.failed_count, pc.conflict_count
                ),
                mono,
                p,
            ));
        }
        for e in &rep.errors {
            fps_box = fps_box.child(state_badge(Fit::Bad, e.clone(), p));
        }
        for w in &rep.warnings {
            fps_box = fps_box.child(state_badge(Fit::Warn, w.clone(), p));
        }
    }
    body = body.child(fps_box);

    let mut opt_box = rule_box(p)
        .p_4()
        .gap_3()
        .child(section_head_icon(
            Some(Icon::Sparkles),
            "Options, Driver Rules & Compat Audit",
            app.state.projects_ui.options_report.as_ref().map(|rep| {
                state_badge(
                    if rep.ok { Fit::Ok } else { Fit::Bad },
                    if rep.ok { "Valid" } else { "Invalid" },
                    p,
                )
                .into_any_element()
            }),
            p,
        ))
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
                        .child(div().text_xs().text_color(p.ink3).child("Target GPU"))
                        .child(render_text_field(
                            "opt-gpu-fld",
                            &app.state.projects_ui.options_gpu,
                            app.state.active_input == Some(InputId::ProjectsOptionsGpu),
                            Some(mono),
                            None,
                            p,
                            focus_input(cx, InputId::ProjectsOptionsGpu),
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(180.0))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().text_color(p.ink3).child("Target Driver"))
                        .child(render_text_field(
                            "opt-driver-fld",
                            &app.state.projects_ui.options_driver,
                            app.state.active_input == Some(InputId::ProjectsOptionsDriver),
                            Some(mono),
                            None,
                            p,
                            focus_input(cx, InputId::ProjectsOptionsDriver),
                        )),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(btn_icon(
                    "opt-preview-btn",
                    Some(Icon::Eye),
                    "Preview Options & Rules",
                    BtnVariant::Secondary,
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener({
                        let pdir = pdir.clone();
                        move |this, _, _, cx| {
                            let gpu = this.state.projects_ui.options_gpu.value.trim().to_string();
                            let drv = this
                                .state
                                .projects_ui
                                .options_driver
                                .value
                                .trim()
                                .to_string();
                            match studio::load_options_workflow(&pdir).and_then(|doc| {
                                studio::preview_options_workflow(
                                    &pdir,
                                    &doc,
                                    (!gpu.is_empty()).then_some(gpu.as_str()),
                                    (!drv.is_empty()).then_some(drv.as_str()),
                                )
                            }) {
                                Ok(rep) => {
                                    this.state.projects_ui.options_report = Some(rep);
                                }
                                Err(e) => this.state.set_toast(Fit::Bad, e.to_string()),
                            }
                            cx.notify();
                        }
                    }),
                ))
                .child(btn_icon(
                    "compat-audit-btn",
                    Some(Icon::Check),
                    "Audit Compat Features",
                    BtnVariant::Secondary,
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener({
                        let pdir = pdir.clone();
                        move |this, _, _, cx| {
                            match studio::derive_compat_features(&pdir) {
                                Ok(rep) => {
                                    this.state.projects_ui.compat_features = Some(rep);
                                }
                                Err(e) => this.state.set_toast(Fit::Bad, e.to_string()),
                            }
                            cx.notify();
                        }
                    }),
                )),
        );

    if let Some(rep) = &app.state.projects_ui.options_report {
        let matched = rep.rule_matches.iter().filter(|m| m.matched).count();
        opt_box = opt_box
            .child(kv_row(
                "Display Schema (pnk-display/1)",
                if rep.display_schema_ok {
                    "ok"
                } else {
                    "invalid"
                },
                mono,
                p,
            ))
            .child(kv_row(
                "GPU Group / Driver Kind",
                format!(
                    "{} / {}",
                    rep.gpu_group.as_deref().unwrap_or("-"),
                    rep.driver_kind.as_deref().unwrap_or("-")
                ),
                mono,
                p,
            ))
            .child(kv_row(
                "Matched Driver Rules",
                format!("{matched} / {}", rep.rule_matches.len()),
                mono,
                p,
            ));
        for e in &rep.errors {
            opt_box = opt_box.child(state_badge(Fit::Bad, e.clone(), p));
        }
        for w in &rep.warnings {
            opt_box = opt_box.child(state_badge(Fit::Warn, w.clone(), p));
        }
    }
    if let Some(cf) = &app.state.projects_ui.compat_features {
        for (k, v) in &cf.derived {
            let cur = cf.current.get(k).map(String::as_str).unwrap_or("(missing)");
            opt_box = opt_box.child(kv_row(
                format!("features.{k}"),
                format!("derived={v} | compat.toml={cur}"),
                mono,
                p,
            ));
        }
        for m in &cf.mismatches {
            opt_box = opt_box.child(state_badge(Fit::Warn, m.clone(), p));
        }
    }
    body = body.child(opt_box);

    div().size_full().min_h_0().flex().flex_col().child(body)
}

fn default_export_path_for(proj: &studio::StudioProjectInfo, target: &str) -> PathBuf {
    let pdir = Path::new(&proj.project_dir);
    let parent = pdir.parent().unwrap_or(pdir);
    let raw_slug = proj
        .id
        .rsplit('/')
        .next()
        .unwrap_or("kit")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>();
    let slug = if raw_slug.trim_matches('-').is_empty() {
        "mistel-kit".to_string()
    } else {
        raw_slug.trim_matches('-').to_string()
    };
    let ext = if target.eq_ignore_ascii_case("mnmf") {
        "mnmf"
    } else {
        "pnk"
    };
    let ver = proj.version.trim();
    let name = if ver.is_empty() {
        format!("{slug}.{ext}")
    } else {
        format!("{slug}-v{ver}.{ext}")
    };
    parent.join(name)
}

pub fn refresh_export_preflight(app: &mut MistelApp) {
    let Some(proj) = app.state.projects_ui.project.clone() else {
        app.state.projects_ui.export_preflight = None;
        return;
    };
    let target = app.state.projects_ui.export_target.clone();
    if app
        .state
        .projects_ui
        .export_out_path
        .value
        .trim()
        .is_empty()
    {
        let def = default_export_path_for(&proj, &target);
        app.state
            .projects_ui
            .export_out_path
            .set_value(def.display().to_string());
    }
    let pdir = PathBuf::from(&proj.project_dir);
    let out_path = PathBuf::from(app.state.projects_ui.export_out_path.value.trim());

    let (tree_ok, tree_error, file_count, unpacked_bytes) = match validate_project_tree(&pdir) {
        Ok(tree) => {
            let bytes = tree.files.values().map(|v| v.len()).sum();
            (true, None, tree.files.len(), bytes)
        }
        Err(e) => (false, Some(e.to_string()), 0, 0),
    };
    let out_outside_ok =
        !out_path.as_os_str().is_empty() && ensure_output_outside_project(&pdir, &out_path).is_ok();

    app.state.projects_ui.export_preflight = Some(ExportPreflight {
        tree_ok,
        tree_error,
        file_count,
        unpacked_bytes,
        out_outside_ok,
    });
}

pub fn sync_after_project_loaded(app: &mut MistelApp) {
    let Some(proj) = app.state.projects_ui.project.clone() else {
        return;
    };
    let pdir = PathBuf::from(&proj.project_dir);
    let dump_opt = proj.dump.path.as_ref().map(PathBuf::from);
    app.state.projects_ui.runtime_cfg = load_runtime_profile(&pdir).ok();
    app.state.projects_ui.fps_report = None;
    app.state.projects_ui.options_report = None;
    app.state.projects_ui.compat_features = None;
    app.state.projects_ui.screen_report = None;
    if let Ok(fps) = studio::load_fps_config(&pdir) {
        app.state
            .projects_ui
            .fps_limit
            .set_value(fps.fps_limit.to_string());
        app.state
            .projects_ui
            .fps_limit_max
            .set_value(fps.fps_limit_max.to_string());
        app.state
            .projects_ui
            .fps_limit_min
            .set_value(fps.fps_limit_min.to_string());
        let modes_csv = fps
            .fps_modes
            .iter()
            .map(|m| m.to_string())
            .collect::<Vec<_>>()
            .join(",");
        app.state.projects_ui.fps_modes.set_value(modes_csv);
        app.state.projects_ui.fps_present_interval = fps.present_interval;
        app.state.projects_ui.fps_audio_clock = fps.audio_clock;
    }
    app.state.projects_ui.patches_check = load_and_check_patches(&pdir, dump_opt.as_deref()).ok();
    app.state.projects_ui.export_preview = None;
    app.state.projects_ui.export_verify = None;
    app.state.projects_ui.export_busy = false;
    app.state.projects_ui.release_studio_open = false;
    app.state.projects_ui.export_target = "peanuts".to_string();
    app.state.projects_ui.export_out_path.set_value("");
    let default_rel = if pdir.join("mistel.toml").is_file() {
        "mistel.toml"
    } else {
        "kit.toml"
    };
    crate::screens::projects_code::load_project_file_into_editor(app, &pdir, default_rel);
    if proj.has_display_config {
        crate::screens::projects_media::run_display_plan(app, &proj);
    }
    refresh_export_preflight(app);
}

fn spawn_export_action(
    app: &mut MistelApp,
    proj: &studio::StudioProjectInfo,
    dry_run: bool,
    cx: &mut Context<MistelApp>,
) {
    if app.state.projects_ui.export_busy {
        return;
    }
    let out_str = app
        .state
        .projects_ui
        .export_out_path
        .value
        .trim()
        .to_string();
    if out_str.is_empty() {
        app.state.set_toast(
            Fit::Warn,
            "Choose an output archive path outside the project folder.",
        );
        cx.notify();
        return;
    }
    let pdir = PathBuf::from(&proj.project_dir);
    let out_path = PathBuf::from(&out_str);
    let dump_opt = proj.dump.path.as_ref().map(PathBuf::from);
    let target = app.state.projects_ui.export_target.clone();
    let cfg_dir = app.state.paths.config_dir.clone();
    let active_kid = if target.eq_ignore_ascii_case("peanuts") {
        app.state.active_signing_key.clone()
    } else {
        None
    };
    let cert_path = app.state.projects_ui.export_cert_path.clone();

    app.state.projects_ui.export_busy = true;
    app.state.push_activity(
        Fit::Ok,
        "export",
        if dry_run {
            format!("Previewing {target} bundle...")
        } else {
            format!("Exporting {target} to {out_str}...")
        },
    );
    cx.notify();

    cx.spawn(async move |entity, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                let report = if let Some(kid) = active_kid {
                    let keys =
                        Keys::new(&cfg_dir, Box::new(mistel_core::keystore::Keychain::new()));
                    studio::export_signed_project_with_cert(
                        &target,
                        &pdir,
                        &out_path,
                        dry_run,
                        &keys,
                        &kid,
                        None,
                        cert_path.as_deref(),
                    )
                    .map_err(|e| e.to_string())?
                } else {
                    studio::export_project(&target, &pdir, &out_path, dry_run)
                        .map_err(|e| e.to_string())?
                };
                let post_verify = if !dry_run && report.written {
                    Some(
                        studio::verify_artifact_with_config(
                            &out_path,
                            dump_opt.as_deref(),
                            None,
                            Some(&cfg_dir),
                        )
                        .map_err(|e| e.to_string())?,
                    )
                } else {
                    None
                };
                Ok::<_, String>((report, post_verify))
            })
            .await;

        let _ = entity.update(cx, |app, cx| {
            app.state.projects_ui.export_busy = false;
            match res {
                Ok((rep, ver_opt)) => {
                    let msg = if rep.dry_run {
                        format!(
                            "Preview OK: {} file(s), {} bytes planned.",
                            rep.entry_count, rep.archive_bytes
                        )
                    } else {
                        format!(
                            "{} -> {} ({} bytes)",
                            if rep.signed {
                                "Signed export"
                            } else {
                                "Unsigned export"
                            },
                            rep.output_path,
                            rep.archive_bytes
                        )
                    };
                    if !rep.dry_run && rep.written {
                        app.state.projects_ui.last_built_artifact =
                            Some(PathBuf::from(&rep.output_path));
                    }
                    app.state.projects_ui.export_verify =
                        ver_opt.or_else(|| Some(rep.verify_report.clone()));
                    app.state.projects_ui.export_preview = Some(rep);
                    app.state.push_activity(Fit::Ok, "export", msg.clone());
                    app.state.set_toast(Fit::Ok, msg);
                }
                Err(e) => {
                    app.state.push_activity(Fit::Bad, "export", e.clone());
                    app.state.set_toast(Fit::Bad, e);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

#[allow(clippy::too_many_arguments)]
fn render_tab_release(
    app: &MistelApp,
    proj: &studio::StudioProjectInfo,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    motion_mode: mistel_runtime::settings::MotionMode,
    cx: &mut Context<MistelApp>,
) -> Div {
    let target = "peanuts";
    let active_kid = app.state.active_signing_key.clone();
    let key_rows = app.state.settings_ui.key_rows.clone();
    let cert_path = app.state.projects_ui.export_cert_path.clone();
    let busy = app.state.projects_ui.export_busy;
    let pdir = PathBuf::from(&proj.project_dir);
    let out_live = PathBuf::from(app.state.projects_ui.export_out_path.value.trim());
    let live_outside_ok =
        !out_live.as_os_str().is_empty() && ensure_output_outside_project(&pdir, &out_live).is_ok();
    let preflight = app.state.projects_ui.export_preflight.as_ref();
    let tree_ok = preflight.is_some_and(|pf| pf.tree_ok);
    let preflight_ok = tree_ok && live_outside_ok;
    let copied_tag = app.state.copied_tag.as_deref();
    let preview = app.state.projects_ui.export_preview.clone();
    let verify = app.state.projects_ui.export_verify.clone();

    let mut signing_box = rule_box(p);
    let non_revoked: Vec<_> = key_rows
        .into_iter()
        .filter(|k| k.info.state != "revoked")
        .collect();

    for (idx, k) in non_revoked.iter().enumerate() {
        let is_sel = active_kid.as_ref() == Some(&k.info.key_id);
        let kid = k.info.key_id.clone();
        signing_box = signing_box.child(
            list_row(
                ("rel-key-row", idx),
                is_sel,
                p,
                dm,
                cx.listener(move |this, _, _, cx| {
                    this.state.active_signing_key = Some(kid.clone());
                    this.state.projects_ui.export_target = "peanuts".to_string();
                    refresh_export_preflight(this);
                    cx.notify();
                }),
            )
            .child(icon(Icon::Key, 14.0, p.ink2))
            .child(
                div()
                    .flex_1()
                    .text_xs()
                    .font_weight(if is_sel {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::NORMAL
                    })
                    .text_color(p.ink)
                    .child(k.info.name.clone()),
            )
            .child(tag_chip(k.info.key_id.clone(), mono, p)),
        );
    }

    let unsigned_sel = active_kid.is_none();
    signing_box = signing_box
        .child(
            list_row(
                "rel-key-unsigned",
                unsigned_sel,
                p,
                dm,
                cx.listener(|this, _, _, cx| {
                    this.state.active_signing_key = None;
                    cx.notify();
                }),
            )
            .child(icon(Icon::Shield, 14.0, p.ink3))
            .child(
                div()
                    .flex_1()
                    .text_xs()
                    .text_color(p.ink2)
                    .child("Unsigned export (local testing only)"),
            ),
        )
        .child(row_line_icon(
            Some(Icon::Shield),
            "Delegation Certificate (optional kit.cert)",
            cert_path
                .as_ref()
                .map(|c| c.display().to_string())
                .unwrap_or_else(|| "None attached".to_string()),
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .when(cert_path.is_some(), |d| {
                    d.child(btn_icon(
                        "rel-cert-clear",
                        None,
                        "Clear",
                        BtnVariant::Ghost,
                        None,
                        false,
                        p,
                        dm,
                        mono,
                        cx.listener(|this, _, _, cx| {
                            this.state.projects_ui.export_cert_path = None;
                            cx.notify();
                        }),
                    ))
                })
                .child(btn_icon(
                    "rel-cert-pick",
                    Some(Icon::Folder),
                    "Select...",
                    BtnVariant::Secondary,
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        this.spawn_pick_file(
                            "Select delegation certificate (kit.cert)",
                            "Mistel Cert",
                            &["cert", "toml"],
                            cx,
                            |app, path, _cx| {
                                app.state.projects_ui.export_cert_path = Some(path);
                            },
                        );
                    }),
                ))
                .into_any_element(),
            p,
            dm,
        ));

    let mut preflight_box = rule_box(p);
    if let Some(pf) = preflight {
        preflight_box = preflight_box
            .child(row_line_icon(
                Some(Icon::Check),
                "Manifest & Zero-Game-Data Tree",
                pf.tree_error.clone().unwrap_or_else(|| {
                    format!(
                        "{} files validated ({:.1} KiB unpacked)",
                        pf.file_count,
                        pf.unpacked_bytes as f64 / 1024.0
                    )
                }),
                state_badge(
                    if pf.tree_ok { Fit::Ok } else { Fit::Bad },
                    if pf.tree_ok { "Valid" } else { "Failed" },
                    p,
                )
                .into_any_element(),
                p,
                dm,
            ))
            .child(row_line_icon(
                Some(Icon::Engine),
                "Declared Builds",
                if proj.builds.is_empty() {
                    "No [builds] entries declared yet".to_string()
                } else {
                    proj.builds.join(", ")
                },
                tag_chip(format!("{} build(s)", proj.builds.len()), mono, p).into_any_element(),
                p,
                dm,
            ))
            .child(row_line_icon(
                Some(Icon::Folder),
                "Output Outside Project Directory",
                "Zero-game-data hygiene keeps release archives out of mistel.toml tree.",
                state_badge(
                    if live_outside_ok { Fit::Ok } else { Fit::Bad },
                    if live_outside_ok {
                        "Clean"
                    } else {
                        "Inside proj"
                    },
                    p,
                )
                .into_any_element(),
                p,
                dm,
            ));
    }

    let proj_for_dry = proj.clone();
    let proj_for_export = proj.clone();

    let mut right_col = div()
        .flex_1()
        .min_w(px(340.0))
        .flex()
        .flex_col()
        .gap_4()
        .child(section_head_icon(
            Some(Icon::Release),
            "Bundle & Verification Report",
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(btn_icon_spin(
                        "rel-dry-run",
                        Icon::Eye,
                        busy,
                        "Dry-Run Preview",
                        BtnVariant::Secondary,
                        busy || !preflight_ok,
                        p,
                        dm,
                        motion_mode,
                        cx.listener(move |this, _, _, cx| {
                            spawn_export_action(this, &proj_for_dry, true, cx);
                        }),
                    ))
                    .child(btn_icon_spin(
                        "rel-export-run",
                        Icon::Release,
                        busy,
                        if busy {
                            "Exporting..."
                        } else {
                            "Export & Verify"
                        },
                        BtnVariant::Primary,
                        busy || !preflight_ok,
                        p,
                        dm,
                        motion_mode,
                        cx.listener(move |this, _, _, cx| {
                            spawn_export_action(this, &proj_for_export, false, cx);
                        }),
                    ))
                    .into_any_element(),
            ),
            p,
        ));

    if let Some(rep) = &preview {
        let out_copy = rep.output_path.clone();
        let verify_open = rep.output_path.clone();
        let mut rep_box = rule_box(p)
            .p_3p5()
            .gap_1p5()
            .child(kv_row(
                "Mode",
                if rep.dry_run {
                    "Dry-run preview (not written)".to_string()
                } else if rep.signed {
                    "Signed Archive".to_string()
                } else {
                    "Unsigned Archive".to_string()
                },
                mono,
                p,
            ))
            .child(kv_row(
                "Target",
                format!("{} (.{})", rep.target_id, rep.extension),
                mono,
                p,
            ))
            .child(kv_row(
                "Archive Size",
                format!(
                    "{} bytes ({:.1} KiB)",
                    rep.archive_bytes,
                    rep.archive_bytes as f64 / 1024.0
                ),
                mono,
                p,
            ))
            .child(kv_row(
                "Entries Packed",
                rep.entry_count.to_string(),
                mono,
                p,
            ))
            .child(kv_row("Output Path", rep.output_path.clone(), mono, p));

        if let Some(ver) = &verify {
            rep_box = rep_box
                .child(kv_row(
                    "Post-Export Verify",
                    if ver.ok { "VERIFIED" } else { "FAILED" },
                    mono,
                    p,
                ))
                .child(kv_row("Trust Tier", ver.trust_tier.clone(), mono, p));
            for w in ver.warnings.iter().take(3) {
                rep_box = rep_box.child(div().text_xs().text_color(p.warn).child(w.clone()));
            }
            for e in ver.errors.iter().take(3) {
                rep_box = rep_box.child(div().text_xs().text_color(p.bad).child(e.clone()));
            }
        }

        rep_box = rep_box.child(
            div()
                .pt_2()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(copy_btn(
                    "rel-copy-path",
                    "release-path",
                    copied_tag,
                    "Copy Output Path",
                    p,
                    dm,
                    motion_mode,
                    cx.listener(move |this, _, _, cx| {
                        this.trigger_copy_feedback("release-path", out_copy.clone(), cx);
                    }),
                ))
                .when(rep.written, |d| {
                    d.child(btn_icon(
                        "rel-open-tools-verify",
                        Some(Icon::Shield),
                        "Open in Tools -> Verify",
                        BtnVariant::Secondary,
                        None,
                        false,
                        p,
                        dm,
                        mono,
                        cx.listener(move |this, _, _, cx| {
                            this.state
                                .tools_ui
                                .verify_path
                                .set_value(verify_open.clone());
                            this.state.tools_ui.tab = ToolsTab::Verify;
                            this.state.go_screen(ScreenId::Tools);
                            cx.notify();
                        }),
                    ))
                }),
        );
        right_col = right_col.child(rep_box);
    } else {
        right_col = right_col.child(
            rule_box(p)
                .p_4()
                .gap_1p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .child("Ready to preview or bundle"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.ink2)
                        .child("Use Dry-Run Preview to compute deterministic module digests and verify the archive tree without writing to disk, or click Export & Verify to emit a clean signed or unsigned .pnk bundle."),
                ),
        );
    }

    let proj_browse = proj.clone();
    let left_col = div()
        .flex_1()
        .min_w(px(360.0))
        .flex()
        .flex_col()
        .gap_4()
        .child(section_head_icon(
            Some(Icon::Release),
            "Peanuts Kit Archive (.pnk)",
            Some(tag_chip("Peanuts Kit (.pnk)", mono, p).into_any_element()),
            p,
        ))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().child(render_text_field(
                    "rel-out-path",
                    &app.state.projects_ui.export_out_path,
                    app.state.active_input == Some(InputId::ProjectsExportPath),
                    Some(mono),
                    None,
                    p,
                    focus_input(cx, InputId::ProjectsExportPath),
                )))
                .child(btn_icon(
                    "rel-out-browse",
                    Some(Icon::Folder),
                    "Browse...",
                    BtnVariant::Secondary,
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener(move |this, _, _, cx| {
                        let default_name = default_export_path_for(&proj_browse, target)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("bundle.pnk")
                            .to_string();
                        this.spawn_save_file(
                            "Choose Peanuts Kit destination (.pnk)",
                            default_name,
                            "Peanuts Kit Archive",
                            &["pnk"],
                            cx,
                            |app, dest, _cx| {
                                app.state
                                    .projects_ui
                                    .export_out_path
                                    .set_value(dest.display().to_string());
                                refresh_export_preflight(app);
                            },
                        );
                    }),
                )),
        )
        .child(section_head_icon(
            Some(Icon::Key),
            "Signing & Certificate",
            None,
            p,
        ))
        .child(signing_box)
        .child(section_head_icon(
            Some(Icon::Shield),
            "Preflight Checks",
            Some(
                btn_icon(
                    "rel-recheck",
                    Some(Icon::Refresh),
                    "Recheck",
                    BtnVariant::Ghost,
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        refresh_export_preflight(this);
                        cx.notify();
                    }),
                )
                .into_any_element(),
            ),
            p,
        ))
        .child(preflight_box);

    let body = div()
        .id("proj-release-scroll")
        .size_full()
        .min_h_0()
        .overflow_y_scroll()
        .p_5()
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_start()
                .gap_5()
                .child(left_col)
                .child(right_col),
        );

    div().size_full().min_h_0().flex().flex_col().child(body)
}

fn render_project_inspector(
    app: &MistelApp,
    proj: &studio::StudioProjectInfo,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &Context<MistelApp>,
) -> AnyElement {
    let w = app.state.inspector_width;
    let cfg_dir = app.state.paths.config_dir.clone();
    let pdir = PathBuf::from(&proj.project_dir);
    let controls_dir = pdir.clone();
    let guide = load_recomp_env(&cfg_dir)
        .ok()
        .map(|env| recomp_next(&env, Some(&pdir), None));

    let body = inspector_shell(w, p).child(
        div()
            .p_4()
            .flex()
            .flex_col()
            .gap_4()
            .child(section_head_icon(
                Some(Icon::Info),
                "Project Inspector",
                None,
                p,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(kv_row("Engine", proj.engine.clone(), mono, p))
                    .child(kv_row("Format", proj.source_format.clone(), mono, p))
                    .child(kv_row("Title ID", proj.title_id.clone(), mono, p))
                    .child(kv_row("Version", proj.version.clone(), mono, p))
                    .child(kv_row("Builds", proj.builds.len().to_string(), mono, p))
                    .child(kv_row(
                        "Recipes",
                        proj.content_recipes.len().to_string(),
                        mono,
                        p,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(section_head_icon(Some(Icon::Link), "Dump Link", None, p))
                    .child(state_badge(
                        if proj.dump.state == DumpLinkState::Linked {
                            Fit::Ok
                        } else {
                            Fit::Warn
                        },
                        proj.dump.path.as_deref().unwrap_or("Not linked on this PC"),
                        p,
                    ))
                    .child(btn_icon(
                        "proj-insp-link-dump",
                        Some(Icon::Link),
                        "Link Dump Folder...",
                        BtnVariant::Secondary,
                        None,
                        false,
                        p,
                        dm,
                        mono,
                        cx.listener(move |this, _, _, cx| {
                            let proj_dir = pdir.clone();
                            this.spawn_pick_folder(
                                "Choose decrypted game dump folder",
                                cx,
                                move |app, dump, _cx| match studio::link_project_dump(
                                    &app.state.paths.config_dir,
                                    &proj_dir,
                                    &dump,
                                ) {
                                    Ok(info) => {
                                        app.state.projects_ui.project = Some(info);
                                        app.state.set_toast(Fit::Ok, "Linked game dump.");
                                    }
                                    Err(e) => app.state.set_toast(Fit::Bad, e.to_string()),
                                },
                            );
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(section_head_icon(
                        Some(Icon::Devices),
                        "Controller Layouts",
                        None,
                        p,
                    ))
                    .when(proj.controller_layouts.is_empty(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(p.ink2)
                                .child("None yet. Add a .pnc exported in Peanuts."),
                        )
                    })
                    .children(proj.controller_layouts.iter().enumerate().map(|(i, n)| {
                        kv_row(n.clone(), if i == 0 { "default" } else { "named" }, mono, p)
                    }))
                    .child(btn_icon(
                        "proj-insp-add-controls",
                        Some(Icon::Plus),
                        "Add Layout File...",
                        BtnVariant::Secondary,
                        None,
                        false,
                        p,
                        dm,
                        mono,
                        cx.listener(move |this, _, _, cx| {
                            let proj_dir = controls_dir.clone();
                            this.spawn_pick_file(
                                "Choose a controller file exported in Peanuts",
                                "Peanuts controller",
                                &["pnc"],
                                cx,
                                move |app, file, _cx| match mistel_core::kit_controls::add_controls(
                                    &proj_dir, &file, None,
                                ) {
                                    Ok(rep) => {
                                        if let Some(info) = app.state.projects_ui.project.as_mut() {
                                            info.controller_layouts =
                                                rep.layouts.into_iter().map(|l| l.name).collect();
                                        }
                                        let msg = format!("Added {}.", rep.added.join(", "));
                                        app.state.set_toast(Fit::Ok, msg);
                                    }
                                    Err(e) => app.state.set_toast(Fit::Bad, e.to_string()),
                                },
                            );
                        }),
                    )),
            )
            .when_some(guide, |d, g| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(section_head_icon(
                            Some(Icon::Sparkles),
                            "Next Recommended",
                            None,
                            p,
                        ))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .child(g.current_stage),
                        )
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.ink2)
                                .child(g.next_command),
                        ),
                )
            }),
    );

    motion::slide_in_x(body, "proj-insp-slide", 16.0, app.state.settings.motion)
}

fn open_project_folder(app: &mut MistelApp, folder: PathBuf, cx: &mut Context<MistelApp>) {
    let cfg_dir = app.state.paths.config_dir.clone();
    match studio::open_project_with_links(&folder, &cfg_dir) {
        Ok(info) => {
            app.state.record_recent_project(folder.clone());
            app.state
                .push_activity(Fit::Ok, "project", format!("Opened {}", info.name));
            if let Err(msg) = validate_project_tree(&folder) {
                app.state.push_activity(
                    Fit::Warn,
                    "project",
                    format!("Project opened, but export preflight reports: {msg}"),
                );
            }
            app.state.projects_ui.project = Some(info);
            app.state.projects_ui.file_snapshot.clear();
            app.state.reload_project_tree_now();
            sync_after_project_loaded(app);
            cx.notify();
        }
        Err(e) => {
            app.state
                .set_toast(Fit::Bad, format!("Could not open project: {e}"));
            cx.notify();
        }
    }
}
