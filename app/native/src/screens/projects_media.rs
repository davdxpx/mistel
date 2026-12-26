//! Display planner canvas and Content Patch studio tabs for Mistel Projects.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use gpui::{div, prelude::*, px, Context, Div, SharedString};
use mistel_core::content_patch::RecipeDraft;
use mistel_core::display_plan::{OperationMode, SafeInsets};
use mistel_runtime::studio;

use crate::app::MistelApp;
use crate::components::{
    btn_icon, kv_row, list_row, rule_box, section_head_icon, segment, state_badge, tag_chip,
    toggle_switch, BtnVariant, Fit,
};
use crate::icons::{icon, Icon};
use crate::motion;
use crate::setup::SegmentExt;
use crate::state::{InputId, WorkspaceTab};
use crate::text_input::render_text_field;
use crate::theme::{DensityMetrics, Palette};

const ASPECT_PRESETS: &[&str] = &["16:9", "19.5:9", "20:9", "21:9", "16:10", "4:3", "1:1"];
const SIM_SAFE_INSET_H: f64 = 0.04;
const SIM_SAFE_INSET_V: f64 = 0.02;
const CONTENT_PREVIEW_LIMIT: usize = 120;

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

fn open_project_file_in_tab(app: &mut MistelApp, proj: &studio::StudioProjectInfo, rel_path: &str) {
    crate::screens::projects_code::load_project_file_into_editor(
        app,
        Path::new(&proj.project_dir),
        rel_path,
    );
    app.state.projects_ui.workspace_tab = WorkspaceTab::FilePreview;
}

fn resolve_screen_toml_path(proj: &studio::StudioProjectInfo) -> PathBuf {
    proj.display_config_path
        .as_ref()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(&proj.project_dir).join("display/screen.toml"))
}

/// Evaluates `display/screen.toml` against the active aspect ratio, mode, and optional cutout insets.
pub fn run_display_plan(app: &mut MistelApp, proj: &studio::StudioProjectInfo) {
    let aspect_raw = app.state.projects_ui.display_aspect.value.trim();
    let base_aspect = if aspect_raw.is_empty() {
        "21:9".to_string()
    } else {
        aspect_raw.to_string()
    };
    let aspect = if app.state.projects_ui.display_half_aspect
        && !base_aspect.starts_with("half:")
        && !base_aspect.starts_with("HALF:")
    {
        format!("half:{base_aspect}")
    } else {
        base_aspect
    };

    let mode = if app
        .state
        .projects_ui
        .display_mode
        .trim()
        .eq_ignore_ascii_case("docked")
    {
        "docked"
    } else {
        "handheld"
    };

    let insets = app
        .state
        .projects_ui
        .display_safe_insets
        .then_some(studio::InsetsParam::Struct(SafeInsets {
            left: SIM_SAFE_INSET_H,
            top: SIM_SAFE_INSET_V,
            right: SIM_SAFE_INSET_H,
            bottom: SIM_SAFE_INSET_V,
        }));

    let layout_raw = app.state.projects_ui.display_layout_path.value.trim();
    let (panes_path, blyt_path) = if layout_raw.is_empty() {
        (None, None)
    } else if layout_raw.to_ascii_lowercase().ends_with(".json") {
        (Some(PathBuf::from(layout_raw)), None)
    } else {
        (None, Some(PathBuf::from(layout_raw)))
    };

    let screen_path = resolve_screen_toml_path(proj);
    match studio::plan_display(
        &screen_path,
        &aspect,
        Some(mode),
        insets.as_ref(),
        panes_path.as_deref(),
        blyt_path.as_deref(),
    ) {
        Ok(rep) => {
            app.state.projects_ui.display_plan = Some(rep);
        }
        Err(e) => {
            app.state.set_toast(Fit::Bad, e.to_string());
        }
    }
}

/// Renders the Native Screen Fill display planner tab with interactive viewport canvas.
pub fn render_tab_display(
    app: &MistelApp,
    proj: &studio::StudioProjectInfo,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &Context<MistelApp>,
) -> Div {
    let motion_mode = app.state.settings.motion;
    let active_aspect = app
        .state
        .projects_ui
        .display_aspect
        .value
        .trim()
        .to_string();
    let active_mode: &'static str = if app
        .state
        .projects_ui
        .display_mode
        .trim()
        .eq_ignore_ascii_case("docked")
    {
        "docked"
    } else {
        "handheld"
    };
    let safe_insets_on = app.state.projects_ui.display_safe_insets;

    let mut preset_row = div().flex().flex_wrap().items_center().gap_1p5();
    for (idx, &preset) in ASPECT_PRESETS.iter().enumerate() {
        let is_active = active_aspect == preset;
        let proj_click = proj.clone();
        let bg = if is_active { p.sel } else { p.paper };
        let border = if is_active { p.ink } else { p.rule2 };
        let fg = if is_active { p.ink } else { p.ink2 };
        let hover_bg = if is_active { p.sel } else { p.wash };

        preset_row = preset_row.child(
            div()
                .id(("disp-aspect-chip", idx))
                .px_2p5()
                .py_1()
                .rounded(px(4.0))
                .border_1()
                .border_color(border)
                .bg(bg)
                .font_family(mono.clone())
                .text_xs()
                .font_weight(if is_active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .text_color(fg)
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.projects_ui.display_aspect.set_value(preset);
                    run_display_plan(this, &proj_click);
                    cx.notify();
                }))
                .child(preset),
        );
    }

    let proj_mode = proj.clone();
    let proj_insets = proj.clone();
    let proj_half = proj.clone();
    let proj_plan = proj.clone();
    let proj_edit = proj.clone();
    let half_aspect_on = app.state.projects_ui.display_half_aspect;

    let controls_row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2p5()
        .child(div().w(px(148.0)).child(render_text_field(
            "proj-aspect-fld",
            &app.state.projects_ui.display_aspect,
            app.state.active_input == Some(InputId::ProjectsDisplayAspect),
            Some(mono),
            None,
            p,
            focus_input(cx, InputId::ProjectsDisplayAspect),
        )))
        .child(segment(
            "disp-mode-seg",
            &[("handheld", "Handheld"), ("docked", "Docked")],
            active_mode,
            p,
            motion_mode,
            cx.listener_val(move |this, val: &'static str, _, cx| {
                this.state.projects_ui.display_mode = val.to_string();
                if proj_mode.has_display_config || this.state.projects_ui.display_plan.is_some() {
                    run_display_plan(this, &proj_mode);
                }
                cx.notify();
            }),
        ))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(px(5.0))
                .border_1()
                .border_color(p.rule)
                .bg(p.paper)
                .child(toggle_switch(
                    "disp-safe-insets-toggle",
                    safe_insets_on,
                    p,
                    motion_mode,
                    cx.listener(move |this, _, _, cx| {
                        this.state.projects_ui.display_safe_insets =
                            !this.state.projects_ui.display_safe_insets;
                        if proj_insets.has_display_config
                            || this.state.projects_ui.display_plan.is_some()
                        {
                            run_display_plan(this, &proj_insets);
                        }
                        cx.notify();
                    }),
                ))
                .child(
                    div()
                        .text_xs()
                        .text_color(p.ink2)
                        .child("Cutout Safe Insets"),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(px(5.0))
                .border_1()
                .border_color(p.rule)
                .bg(p.paper)
                .child(toggle_switch(
                    "disp-half-aspect-toggle",
                    half_aspect_on,
                    p,
                    motion_mode,
                    cx.listener(move |this, _, _, cx| {
                        this.state.projects_ui.display_half_aspect =
                            !this.state.projects_ui.display_half_aspect;
                        if proj_half.has_display_config
                            || this.state.projects_ui.display_plan.is_some()
                        {
                            run_display_plan(this, &proj_half);
                        }
                        cx.notify();
                    }),
                ))
                .child(div().text_xs().text_color(p.ink2).child("Half-Aspect")),
        )
        .child(div().w(px(260.0)).child(render_text_field(
            "proj-display-layout-fld",
            &app.state.projects_ui.display_layout_path,
            app.state.active_input == Some(InputId::ProjectsDisplayLayout),
            Some(mono),
            None,
            p,
            focus_input(cx, InputId::ProjectsDisplayLayout),
        )))
        .child(btn_icon(
            "proj-plan-disp",
            Some(Icon::Eye),
            "Plan",
            BtnVariant::Primary,
            None,
            false,
            p,
            dm,
            mono,
            cx.listener(move |this, _, _, cx| {
                run_display_plan(this, &proj_plan);
                cx.notify();
            }),
        ))
        .child(btn_icon(
            "proj-edit-screen-toml",
            Some(Icon::Editor),
            "Edit screen.toml",
            BtnVariant::Secondary,
            None,
            false,
            p,
            dm,
            mono,
            cx.listener(move |this, _, _, cx| {
                open_project_file_in_tab(this, &proj_edit, "display/screen.toml");
                cx.notify();
            }),
        ));

    let mut body = div()
        .id("proj-display-scroll")
        .size_full()
        .min_h_0()
        .overflow_y_scroll()
        .p_5()
        .flex()
        .flex_col()
        .gap_4()
        .child(section_head_icon(
            Some(Icon::Eye),
            "Native Screen Fill Planner",
            Some(
                tag_chip(
                    if proj.has_display_config {
                        "display/screen.toml"
                    } else {
                        "No screen.toml"
                    },
                    mono,
                    p,
                )
                .into_any_element(),
            ),
            p,
        ))
        .child(preset_row)
        .child(controls_row);

    if let Some(plan) = &app.state.projects_ui.display_plan {
        let max_w = 360.0_f32;
        let max_h = 184.0_f32;
        let aspect = (plan.resolution.actual_aspect as f32).clamp(0.25, 8.0);
        let (fw, fh) = if aspect >= max_w / max_h {
            let w = max_w;
            let h = (w / aspect).max(24.0);
            (w, h)
        } else {
            let h = max_h;
            let w = (h * aspect).max(24.0);
            (w, h)
        };

        let mn = plan.camera.movie.normalized;
        let mx = (mn.x as f32) * fw;
        let my = (mn.y as f32) * fh;
        let mw = ((mn.w as f32) * fw).max(8.0);
        let mh = ((mn.h as f32) * fh).max(8.0);

        let mut frame = div()
            .relative()
            .w(px(fw))
            .h(px(fh))
            .rounded(px(4.0))
            .border_1()
            .border_color(p.ink)
            .bg(p.paper)
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .left(px(mx))
                    .top(px(my))
                    .w(px(mw))
                    .h(px(mh))
                    .bg(p.ok_bg)
                    .border_1()
                    .border_color(p.cell_ok)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .px_1p5()
                            .py(px(2.0))
                            .rounded(px(3.0))
                            .border_1()
                            .border_color(p.ok_line)
                            .bg(p.paper)
                            .font_family(mono.clone())
                            .text_xs()
                            .text_color(p.ink)
                            .child(format!("Movie: {}", plan.camera.movie.fit_kind)),
                    ),
            );

        if safe_insets_on {
            let safe_left = (SIM_SAFE_INSET_H as f32) * fw;
            let safe_top = (SIM_SAFE_INSET_V as f32) * fh;
            let safe_w = ((1.0 - 2.0 * SIM_SAFE_INSET_H) as f32) * fw;
            let safe_h = ((1.0 - 2.0 * SIM_SAFE_INSET_V) as f32) * fh;
            frame = frame.child(
                div()
                    .absolute()
                    .left(px(safe_left))
                    .top(px(safe_top))
                    .w(px(safe_w))
                    .h(px(safe_h))
                    .border_1()
                    .border_color(p.cell_warn)
                    .p_1()
                    .flex()
                    .items_start()
                    .justify_start()
                    .child(
                        div()
                            .px_1()
                            .py(px(1.0))
                            .rounded(px(2.0))
                            .border_1()
                            .border_color(p.warn_line)
                            .bg(p.warn_bg)
                            .font_family(mono.clone())
                            .text_xs()
                            .text_color(p.warn)
                            .child("HUD Safe Area"),
                    ),
            );
        }

        let res_badge = format!(
            "{}x{} ({:.2}:1)",
            plan.resolution.width, plan.resolution.height, plan.resolution.actual_aspect
        );

        let canvas = div()
            .relative()
            .w_full()
            .h(px(230.0))
            .rounded(px(5.0))
            .border_1()
            .border_color(p.rule)
            .bg(p.wash)
            .flex()
            .items_center()
            .justify_center()
            .child(frame)
            .child(
                div()
                    .absolute()
                    .right_2p5()
                    .bottom_2()
                    .px_2()
                    .py(px(2.0))
                    .rounded(px(3.0))
                    .border_1()
                    .border_color(p.rule2)
                    .bg(p.paper)
                    .font_family(mono.clone())
                    .text_xs()
                    .text_color(p.ink)
                    .child(res_badge),
            );

        body = body.child(canvas).child(
            rule_box(p)
                .px_4()
                .py_2()
                .child(kv_row("Target Spec", plan.target_spec.clone(), mono, p))
                .child(kv_row("Grade", plan.grade.clone(), mono, p))
                .child(kv_row(
                    "Orientation",
                    plan.resolution.orientation.clone(),
                    mono,
                    p,
                ))
                .child(kv_row("FOV Mode", plan.camera.fov_mode.clone(), mono, p))
                .child(kv_row(
                    "Camera Scale",
                    format!(
                        "x={:.3}, y={:.3}",
                        plan.camera.aspect_scale_x, plan.camera.aspect_scale_y
                    ),
                    mono,
                    p,
                ))
                .child(kv_row(
                    "Movie Placement",
                    format!(
                        "{} ({:.0}x{:.0})",
                        plan.camera.movie.fit_kind,
                        plan.camera.movie.pixels.w,
                        plan.camera.movie.pixels.h
                    ),
                    mono,
                    p,
                ))
                .child(kv_row(
                    "Clamped / 16:9 Fallback",
                    format!(
                        "clamped={}, fallback={}",
                        plan.resolution.clamped, plan.resolution.fallback_to_16_9
                    ),
                    mono,
                    p,
                )),
        );

        if !plan.warnings.is_empty() {
            let mut warn_box = rule_box(p).px_4().py_2p5().gap_1();
            for w in &plan.warnings {
                warn_box = warn_box.child(state_badge(Fit::Warn, w.clone(), p));
            }
            body = body.child(warn_box);
        }
    } else {
        body = body.child(
            rule_box(p)
                .p_4()
                .gap_1p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .child("No display plan computed yet"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.ink2)
                        .child("Select an aspect preset or enter a custom ratio, pick Handheld or Docked, and click Plan to preview resolution, movie placement, and safe-area bounds."),
                ),
        );
    }

    let pdir = PathBuf::from(&proj.project_dir);
    let active_grade: &'static str = match app.state.projects_ui.screen_grade.as_str() {
        "pillarbox-ui" => "pillarbox-ui",
        "3d-only" => "3d-only",
        _ => "full",
    };
    let mut screen_card = rule_box(p)
        .p_4()
        .gap_3()
        .child(section_head_icon(
            Some(Icon::Editor),
            "Screen Config Editor (display/screen.toml)",
            app.state.projects_ui.screen_report.as_ref().map(|rep| {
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
                .items_center()
                .gap_2p5()
                .child(segment(
                    "screen-grade-seg",
                    &[
                        ("full", "full"),
                        ("pillarbox-ui", "pillarbox-ui"),
                        ("3d-only", "3d-only"),
                    ],
                    active_grade,
                    p,
                    motion_mode,
                    cx.listener_val(|this, val: &'static str, _, cx| {
                        this.state.projects_ui.screen_grade = val.to_string();
                        cx.notify();
                    }),
                ))
                .child(div().w(px(90.0)).child(render_text_field(
                    "screen-min-fld",
                    &app.state.projects_ui.screen_min_aspect,
                    app.state.active_input == Some(InputId::ProjectsScreenMinAspect),
                    Some(mono),
                    None,
                    p,
                    focus_input(cx, InputId::ProjectsScreenMinAspect),
                )))
                .child(div().w(px(90.0)).child(render_text_field(
                    "screen-max-fld",
                    &app.state.projects_ui.screen_max_aspect,
                    app.state.active_input == Some(InputId::ProjectsScreenMaxAspect),
                    Some(mono),
                    None,
                    p,
                    focus_input(cx, InputId::ProjectsScreenMaxAspect),
                ))),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(btn_icon(
                    "screen-load-btn",
                    Some(Icon::Refresh),
                    "Load",
                    BtnVariant::Secondary,
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener({
                        let pdir = pdir.clone();
                        move |this, _, _, cx| {
                            match studio::load_screen_config_doc(&pdir) {
                                Ok(doc) => {
                                    this.state.projects_ui.screen_grade = doc.grade;
                                    this.state
                                        .projects_ui
                                        .screen_min_aspect
                                        .set_value(format!("{}", doc.min_aspect));
                                    this.state
                                        .projects_ui
                                        .screen_max_aspect
                                        .set_value(format!("{}", doc.max_aspect));
                                    this.state.projects_ui.display_half_aspect = doc.half_aspect;
                                    this.state.set_toast(Fit::Ok, "Loaded display/screen.toml");
                                }
                                Err(e) => this.state.set_toast(Fit::Bad, e.to_string()),
                            }
                            cx.notify();
                        }
                    }),
                ))
                .child(btn_icon(
                    "screen-preview-btn",
                    Some(Icon::Eye),
                    "Preview",
                    BtnVariant::Secondary,
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener({
                        let pdir = pdir.clone();
                        let proj_ref = proj.clone();
                        move |this, _, _, cx| {
                            let Ok(min_a) = this
                                .state
                                .projects_ui
                                .screen_min_aspect
                                .value
                                .trim()
                                .parse::<f64>()
                            else {
                                this.state
                                    .set_toast(Fit::Bad, "min_aspect must be a valid number");
                                cx.notify();
                                return;
                            };
                            let Ok(max_a) = this
                                .state
                                .projects_ui
                                .screen_max_aspect
                                .value
                                .trim()
                                .parse::<f64>()
                            else {
                                this.state
                                    .set_toast(Fit::Bad, "max_aspect must be a valid number");
                                cx.notify();
                                return;
                            };
                            let mut doc = studio::load_screen_config_doc(&pdir).unwrap_or_default();
                            doc.grade = this.state.projects_ui.screen_grade.clone();
                            doc.min_aspect = min_a;
                            doc.max_aspect = max_a;
                            doc.half_aspect = this.state.projects_ui.display_half_aspect;
                            let op_mode = if this
                                .state
                                .projects_ui
                                .display_mode
                                .eq_ignore_ascii_case("docked")
                            {
                                OperationMode::Docked
                            } else {
                                OperationMode::Handheld
                            };
                            let aspect = this.state.projects_ui.display_aspect.value.clone();
                            match studio::preview_screen_config(
                                &pdir,
                                &doc,
                                Some(aspect.as_str()),
                                op_mode,
                            ) {
                                Ok(rep) => {
                                    if let Some(plan) = rep.plan.clone() {
                                        this.state.projects_ui.display_plan = Some(plan);
                                    }
                                    this.state.projects_ui.screen_report = Some(rep);
                                    let _ = &proj_ref;
                                }
                                Err(e) => this.state.set_toast(Fit::Bad, e.to_string()),
                            }
                            cx.notify();
                        }
                    }),
                ))
                .child(btn_icon(
                    "screen-save-btn",
                    Some(Icon::Check),
                    "Save screen.toml",
                    BtnVariant::Primary,
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener({
                        let pdir = pdir.clone();
                        let proj_ref = proj.clone();
                        move |this, _, _, cx| {
                            let Ok(min_a) = this
                                .state
                                .projects_ui
                                .screen_min_aspect
                                .value
                                .trim()
                                .parse::<f64>()
                            else {
                                this.state
                                    .set_toast(Fit::Bad, "min_aspect must be a valid number");
                                cx.notify();
                                return;
                            };
                            let Ok(max_a) = this
                                .state
                                .projects_ui
                                .screen_max_aspect
                                .value
                                .trim()
                                .parse::<f64>()
                            else {
                                this.state
                                    .set_toast(Fit::Bad, "max_aspect must be a valid number");
                                cx.notify();
                                return;
                            };
                            let mut doc = studio::load_screen_config_doc(&pdir).unwrap_or_default();
                            doc.grade = this.state.projects_ui.screen_grade.clone();
                            doc.min_aspect = min_a;
                            doc.max_aspect = max_a;
                            doc.half_aspect = this.state.projects_ui.display_half_aspect;
                            let op_mode = if this
                                .state
                                .projects_ui
                                .display_mode
                                .eq_ignore_ascii_case("docked")
                            {
                                OperationMode::Docked
                            } else {
                                OperationMode::Handheld
                            };
                            let aspect = this.state.projects_ui.display_aspect.value.clone();
                            match studio::save_screen_config(
                                &pdir,
                                &doc,
                                Some(aspect.as_str()),
                                op_mode,
                            ) {
                                Ok(rep) => {
                                    if let Some(plan) = rep.plan.clone() {
                                        this.state.projects_ui.display_plan = Some(plan);
                                    }
                                    this.state.projects_ui.screen_report = Some(rep);
                                    run_display_plan(this, &proj_ref);
                                    this.state.set_toast(Fit::Ok, "Saved display/screen.toml");
                                }
                                Err(e) => this.state.set_toast(Fit::Bad, e.to_string()),
                            }
                            cx.notify();
                        }
                    }),
                )),
        );
    if let Some(rep) = &app.state.projects_ui.screen_report {
        for e in &rep.errors {
            screen_card = screen_card.child(state_badge(Fit::Bad, e.clone(), p));
        }
        for w in &rep.warnings {
            screen_card = screen_card.child(state_badge(Fit::Warn, w.clone(), p));
        }
    }
    body = body.child(screen_card);

    div().size_full().min_h_0().flex().flex_col().child(body)
}

fn collect_content_recipes(
    app: &MistelApp,
    proj: &studio::StudioProjectInfo,
) -> Vec<(String, PathBuf)> {
    let proj_dir = Path::new(&proj.project_dir);
    let mut by_rel: BTreeMap<String, PathBuf> = BTreeMap::new();

    for raw in &proj.content_recipes {
        let full = PathBuf::from(raw);
        let rel = full
            .strip_prefix(proj_dir)
            .ok()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| {
                let name = full
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("recipe.toml");
                format!("content/{name}")
            });
        by_rel.insert(rel, full);
    }

    for node in &app.state.projects_ui.tree_files {
        if !node.is_dir
            && node.rel_path.starts_with("content/")
            && node.rel_path.to_ascii_lowercase().ends_with(".toml")
        {
            by_rel
                .entry(node.rel_path.clone())
                .or_insert_with(|| proj_dir.join(&node.rel_path));
        }
    }

    by_rel.into_iter().collect()
}

fn is_safe_recipe_id(id: &str) -> bool {
    !id.is_empty()
        && !id.contains('/')
        && !id.contains('\\')
        && !id.contains("..")
        && !id.starts_with('.')
}

/// Renders the Content Patch studio tab for inspecting content files and creating recipes.
pub fn render_tab_content(
    app: &MistelApp,
    proj: &studio::StudioProjectInfo,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &Context<MistelApp>,
) -> Div {
    let _pdir = proj.project_dir.clone();
    let motion_mode = app.state.settings.motion;
    let create_open = app.state.projects_ui.content_create_open;

    let active_layer: &'static str = match app.state.projects_ui.content_layer.trim() {
        "display" => "display",
        "mod" => "mod",
        _ => "kit_content",
    };
    let active_kind: &'static str = match app.state.projects_ui.content_kind.trim() {
        "byml" => "byml",
        "json" => "json",
        "ini" => "ini",
        _ => "msbt",
    };

    let header_bar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(div().flex_1().min_w(px(220.0)).child(render_text_field(
            "proj-recipe-fld",
            &app.state.projects_ui.recipe_path,
            app.state.active_input == Some(InputId::ProjectsRecipePath),
            Some(mono),
            None,
            p,
            focus_input(cx, InputId::ProjectsRecipePath),
        )))
        .child(btn_icon(
            "proj-recipe-pick",
            Some(Icon::Folder),
            "Browse",
            BtnVariant::Secondary,
            None,
            false,
            p,
            dm,
            mono,
            cx.listener(|this, _, _, cx| {
                this.spawn_pick_file(
                    "Choose content recipe or target file",
                    "Recipe / Target",
                    &[
                        "msbt", "byml", "bgyml", "sarc", "szs", "json", "ini", "cfg", "toml",
                    ],
                    cx,
                    |app, file, _cx| {
                        app.state
                            .projects_ui
                            .recipe_path
                            .set_value(file.display().to_string());
                    },
                );
            }),
        ))
        .child(btn_icon(
            "proj-recipe-list",
            Some(Icon::File),
            "Inspect Content",
            BtnVariant::Primary,
            None,
            false,
            p,
            dm,
            mono,
            cx.listener(move |this, _, _, cx| {
                let target_raw = this.state.projects_ui.recipe_path.value.trim().to_string();
                if target_raw.is_empty() {
                    this.state.set_toast(
                        Fit::Warn,
                        "Select a content file or recipe before inspecting.".to_string(),
                    );
                    cx.notify();
                    return;
                }
                let path = PathBuf::from(&target_raw);
                if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
                {
                    match std::fs::read(&path)
                        .map_err(|e| e.to_string())
                        .and_then(|b| {
                            mistel_core::content_patch::validate_recipe_bytes(&target_raw, &b)
                                .map_err(|e| e.to_string())
                        }) {
                        Ok(count) => {
                            this.state.set_toast(
                                Fit::Ok,
                                format!("Valid content recipe ({count} patch entries)."),
                            );
                        }
                        Err(e) => {
                            this.state.set_toast(Fit::Bad, e);
                        }
                    }
                    cx.notify();
                    return;
                }
                match studio::list_content(&path, None) {
                    Ok(rep) => {
                        this.state.projects_ui.content_list = Some(rep);
                    }
                    Err(e) => {
                        this.state.set_toast(Fit::Bad, e.to_string());
                    }
                }
                cx.notify();
            }),
        ))
        .child(btn_icon(
            "proj-content-new-toggle",
            Some(if create_open {
                Icon::WinClose
            } else {
                Icon::Plus
            }),
            if create_open { "Cancel" } else { "New Recipe" },
            BtnVariant::Secondary,
            None,
            false,
            p,
            dm,
            mono,
            cx.listener(|this, _, _, cx| {
                this.state.projects_ui.content_create_open =
                    !this.state.projects_ui.content_create_open;
                cx.notify();
            }),
        ));

    let mut body = div()
        .id("proj-content-scroll")
        .size_full()
        .min_h_0()
        .overflow_y_scroll()
        .p_5()
        .flex()
        .flex_col()
        .gap_4()
        .child(header_bar);

    if create_open {
        let proj_save = proj.clone();
        let form = rule_box(p)
            .p_4()
            .gap_3()
            .child(section_head_icon(
                Some(Icon::Plus),
                "New Content Recipe",
                None,
                p,
            ))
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
                            .child(div().text_xs().text_color(p.ink3).child("Layer"))
                            .child(segment(
                                "content-layer-seg",
                                &[
                                    ("kit_content", "kit_content"),
                                    ("display", "display"),
                                    ("mod", "mod"),
                                ],
                                active_layer,
                                p,
                                motion_mode,
                                cx.listener_val(|this, val: &'static str, _, cx| {
                                    this.state.projects_ui.content_layer = val.to_string();
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_xs().text_color(p.ink3).child("Kind"))
                            .child(segment(
                                "content-kind-seg",
                                &[
                                    ("msbt", "msbt"),
                                    ("byml", "byml"),
                                    ("json", "json"),
                                    ("ini", "ini"),
                                ],
                                active_kind,
                                p,
                                motion_mode,
                                cx.listener_val(|this, val: &'static str, _, cx| {
                                    this.state.projects_ui.content_kind = val.to_string();
                                    cx.notify();
                                }),
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(200.0))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.ink3).child("Recipe ID"))
                            .child(render_text_field(
                                "content-id-fld",
                                &app.state.projects_ui.content_id,
                                app.state.active_input == Some(InputId::ProjectsContentId),
                                Some(mono),
                                None,
                                p,
                                focus_input(cx, InputId::ProjectsContentId),
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(240.0))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.ink3).child("Target File"))
                            .child(render_text_field(
                                "content-target-fld",
                                &app.state.projects_ui.content_target,
                                app.state.active_input == Some(InputId::ProjectsContentTarget),
                                Some(mono),
                                None,
                                p,
                                focus_input(cx, InputId::ProjectsContentTarget),
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(200.0))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.ink3).child("Entry Key"))
                            .child(render_text_field(
                                "content-key-fld",
                                &app.state.projects_ui.content_key,
                                app.state.active_input == Some(InputId::ProjectsContentKey),
                                Some(mono),
                                None,
                                p,
                                focus_input(cx, InputId::ProjectsContentKey),
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(240.0))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.ink3).child("Entry Value"))
                            .child(render_text_field(
                                "content-value-fld",
                                &app.state.projects_ui.content_value,
                                app.state.active_input == Some(InputId::ProjectsContentValue),
                                Some(mono),
                                None,
                                p,
                                focus_input(cx, InputId::ProjectsContentValue),
                            )),
                    ),
            )
            .child(div().flex().justify_end().gap_2().child(btn_icon(
                "content-save-recipe",
                Some(Icon::Save),
                "Save Recipe",
                BtnVariant::Primary,
                None,
                false,
                p,
                dm,
                mono,
                cx.listener(move |this, _, _, cx| {
                    let id = this.state.projects_ui.content_id.value.trim().to_string();
                    let target = this
                        .state
                        .projects_ui
                        .content_target
                        .value
                        .trim()
                        .to_string();
                    let key = this.state.projects_ui.content_key.value.trim().to_string();
                    let value = this.state.projects_ui.content_value.value.clone();

                    if !is_safe_recipe_id(&id) {
                        this.state.set_toast(
                            Fit::Bad,
                            "Recipe ID must be a non-empty filename without path separators.",
                        );
                        cx.notify();
                        return;
                    }
                    if target.is_empty() {
                        this.state
                            .set_toast(Fit::Bad, "Target file path must not be empty.");
                        cx.notify();
                        return;
                    }
                    if key.is_empty() {
                        this.state
                            .set_toast(Fit::Bad, "Entry key must not be empty.");
                        cx.notify();
                        return;
                    }

                    let layer = match this.state.projects_ui.content_layer.trim() {
                        "display" => "display".to_string(),
                        "mod" => "mod".to_string(),
                        _ => "kit_content".to_string(),
                    };
                    let kind = match this.state.projects_ui.content_kind.trim() {
                        "byml" => "byml".to_string(),
                        "json" => "json".to_string(),
                        "ini" => "ini".to_string(),
                        _ => "msbt".to_string(),
                    };

                    let mut entries = BTreeMap::new();
                    entries.insert(key, value);
                    let draft = RecipeDraft {
                        id: id.clone(),
                        layer,
                        when: None,
                        kind,
                        target,
                        expect_sha256: None,
                        expect_format: None,
                        locale: String::new(),
                        entries,
                    };

                    let out_rel = format!("content/{id}.toml");
                    let out_path = Path::new(&proj_save.project_dir).join(&out_rel);
                    match studio::save_recipe(&out_path, &draft, None) {
                        Ok(rep) => {
                            this.state.reload_project_tree_now();
                            if let Some(p_info) = this.state.projects_ui.project.as_mut() {
                                if !p_info
                                    .content_recipes
                                    .iter()
                                    .any(|existing| existing == &rep.output_path)
                                {
                                    p_info.content_recipes.push(rep.output_path.clone());
                                    p_info.content_recipes.sort();
                                }
                            }
                            this.state
                                .projects_ui
                                .recipe_path
                                .set_value(rep.output_path.clone());
                            this.state.projects_ui.content_create_open = false;
                            this.state.projects_ui.content_id.set_value("");
                            this.state.projects_ui.content_target.set_value("");
                            this.state.projects_ui.content_key.set_value("");
                            this.state.projects_ui.content_value.set_value("");
                            let msg = format!("Saved {out_rel} ({} bytes)", rep.bytes);
                            this.state.push_activity(Fit::Ok, "content", msg.clone());
                            this.state.set_toast(Fit::Ok, msg);
                        }
                        Err(e) => {
                            this.state.push_activity(Fit::Bad, "content", e.to_string());
                            this.state.set_toast(Fit::Bad, e.to_string());
                        }
                    }
                    cx.notify();
                }),
            )));

        body = body.child(motion::reveal(
            div().id("content-create-form-box").child(form),
            "content-create-form-anim",
            motion_mode,
        ));
    }

    let recipes = collect_content_recipes(app, proj);
    let selected_idx = app.state.projects_ui.selected_recipe_idx;

    let mut recipes_section = div().flex().flex_col().gap_2().child(section_head_icon(
        Some(Icon::FolderTree),
        "Project Content Recipes",
        Some(tag_chip(recipes.len().to_string(), mono, p).into_any_element()),
        p,
    ));

    if recipes.is_empty() {
        recipes_section = recipes_section.child(rule_box(p).p_4().child(
            div().text_xs().text_color(p.ink3).child(
                "No TOML recipes found under content/. Click New Recipe above to create one.",
            ),
        ));
    } else {
        let mut rbox = rule_box(p);
        for (idx, (rel_path, full_path)) in recipes.into_iter().enumerate() {
            let is_sel = selected_idx == Some(idx);
            let row_full = full_path.clone();
            let inspect_full = full_path.clone();
            let edit_rel = rel_path.clone();
            let proj_edit = proj.clone();

            rbox = rbox.child(
                list_row(
                    ("content-recipe-row", idx),
                    is_sel,
                    p,
                    dm,
                    cx.listener(move |this, _, _, cx| {
                        this.state.projects_ui.selected_recipe_idx = Some(idx);
                        this.state
                            .projects_ui
                            .recipe_path
                            .set_value(row_full.display().to_string());
                        cx.notify();
                    }),
                )
                .child(icon(Icon::File, 14.0, p.ink2))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(p.ink)
                        .child(rel_path),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(btn_icon(
                            ("content-recipe-inspect", idx),
                            Some(Icon::Eye),
                            "Inspect",
                            BtnVariant::Secondary,
                            None,
                            false,
                            p,
                            dm,
                            mono,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.state.projects_ui.selected_recipe_idx = Some(idx);
                                this.state
                                    .projects_ui
                                    .recipe_path
                                    .set_value(inspect_full.display().to_string());
                                if inspect_full
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
                                {
                                    let rel_name = inspect_full
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("recipe.toml")
                                        .to_string();
                                    match std::fs::read(&inspect_full)
                                        .map_err(|e| e.to_string())
                                        .and_then(|b| {
                                            mistel_core::content_patch::validate_recipe_bytes(
                                                &rel_name, &b,
                                            )
                                            .map_err(|e| e.to_string())
                                        }) {
                                        Ok(count) => {
                                            this.state.set_toast(
                                                Fit::Ok,
                                                format!(
                                                    "Valid content recipe ({count} patch entries)."
                                                ),
                                            );
                                        }
                                        Err(e) => {
                                            this.state.set_toast(Fit::Bad, e);
                                        }
                                    }
                                    cx.notify();
                                    return;
                                }
                                match studio::list_content(&inspect_full, None) {
                                    Ok(rep) => {
                                        this.state.projects_ui.content_list = Some(rep);
                                    }
                                    Err(e) => {
                                        this.state.set_toast(Fit::Bad, e.to_string());
                                    }
                                }
                                cx.notify();
                            }),
                        ))
                        .child(btn_icon(
                            ("content-recipe-edit", idx),
                            Some(Icon::Editor),
                            "Edit",
                            BtnVariant::Secondary,
                            None,
                            false,
                            p,
                            dm,
                            mono,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                open_project_file_in_tab(this, &proj_edit, &edit_rel);
                                cx.notify();
                            }),
                        )),
                ),
            );
        }
        recipes_section = recipes_section.child(rbox);
    }

    body = body.child(recipes_section);

    if let Some(list) = &app.state.projects_ui.content_list {
        let mut summary = rule_box(p)
            .px_4()
            .py_2()
            .child(kv_row("Format", list.format.clone(), mono, p))
            .child(kv_row("Entries", list.entry_count.to_string(), mono, p))
            .child(kv_row("Path", list.path.clone(), mono, p));

        if let Some(endian) = &list.endian {
            summary = summary.child(kv_row("Endian", endian.clone(), mono, p));
        }
        if list.was_yaz0 {
            summary = summary.child(kv_row("Compression", "Yaz0", mono, p));
        }

        body = body.child(summary);

        if !list.entries.is_empty() {
            let total = list.entries.len();
            let mut entries_box = rule_box(p).px_4().py_2().child(section_head_icon(
                Some(Icon::File),
                format!("Entries ({total})"),
                None,
                p,
            ));
            for (k, v) in list.entries.iter().take(CONTENT_PREVIEW_LIMIT) {
                entries_box = entries_box.child(kv_row(k.clone(), v.clone(), mono, p));
            }
            if total > CONTENT_PREVIEW_LIMIT {
                entries_box = entries_box.child(div().pt_2().text_xs().text_color(p.ink3).child(
                    format!("Showing first {CONTENT_PREVIEW_LIMIT} of {total} entries."),
                ));
            }
            body = body.child(entries_box);
        } else if !list.archive_members.is_empty() {
            let total = list.archive_members.len();
            let mut members_box = rule_box(p).px_4().py_2().child(section_head_icon(
                Some(Icon::Folder),
                format!("Archive Members ({total})"),
                None,
                p,
            ));
            for m in list.archive_members.iter().take(CONTENT_PREVIEW_LIMIT) {
                members_box = members_box.child(kv_row(
                    m.name.clone(),
                    format!("{} ({} bytes)", m.format, m.size),
                    mono,
                    p,
                ));
            }
            if total > CONTENT_PREVIEW_LIMIT {
                members_box = members_box.child(div().pt_2().text_xs().text_color(p.ink3).child(
                    format!("Showing first {CONTENT_PREVIEW_LIMIT} of {total} members."),
                ));
            }
            body = body.child(members_box);
        }
    }

    div().size_full().min_h_0().flex().flex_col().child(body)
}
