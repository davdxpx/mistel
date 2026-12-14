//! Device Lab tab for Mistel Projects workbench: target discovery, artifact push,
//! save-isolated smoke runs with screenshot preview, seed pulling, log diagnosis,
//! and appending verified device reports to `compat.toml`.

use std::path::PathBuf;

use gpui::{div, prelude::*, px, Context, Div, SharedString};
use mistel_core::lab::{LabTarget, SmokeOptions};
use mistel_core::project::{append_device_report, DeviceReportDraft};
use mistel_core::recomp::{load_recomp_env, recomp_diagnose, RecompDiagnoseOptions};
use mistel_runtime::device::install as adb_install;
use mistel_runtime::studio;

use crate::app::MistelApp;
use crate::components::{
    btn_icon, list_row, rule_box, section_head_icon, segment, state_badge, table_head, tag_chip,
    BtnVariant, Fit,
};
use crate::icons::Icon;
use crate::motion;
use crate::setup::SegmentExt;
use crate::state::{InputId, LastConsoleAction};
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

fn project_slug(proj: &studio::StudioProjectInfo) -> String {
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
    let trimmed = raw_slug.trim_matches('-');
    if trimmed.is_empty() {
        "mistel-kit".to_string()
    } else {
        trimmed.to_string()
    }
}

fn resolve_target_id(app: &MistelApp) -> Option<String> {
    app.state
        .projects_ui
        .selected_target_id
        .clone()
        .or_else(|| {
            app.state
                .projects_ui
                .lab_targets
                .iter()
                .find(|t| t.usable)
                .or_else(|| app.state.projects_ui.lab_targets.first())
                .map(|t| t.id.clone())
        })
}

fn parse_smoke_args(raw: &str, fallback_aspect: &str) -> (u32, Vec<String>) {
    let mut seconds = 20u32;
    let mut aspects = Vec::new();
    for tok in raw.split(|c: char| c.is_whitespace() || c == ',') {
        let t = tok.trim();
        if t.is_empty() {
            continue;
        }
        if let Ok(secs) = t.parse::<u32>() {
            seconds = secs.clamp(5, 300);
        } else {
            aspects.push(t.to_string());
        }
    }
    if aspects.is_empty() {
        let a = fallback_aspect.trim();
        if !a.is_empty() {
            aspects.push(a.to_string());
        }
    }
    (seconds, aspects)
}

fn format_opt_f64(val: Option<f64>, suffix: &str) -> String {
    match val {
        Some(v) if v.is_finite() => {
            if suffix.is_empty() {
                format!("{v:.1}")
            } else {
                format!("{v:.1} {suffix}")
            }
        }
        _ => "-".to_string(),
    }
}

fn device_label_for_target(target: &LabTarget) -> String {
    let model = target
        .metadata
        .get("model")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let maker = target
        .metadata
        .get("maker")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    match (maker, model) {
        (Some(mk), Some(md)) if !md.to_ascii_lowercase().contains(&mk.to_ascii_lowercase()) => {
            format!("{mk} {md}")
        }
        (_, Some(md)) => md.to_string(),
        _ => target.label.clone(),
    }
}

fn spawn_push_artifact(
    app: &mut MistelApp,
    target_id: String,
    artifact_path: PathBuf,
    cx: &mut Context<MistelApp>,
) {
    if app.state.projects_ui.busy {
        return;
    }
    let chosen_adb = app.state.adb_path.as_ref().map(PathBuf::from);
    let managed_dir = adb_install::managed_dir(&app.state.paths.data_dir);

    app.state.projects_ui.busy = true;
    app.state.push_activity(
        Fit::Ok,
        "lab",
        format!("Pushing {} to {}...", artifact_path.display(), target_id),
    );
    cx.notify();

    cx.spawn(async move |entity, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                studio::push_lab_artifact_with_adb(
                    chosen_adb.as_deref(),
                    Some(&managed_dir),
                    &target_id,
                    &artifact_path,
                    false,
                )
                .map_err(|e| e.to_string())
            })
            .await;

        let _ = entity.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    let msg = format!(
                        "Pushed {} ({} bytes) -> {}",
                        rep.artifact_kind, rep.bytes, rep.destination
                    );
                    app.state.projects_ui.lab_push_report = Some(rep);
                    app.state.push_activity(Fit::Ok, "lab", msg.clone());
                    app.state.set_toast(Fit::Ok, msg);
                }
                Err(e) => {
                    app.state.push_activity(Fit::Bad, "lab", e.clone());
                    app.state.set_toast(Fit::Bad, e);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

/// Runs `recomp_diagnose` in a background worker while streaming output to the Console drawer.
pub fn run_diagnose(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    if app.state.projects_ui.busy {
        return;
    }
    let Some(proj) = app.state.projects_ui.project.clone() else {
        app.state.set_toast(Fit::Warn, "Open a project first.");
        cx.notify();
        return;
    };
    let pdir = PathBuf::from(&proj.project_dir);
    let slug = project_slug(&proj);
    let cfg_dir = app.state.paths.config_dir.clone();
    let work = if !app.state.projects_ui.work_dir.value.trim().is_empty() {
        PathBuf::from(app.state.projects_ui.work_dir.value.trim())
    } else if pdir.join("run.log").is_file() {
        pdir
    } else {
        let slug_work = app.state.paths.data_dir.join("work").join(slug);
        if slug_work.join("run.log").is_file() {
            slug_work
        } else {
            pdir
        }
    };

    let runner = app.begin_console_stream(
        "Diagnose Logs",
        "diagnose",
        Some(LastConsoleAction::Diagnose),
    );
    app.state.projects_ui.busy = true;
    app.state
        .push_activity(Fit::Ok, "diagnose", "Started log & engine diagnostics...");
    cx.notify();

    cx.spawn(async move |entity, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                let env = load_recomp_env(&cfg_dir).map_err(|e| e.to_string())?;
                recomp_diagnose(
                    &env,
                    &RecompDiagnoseOptions {
                        log_path: work.join("run.log"),
                        logcat_path: None,
                        exit_info_path: None,
                        tail_lines: 40,
                    },
                    &runner,
                )
                .map_err(|e| e.to_string())
            })
            .await;

        let _ = entity.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            app.end_console_stream();
            match res {
                Ok(rep) => {
                    app.state.push_activity(
                        if rep.ok { Fit::Ok } else { Fit::Warn },
                        "diagnose",
                        format!(
                            "{} ({} recommendation(s))",
                            rep.verdict_label,
                            rep.recommended_actions.len()
                        ),
                    );
                    app.state.projects_ui.diagnose_report = Some(rep);
                    app.state.drawer_open = true;
                }
                Err(e) => {
                    app.state.push_activity(Fit::Bad, "diagnose", e.clone());
                    app.state.set_toast(Fit::Bad, e);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

pub fn render_tab_lab(
    app: &MistelApp,
    proj: &studio::StudioProjectInfo,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &Context<MistelApp>,
) -> Div {
    let pdir = PathBuf::from(&proj.project_dir);
    let slug = project_slug(proj);
    let targets = app.state.projects_ui.lab_targets.clone();
    let sel_id = app.state.projects_ui.selected_target_id.clone();
    let busy = app.state.projects_ui.busy;
    let motion_mode = app.state.settings.motion;
    let compat_open = app.state.projects_ui.lab_compat_open;

    let proj_for_smoke = proj.clone();
    let proj_for_pull = proj.clone();
    let proj_for_compat = proj.clone();

    let mut body = div()
        .id("proj-lab-scroll")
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
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(btn_icon(
                    "proj-lab-discover",
                    Some(Icon::Devices),
                    "Discover Targets",
                    BtnVariant::Primary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let chosen_adb = this.state.adb_path.as_ref().map(PathBuf::from);
                        let managed_dir = adb_install::managed_dir(&this.state.paths.data_dir);
                        let report = studio::discover_lab_with_adb(
                            chosen_adb.as_deref(),
                            Some(&managed_dir),
                        );
                        let list = report.targets;
                        if this.state.projects_ui.selected_target_id.is_none()
                            || !list.iter().any(|t| {
                                Some(&t.id) == this.state.projects_ui.selected_target_id.as_ref()
                            })
                        {
                            this.state.projects_ui.selected_target_id = list
                                .iter()
                                .find(|t| t.usable)
                                .or_else(|| list.first())
                                .map(|t| t.id.clone());
                        }
                        this.state.push_activity(
                            Fit::Ok,
                            "lab",
                            format!("Discovered {} lab target(s).", list.len()),
                        );
                        for diag in &report.diagnostics {
                            this.state.push_activity(Fit::Warn, "lab", diag.clone());
                        }
                        this.state.projects_ui.lab_targets = list;
                        cx.notify();
                    }),
                ))
                .child(btn_icon(
                    "proj-lab-push",
                    Some(Icon::Release),
                    "Push Artifact",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(target_id) = resolve_target_id(this) else {
                            this.state
                                .set_toast(Fit::Warn, "Discover and select a lab target first.");
                            cx.notify();
                            return;
                        };
                        if let Some(artifact) = this
                            .state
                            .projects_ui
                            .last_built_artifact
                            .clone()
                            .filter(|p| p.is_file())
                        {
                            spawn_push_artifact(this, target_id, artifact, cx);
                        } else {
                            this.spawn_pick_file(
                                "Choose artifact to push (.pnk or .nup)",
                                "Mistel / Peanuts Package",
                                &["pnk", "nup"],
                                cx,
                                move |app, path, cx| {
                                    app.state.projects_ui.last_built_artifact = Some(path.clone());
                                    spawn_push_artifact(app, target_id, path, cx);
                                },
                            );
                        }
                    }),
                ))
                .child(btn_icon(
                    "proj-lab-smoke",
                    Some(Icon::Play),
                    "Run Smoke",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(move |this, _, _, cx| {
                        let Some(target_id) = resolve_target_id(this) else {
                            this.state
                                .set_toast(Fit::Warn, "Discover and select a lab target first.");
                            cx.notify();
                            return;
                        };
                        let target_meta = this
                            .state
                            .projects_ui
                            .lab_targets
                            .iter()
                            .find(|t| t.id == target_id)
                            .cloned();
                        let chosen_adb = this.state.adb_path.as_ref().map(PathBuf::from);
                        let managed_dir = adb_install::managed_dir(&this.state.paths.data_dir);
                        let (seconds, aspects) = parse_smoke_args(
                            &this.state.projects_ui.smoke_args.value,
                            &this.state.projects_ui.display_aspect.value,
                        );
                        let dry_run = this.state.projects_ui.smoke_dry_run;
                        let out_dir = this
                            .state
                            .paths
                            .data_dir
                            .join("work")
                            .join(&slug)
                            .join("smoke");
                        let title_id = proj_for_smoke.title_id.clone();

                        this.state.projects_ui.busy = true;
                        this.state.push_activity(
                            Fit::Ok,
                            "smoke",
                            format!("Starting smoke run on {target_id} ({seconds}s)..."),
                        );
                        cx.notify();

                        cx.spawn(async move |entity, cx| {
                            let res = cx
                                .background_executor()
                                .spawn(async move {
                                    studio::run_lab_smoke_with_adb(
                                        chosen_adb.as_deref(),
                                        Some(&managed_dir),
                                        &target_id,
                                        &SmokeOptions {
                                            title_id,
                                            aspects,
                                            seconds,
                                            out_dir: Some(out_dir),
                                            dry_run,
                                        },
                                    )
                                    .map_err(|e| e.to_string())
                                })
                                .await;

                            let _ = entity.update(cx, |app, cx| {
                                app.state.projects_ui.busy = false;
                                match res {
                                    Ok(rep) => {
                                        if app
                                            .state
                                            .projects_ui
                                            .lab_compat_device
                                            .value
                                            .trim()
                                            .is_empty()
                                        {
                                            let dev_name = target_meta
                                                .as_ref()
                                                .map(device_label_for_target)
                                                .unwrap_or_else(|| rep.target_id.clone());
                                            app.state
                                                .projects_ui
                                                .lab_compat_device
                                                .set_value(dev_name);
                                        }
                                        if let Some(fps) = rep.runs.iter().find_map(|r| r.fps_avg) {
                                            if app
                                                .state
                                                .projects_ui
                                                .lab_compat_fps
                                                .value
                                                .trim()
                                                .is_empty()
                                                || !app.state.projects_ui.lab_compat_open
                                            {
                                                app.state
                                                    .projects_ui
                                                    .lab_compat_fps
                                                    .set_value(format!("{fps:.1}"));
                                            }
                                        }

                                        let msg = format!(
                                            "Smoke {}: {} aspect run(s) on {}",
                                            if rep.ok { "passed" } else { "finished" },
                                            rep.runs.len(),
                                            rep.target_id
                                        );
                                        let fit = if rep.ok { Fit::Ok } else { Fit::Warn };
                                        app.state.projects_ui.smoke_report = Some(rep);
                                        app.state.push_activity(fit, "smoke", msg.clone());
                                        app.state.set_toast(fit, msg);
                                    }
                                    Err(e) => {
                                        app.state.push_activity(Fit::Bad, "smoke", e.clone());
                                        app.state.set_toast(Fit::Bad, e);
                                    }
                                }
                                cx.notify();
                            });
                        })
                        .detach();
                    }),
                ))
                .child(btn_icon(
                    "proj-lab-pull-seeds",
                    Some(Icon::Folder),
                    "Pull Seeds",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(move |this, _, _, cx| {
                        let Some(target_id) = resolve_target_id(this) else {
                            this.state
                                .set_toast(Fit::Warn, "Discover and select a lab target first.");
                            cx.notify();
                            return;
                        };
                        let chosen_adb = this.state.adb_path.as_ref().map(PathBuf::from);
                        let managed_dir = adb_install::managed_dir(&this.state.paths.data_dir);
                        let seeds_dir = PathBuf::from(&proj_for_pull.project_dir).join("seeds");
                        let title_id = proj_for_pull.title_id.clone();

                        this.state.projects_ui.busy = true;
                        this.state.push_activity(
                            Fit::Ok,
                            "lab",
                            format!("Pulling prewarm seeds from {target_id}..."),
                        );
                        cx.notify();

                        cx.spawn(async move |entity, cx| {
                            let res = cx
                                .background_executor()
                                .spawn(async move {
                                    studio::pull_lab_seeds_with_adb(
                                        chosen_adb.as_deref(),
                                        Some(&managed_dir),
                                        &target_id,
                                        &title_id,
                                        &seeds_dir,
                                        false,
                                    )
                                    .map_err(|e| e.to_string())
                                })
                                .await;

                            let _ = entity.update(cx, |app, cx| {
                                app.state.projects_ui.busy = false;
                                match res {
                                    Ok(rep) => {
                                        let msg = format!(
                                            "Seeds: {} pulled, {} unchanged -> {}",
                                            rep.pulled_count, rep.skipped_count, rep.out_dir
                                        );
                                        app.state.projects_ui.lab_pull_report = Some(rep);
                                        app.state.reload_project_tree_now();
                                        app.state.push_activity(Fit::Ok, "lab", msg.clone());
                                        app.state.set_toast(Fit::Ok, msg);
                                    }
                                    Err(e) => {
                                        app.state.push_activity(Fit::Bad, "lab", e.clone());
                                        app.state.set_toast(Fit::Bad, e);
                                    }
                                }
                                cx.notify();
                            });
                        })
                        .detach();
                    }),
                ))
                .child(btn_icon(
                    "proj-lab-diagnose",
                    Some(Icon::Terminal),
                    "Diagnose Logs",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        run_diagnose(this, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-lab-compat-toggle",
                    Some(Icon::Plus),
                    "Record to compat.toml",
                    if compat_open {
                        BtnVariant::Primary
                    } else {
                        BtnVariant::Secondary
                    },
                    None,
                    false,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        this.state.projects_ui.lab_compat_open =
                            !this.state.projects_ui.lab_compat_open;
                        cx.notify();
                    }),
                )),
        );

    let mut list = div().flex().flex_col().child(table_head(
        &[
            ("Target", None, false),
            ("Kind", Some(170.0), false),
            ("State", Some(120.0), false),
        ],
        p,
    ));

    if targets.is_empty() {
        list = list.child(
            rule_box(p).p_3p5().child(
                div()
                    .text_xs()
                    .text_color(p.ink3)
                    .child("No lab targets discovered yet. Click Discover Targets to scan ADB and desktop targets."),
            ),
        );
    } else {
        for (i, t) in targets.into_iter().enumerate() {
            let is_sel = sel_id.as_ref() == Some(&t.id);
            let tid = t.id.clone();
            list = list.child(
                list_row(
                    ("lab-tgt-row", i),
                    is_sel,
                    p,
                    dm,
                    cx.listener(move |this, _, _, cx| {
                        this.state.projects_ui.selected_target_id = Some(tid.clone());
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(p.ink)
                        .child(t.label),
                )
                .child(
                    div()
                        .w(px(170.0))
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(p.ink2)
                        .child(t.target),
                )
                .child(div().w(px(120.0)).child(state_badge(
                    if t.usable { Fit::Ok } else { Fit::Warn },
                    if t.usable { "Ready" } else { "Check" },
                    p,
                ))),
            );
        }
    }

    body = body.child(list);

    if let Some(push) = &app.state.projects_ui.lab_push_report {
        let mut strip = rule_box(p)
            .px_3p5()
            .py_2p5()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(state_badge(
                        if push.ok { Fit::Ok } else { Fit::Bad },
                        if push.dry_run {
                            "Push Dry Run"
                        } else if push.pushed {
                            "Artifact Pushed"
                        } else {
                            "Push Status"
                        },
                        p,
                    ))
                    .child(tag_chip(
                        format!("{} ({} bytes)", push.artifact_kind, push.bytes),
                        mono,
                        p,
                    )),
            )
            .child(
                div()
                    .font_family(mono.clone())
                    .text_xs()
                    .text_color(p.ink2)
                    .child(format!("{} -> {}", push.artifact_path, push.destination)),
            );
        if !push.note.trim().is_empty() {
            strip = strip.child(div().text_xs().text_color(p.ink3).child(push.note.clone()));
        }
        body = body.child(strip);
    }

    if let Some(pull) = &app.state.projects_ui.lab_pull_report {
        let mut strip = rule_box(p)
            .px_3p5()
            .py_2p5()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(state_badge(
                        if pull.ok { Fit::Ok } else { Fit::Bad },
                        "Seeds Pulled",
                        p,
                    ))
                    .child(tag_chip(
                        format!(
                            "{} pulled, {} unchanged",
                            pull.pulled_count, pull.skipped_count
                        ),
                        mono,
                        p,
                    )),
            )
            .child(
                div()
                    .font_family(mono.clone())
                    .text_xs()
                    .text_color(p.ink2)
                    .child(pull.out_dir.clone()),
            );
        if !pull.note.trim().is_empty() {
            strip = strip.child(div().text_xs().text_color(p.ink3).child(pull.note.clone()));
        }
        body = body.child(strip);
    }

    if let Some(rep) = &app.state.projects_ui.smoke_report {
        let mut card = rule_box(p).p_4().gap_3().child(section_head_icon(
            Some(Icon::Activity),
            "Smoke Results",
            Some(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(state_badge(
                        if rep.ok { Fit::Ok } else { Fit::Warn },
                        if rep.ok { "OK" } else { "Issues" },
                        p,
                    ))
                    .child(tag_chip(
                        if rep.save_isolated {
                            "save_isolated: true"
                        } else {
                            "save_isolated: false"
                        },
                        mono,
                        p,
                    ))
                    .child(tag_chip(
                        if rep.env_restored {
                            "env_restored: true"
                        } else {
                            "env_restored: false"
                        },
                        mono,
                        p,
                    ))
                    .when(rep.dry_run, |d| d.child(tag_chip("dry_run", mono, p)))
                    .into_any_element(),
            ),
            p,
        ));

        if !rep.warnings.is_empty() {
            let mut warn_box = div().flex().flex_col().gap_1();
            for w in &rep.warnings {
                warn_box = warn_box.child(div().text_xs().text_color(p.warn).child(w.clone()));
            }
            card = card.child(warn_box);
        }

        if rep.runs.is_empty() {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(p.ink3)
                    .child("No aspect runs recorded."),
            );
        } else {
            let mut runs_col = div().flex().flex_col().gap_2();
            for run in &rep.runs {
                let mut run_row = rule_box(p).px_3p5().py_2p5().gap_2().child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(tag_chip(run.aspect.clone(), mono, p))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_3()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.ink2)
                                .child(format!("fps_avg: {}", format_opt_f64(run.fps_avg, "")))
                                .child(format!("fps_p1: {}", format_opt_f64(run.fps_p1, "")))
                                .child(format!(
                                    "temp_c_avg: {}",
                                    format_opt_f64(run.temp_c_avg, "C")
                                ))
                                .child(format!("missing_shaders: {}", run.missing_shaders.len()))
                                .child(format!("errors: {}", run.error_lines.len())),
                        ),
                );

                if let Some(shot_path) = run.screenshot_path.as_ref().filter(|sp| sp.is_file()) {
                    run_row = run_row.child(
                        rule_box(p).p_2().gap_1().child(
                            gpui::img(shot_path.clone())
                                .max_w(px(300.0))
                                .max_h(px(170.0))
                                .rounded(px(4.0)),
                        ),
                    );
                }

                runs_col = runs_col.child(run_row);
            }
            card = card.child(runs_col);
        }

        body = body.child(card);
    }

    if compat_open {
        let status_val: &'static str = match app.state.projects_ui.lab_compat_status.as_str() {
            "in-game" => "in-game",
            "boots" => "boots",
            "menu" => "menu",
            "broken" => "broken",
            _ => "playable",
        };
        let pdir_save = pdir.clone();
        let compat_box = rule_box(p)
            .p_4()
            .gap_3()
            .child(section_head_icon(
                Some(Icon::Save),
                "Append Device Report (compat.toml)",
                None,
                p,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_xs().text_color(p.ink2).child("Status"))
                    .child(segment(
                        "lab-compat-status",
                        &[
                            ("playable", "Playable"),
                            ("in-game", "In-Game"),
                            ("boots", "Boots"),
                            ("menu", "Menu"),
                            ("broken", "Broken"),
                        ],
                        status_val,
                        p,
                        motion_mode,
                        cx.listener_val(|this, val: &'static str, _, cx| {
                            this.state.projects_ui.lab_compat_status = val.to_string();
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(200.0))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.ink3).child("Device"))
                            .child(render_text_field(
                                "lab-compat-device",
                                &app.state.projects_ui.lab_compat_device,
                                app.state.active_input == Some(InputId::ProjectsCompatDevice),
                                Some(mono),
                                None,
                                p,
                                focus_input(cx, InputId::ProjectsCompatDevice),
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(200.0))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.ink3).child("Driver"))
                            .child(render_text_field(
                                "lab-compat-driver",
                                &app.state.projects_ui.lab_compat_driver,
                                app.state.active_input == Some(InputId::ProjectsCompatDriver),
                                Some(mono),
                                None,
                                p,
                                focus_input(cx, InputId::ProjectsCompatDriver),
                            )),
                    )
                    .child(
                        div()
                            .w(px(140.0))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(p.ink3).child("Average FPS"))
                            .child(render_text_field(
                                "lab-compat-fps",
                                &app.state.projects_ui.lab_compat_fps,
                                app.state.active_input == Some(InputId::ProjectsCompatFps),
                                Some(mono),
                                None,
                                p,
                                focus_input(cx, InputId::ProjectsCompatFps),
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xs().text_color(p.ink3).child("Notes"))
                    .child(render_text_field(
                        "lab-compat-notes",
                        &app.state.projects_ui.lab_compat_notes,
                        app.state.active_input == Some(InputId::ProjectsCompatNotes),
                        Some(mono),
                        None,
                        p,
                        focus_input(cx, InputId::ProjectsCompatNotes),
                    )),
            )
            .child(div().flex().justify_end().child(btn_icon(
                "lab-compat-save",
                Some(Icon::Save),
                "Save Report to compat.toml",
                BtnVariant::Primary,
                None,
                false,
                p,
                dm,
                mono,
                cx.listener(move |this, _, _, cx| {
                    let device = this
                        .state
                        .projects_ui
                        .lab_compat_device
                        .value
                        .trim()
                        .to_string();
                    if device.is_empty() {
                        this.state.set_toast(
                            Fit::Warn,
                            "Enter a device name before saving to compat.toml.",
                        );
                        cx.notify();
                        return;
                    }
                    let driver = {
                        let d = this.state.projects_ui.lab_compat_driver.value.trim();
                        if d.is_empty() {
                            None
                        } else {
                            Some(d.to_string())
                        }
                    };
                    let fps_avg = this
                        .state
                        .projects_ui
                        .lab_compat_fps
                        .value
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite());
                    let notes = {
                        let n = this.state.projects_ui.lab_compat_notes.value.trim();
                        if n.is_empty() {
                            None
                        } else {
                            Some(n.to_string())
                        }
                    };
                    let game_version = proj_for_compat
                        .builds
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "1.0.0".to_string());
                    let kit_version =
                        Some(proj_for_compat.version.clone()).filter(|v| !v.trim().is_empty());
                    let draft = DeviceReportDraft {
                        device: device.clone(),
                        soc: None,
                        gpu: None,
                        driver,
                        game_version,
                        kit_version,
                        app_version: None,
                        status: this.state.projects_ui.lab_compat_status.clone(),
                        fps_avg,
                        fps_p1: None,
                        temp_c_avg: None,
                        temp_c_peak: None,
                        power_w_avg: None,
                        cpu_frame_ms: None,
                        gpu_frame_ms: None,
                        ram_peak_mb: None,
                        ram_drift_mb_per_min: None,
                        render_passes_avg: None,
                        screen_shape: None,
                        tested_on: None,
                        notes,
                    };
                    match append_device_report(&pdir_save, &draft) {
                        Ok(_) => {
                            this.state.reload_project_tree_now();
                            this.state.projects_ui.lab_compat_open = false;
                            let msg = format!(
                                "Saved {} report ({}) to compat.toml.",
                                device, draft.status
                            );
                            this.state.push_activity(Fit::Ok, "compat", msg.clone());
                            this.state.set_toast(Fit::Ok, msg);
                        }
                        Err(e) => {
                            let msg = e.to_string();
                            this.state.push_activity(Fit::Bad, "compat", msg.clone());
                            this.state.set_toast(Fit::Bad, msg);
                        }
                    }
                    cx.notify();
                }),
            )));

        body = body.child(motion::reveal(
            div().id("lab-compat-reveal").child(compat_box),
            "lab-compat-anim",
            motion_mode,
        ));
    }

    div().size_full().min_h_0().flex().flex_col().child(body)
}
