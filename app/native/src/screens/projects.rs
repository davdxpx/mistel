//! Universal Project Hub and 5-phase recompilation & kit workbench.
//!
//! Phases:
//!   0: Intake & Survey (`inspect_dump_dir`, `link_project_dump`, `init_project_from_dump`,
//!      `recomp_doctor`, `recomp_probe`, `recomp_survey`, `recomp_ingest`)
//!   1: Build & Profile (`load_runtime_profile`, `save_runtime_profile`, `compile_runtime_profile`,
//!      `load_and_check_patches`, `recomp_build_importer`, `recomp_pack`)
//!   2: Extend -- Content & Display (`list_content`, `preview_content`, `apply_content`, `plan_display`)
//!   3: Device Lab (`discover_lab_with_adb`, `validate_lab_target_with_adb`,
//!      `push_lab_artifact_with_adb`, `pull_lab_seeds_with_adb`, `run_lab_smoke_with_adb`, `recomp_diagnose`)
//!   4: Release & Port (`export_project`, `export_signed_project`, `verify_artifact_with_config`,
//!      `recomp_port_update`, `recomp_next`)

use std::path::{Path, PathBuf};

use gpui::{div, prelude::*, px, AnyElement, Context, Div, SharedString, Window};
use mistel_core::dump::DumpReport;
use mistel_core::dump_link::DumpLinkState;
use mistel_core::lab::{LabTarget, SmokeOptions, TargetKind};
use mistel_core::profile_edit::{
    compile_runtime_profile, load_and_check_patches, load_runtime_profile, save_runtime_profile,
    RuntimeConfigDoc,
};
use mistel_core::recomp::{
    load_recomp_env, recomp_build_importer, recomp_diagnose, recomp_doctor, recomp_ingest,
    recomp_next, recomp_pack, recomp_port_update, recomp_probe, recomp_survey,
    RecompBuildImporterOptions, RecompDiagnoseOptions, RecompEnvConfig, RecompIngestOptions,
    RecompPackOptions, RecompPortUpdateOptions, RecompSurveyOptions, SystemRecompRunner,
};
use mistel_core::trust::{everyone, TrustFile};
use mistel_runtime::device::install as adb_install;
use mistel_runtime::engines::EngineSupport;
use mistel_runtime::settings;
use mistel_runtime::studio::{self, StudioProjectInfo};

use crate::app::MistelApp;
use crate::components::{
    btn_icon, kv_row, list_row, page_head, row_line_icon, rule_box, section_head_icon, segment,
    state_badge, table_head, tag_chip, BtnVariant, Fit,
};
use crate::icons::{icon, Icon};
use crate::motion;
use crate::setup::SegmentExt;
use crate::state::{InputId, MistelState};
use crate::text_input::{render_text_field, TextField};
use crate::theme::{DensityMetrics, Palette};

const MAX_LOG_LINES: usize = 250;
const MEM_MODE_CYCLE: [&str; 3] = ["standard", "large_pool", "sparse_heavy"];

fn push_log(state: &mut MistelState, line: impl Into<String>) {
    state.projects_ui.log_lines.push(line.into());
    if state.projects_ui.log_lines.len() > MAX_LOG_LINES {
        let drop_n = state.projects_ui.log_lines.len() - MAX_LOG_LINES;
        state.projects_ui.log_lines.drain(0..drop_n);
    }
}

fn set_ok(state: &mut MistelState, msg: impl Into<String>) {
    let text = msg.into();
    state.projects_ui.last_error = None;
    push_log(state, text.clone());
    state.set_toast(Fit::Ok, text);
}

fn set_err(state: &mut MistelState, context: &str, err: impl std::fmt::Display) {
    let msg = format!("{context}: {err}");
    state.projects_ui.last_error = Some(msg.clone());
    push_log(state, format!("ERROR {msg}"));
    state.set_toast(Fit::Bad, msg);
}

fn clean_path(raw: &str) -> Option<PathBuf> {
    let t = raw.trim();
    if t.is_empty() {
        None
    } else {
        Some(PathBuf::from(t))
    }
}

fn clean_opt(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn focus_field(
    cx: &Context<MistelApp>,
    id: InputId,
) -> impl Fn(&mut Window, &mut gpui::App) + 'static {
    let entity = cx.entity().downgrade();
    move |window, cx| {
        let _ = entity.update(cx, |this, cx| {
            this.state.active_input = Some(id);
            window.focus(&this.focus_handle, cx);
            cx.notify();
        });
    }
}

fn load_env(state: &MistelState) -> RecompEnvConfig {
    load_recomp_env(&state.paths.config_dir).unwrap_or_default()
}

fn adb_paths(state: &MistelState) -> (Option<PathBuf>, PathBuf) {
    (
        state.settings.adb_path.clone(),
        adb_install::managed_dir(&state.paths.data_dir),
    )
}

fn active_project_dir(state: &MistelState) -> Option<PathBuf> {
    state
        .projects_ui
        .project
        .as_ref()
        .map(|p| PathBuf::from(&p.project_dir))
}

fn active_dump_dir(state: &MistelState) -> Option<PathBuf> {
    clean_path(&state.projects_ui.dump_dir.value).or_else(|| {
        state
            .projects_ui
            .project
            .as_ref()
            .and_then(|p| p.dump.path.as_deref().map(PathBuf::from))
    })
}

fn selected_lab_target(state: &MistelState) -> Option<LabTarget> {
    let targets = &state.projects_ui.lab_targets;
    if targets.is_empty() {
        return None;
    }
    if let Some(sel) = state.devices_ui.selected_serial.as_deref() {
        if let Some(found) = targets
            .iter()
            .find(|t| t.serial.as_deref() == Some(sel) || t.id == sel)
        {
            return Some(found.clone());
        }
    }
    targets
        .iter()
        .find(|t| t.usable)
        .cloned()
        .or_else(|| targets.first().cloned())
}

fn parse_smoke_args(raw: &str, aspect_fallback: &str) -> (u32, Vec<String>) {
    let mut seconds = 20u32;
    let mut aspects = Vec::new();
    for tok in raw.split(|c: char| c.is_whitespace() || c == ',') {
        let t = tok.trim();
        if t.is_empty() {
            continue;
        }
        if let Ok(sec) = t.parse::<u32>() {
            seconds = sec.clamp(1, 120);
        } else if t.contains(':') {
            aspects.push(t.to_string());
        }
    }
    if aspects.is_empty() {
        let fb = aspect_fallback.trim();
        if !fb.is_empty() {
            aspects.push(fb.to_string());
        } else {
            aspects.push("16:9".to_string());
        }
    }
    (seconds, aspects)
}

fn apply_opened_project(state: &mut MistelState, info: StudioProjectInfo) {
    if !info.title_id.is_empty() {
        state.projects_ui.title_id.set_value(&info.title_id);
    }
    if !info.name.is_empty() {
        state.projects_ui.game_name.set_value(&info.name);
    }
    state.projects_ui.out_dir.set_value(&info.project_dir);
    if state.projects_ui.dump_dir.value.trim().is_empty() {
        if let Some(ref dp) = info.dump.path {
            state.projects_ui.dump_dir.set_value(dp);
        }
    }
    if state.projects_ui.recipe_path.value.trim().is_empty() {
        if let Some(first_recipe) = info.content_recipes.first() {
            state.projects_ui.recipe_path.set_value(first_recipe);
        }
    }
    let summary = format!(
        "Opened project {} ({}, {}, engine={}, dump={:?})",
        info.id, info.title_id, info.version, info.engine, info.dump.state
    );
    state.projects_ui.project = Some(info);
    set_ok(state, summary);
}

fn dump_fit_and_label(state: DumpLinkState) -> (Fit, &'static str) {
    match state {
        DumpLinkState::Linked => (Fit::Ok, "Linked"),
        DumpLinkState::Unlinked => (Fit::Off, "Unlinked"),
        DumpLinkState::Missing => (Fit::Bad, "Missing"),
        DumpLinkState::OtherBuild => (Fit::Warn, "Other build"),
        DumpLinkState::OtherTitle => (Fit::Bad, "Wrong game"),
    }
}

#[allow(clippy::too_many_arguments)]
fn labeled_field(
    field_id: &'static str,
    label: &str,
    input_id: InputId,
    field: &TextField,
    active_input: Option<InputId>,
    mono: &SharedString,
    p: &Palette,
    cx: &Context<MistelApp>,
    trailing_btn: Option<AnyElement>,
) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(p.ink2)
                .child(label.to_string()),
        )
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().child(render_text_field(
                    field_id,
                    field,
                    active_input == Some(input_id),
                    Some(mono),
                    None,
                    p,
                    focus_field(cx, input_id),
                )))
                .when_some(trailing_btn, |d, b| d.child(b)),
        )
}

fn spawn_open_project(app: &mut MistelApp, proj_dir: PathBuf, cx: &mut Context<MistelApp>) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let config_dir = app.state.paths.config_dir.clone();
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { studio::open_project_with_links(&proj_dir, &config_dir) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(info) => apply_opened_project(&mut app.state, info),
                Err(e) => set_err(&mut app.state, "Open project failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_init_project(
    app: &mut MistelApp,
    dump_dir: PathBuf,
    out_dir: PathBuf,
    name: Option<String>,
    cx: &mut Context<MistelApp>,
) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let config_dir = app.state.paths.config_dir.clone();
    let targets = match app.state.active_engine().map(|e| e.id.as_str()) {
        Some("peanuts") | None => vec!["peanuts".to_string()],
        Some("mnmf") => vec!["mnmf".to_string()],
        Some(_) => vec!["peanuts".to_string()],
    };
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                let init = studio::init_project_from_dump(
                    &dump_dir, &out_dir, name, targets, None, false,
                )?;
                let opened = studio::open_project_with_links(&init.project_dir, &config_dir)?;
                Ok::<_, mistel_core::Error>((init, opened))
            })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok((init, opened)) => {
                    for w in &init.warnings {
                        push_log(&mut app.state, format!("WARN init: {w}"));
                    }
                    push_log(
                        &mut app.state,
                        format!(
                            "Created {} file(s) at {}",
                            init.created_files.len(),
                            init.project_dir.display()
                        ),
                    );
                    apply_opened_project(&mut app.state, opened);
                }
                Err(e) => set_err(&mut app.state, "Init project failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_inspect_dump(app: &mut MistelApp, dump_dir: PathBuf, cx: &mut Context<MistelApp>) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { studio::inspect_dump_dir(&dump_dir) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    if app.state.projects_ui.title_id.value.trim().is_empty() {
                        if let Some(ref tid) = rep.title_id {
                            app.state.projects_ui.title_id.set_value(tid);
                        }
                    }
                    let summary = format!(
                        "Dump inspected: {} modules, romfs={} files, main={}",
                        rep.modules.len(),
                        rep.romfs.file_count,
                        rep.main_build_id_16.as_deref().unwrap_or("(none)")
                    );
                    app.state.projects_ui.dump_report = Some(rep);
                    set_ok(&mut app.state, summary);
                }
                Err(e) => set_err(&mut app.state, "Inspect dump failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_link_dump(
    app: &mut MistelApp,
    proj_dir: PathBuf,
    dump_dir: PathBuf,
    cx: &mut Context<MistelApp>,
) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let config_dir = app.state.paths.config_dir.clone();
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { studio::link_project_dump(&proj_dir, &dump_dir, &config_dir) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(info) => apply_opened_project(&mut app.state, info),
                Err(e) => set_err(&mut app.state, "Link dump failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_doctor(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let env_cfg = load_env(&app.state);
    cx.notify();

    cx.spawn(async move |this, cx| {
        let rep = cx
            .background_executor()
            .spawn(async move { recomp_doctor(&env_cfg) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            for item in &rep.items {
                let mark = if item.ok {
                    "OK"
                } else if item.required {
                    "MISSING"
                } else {
                    "OPT"
                };
                let path = item.resolved_path.as_deref().unwrap_or("-");
                push_log(
                    &mut app.state,
                    format!("[doctor:{mark}] {} ({path}): {}", item.id, item.detail),
                );
            }
            for w in &rep.warnings {
                push_log(&mut app.state, format!("WARN doctor: {w}"));
            }
            let summary = format!(
                "Doctor: ingest={} survey={} pack={} diagnose={}",
                rep.ready_for_ingest,
                rep.ready_for_survey,
                rep.ready_for_pack,
                rep.ready_for_diagnose
            );
            set_ok(&mut app.state, summary);
            cx.notify();
        });
    })
    .detach();
}

fn spawn_probe(app: &mut MistelApp, inputs: Vec<PathBuf>, cx: &mut Context<MistelApp>) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let env_cfg = load_env(&app.state);
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { recomp_probe(&env_cfg, &inputs, &SystemRecompRunner) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    let count = rep.total_entries;
                    let groups = rep.groups.len();
                    if let Some(first) = rep.groups.first() {
                        if app.state.projects_ui.title_id.value.trim().is_empty() {
                            app.state.projects_ui.title_id.set_value(&first.app_id);
                        }
                        if app.state.projects_ui.game_name.value.trim().is_empty() {
                            app.state.projects_ui.game_name.set_value(&first.name);
                        }
                    }
                    app.state.projects_ui.probe_report = Some(rep);
                    set_ok(
                        &mut app.state,
                        format!("Probe finished: {count} entry(s) across {groups} title group(s)"),
                    );
                }
                Err(e) => set_err(&mut app.state, "Probe failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_survey(app: &mut MistelApp, work_or_exefs: PathBuf, cx: &mut Context<MistelApp>) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let env_cfg = load_env(&app.state);
    cx.notify();

    cx.spawn(async move |this, cx| {
        let opts = RecompSurveyOptions {
            work_or_exefs_dir: work_or_exefs,
            reference_exefs_dir: None,
            dry_run: false,
        };
        let res = cx
            .background_executor()
            .spawn(async move { recomp_survey(&env_cfg, &opts, &SystemRecompRunner) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    let insn_n = rep.insn_counts.len();
                    let syms_n = rep.syms_summary.len();
                    for w in &rep.warnings {
                        push_log(&mut app.state, format!("WARN survey: {w}"));
                    }
                    app.state.projects_ui.survey_report = Some(rep);
                    set_ok(
                        &mut app.state,
                        format!(
                            "Survey complete: {insn_n} instruction metrics, {syms_n} symbol lines"
                        ),
                    );
                }
                Err(e) => set_err(&mut app.state, "Survey failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_ingest(
    app: &mut MistelApp,
    inputs: Vec<PathBuf>,
    out_dir: PathBuf,
    base_title_id: Option<String>,
    cx: &mut Context<MistelApp>,
) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let env_cfg = load_env(&app.state);
    cx.notify();

    cx.spawn(async move |this, cx| {
        let opts = RecompIngestOptions {
            inputs,
            out_dir,
            base_title_id,
            extract_firmware_fonts: false,
            dry_run: false,
        };
        let res = cx
            .background_executor()
            .spawn(async move { recomp_ingest(&env_cfg, &opts, &SystemRecompRunner) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    let nup = rep.nup_path.clone();
                    let mods = rep.extracted_modules.len();
                    if let Some(ref dump_rep) = rep.dump_report {
                        app.state.projects_ui.dump_report = Some(dump_rep.clone());
                    }
                    if app.state.projects_ui.work_dir.value.trim().is_empty() {
                        if let Some(parent) = Path::new(&rep.exefs_dir).parent() {
                            app.state
                                .projects_ui
                                .work_dir
                                .set_value(parent.display().to_string());
                        }
                    }
                    app.state.projects_ui.ingest_report = Some(rep);
                    set_ok(
                        &mut app.state,
                        format!("Ingest complete: {mods} module(s) extracted, container {nup}"),
                    );
                }
                Err(e) => set_err(&mut app.state, "Ingest failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_load_profile(app: &mut MistelApp, proj_dir: PathBuf, cx: &mut Context<MistelApp>) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { load_runtime_profile(&proj_dir) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(doc) => {
                    let msg = format!(
                        "Loaded runtime profile: family={} preset={} mem={} baseline={}",
                        doc.engine_family,
                        doc.engine_preset.as_deref().unwrap_or("(none)"),
                        doc.mem_mode.as_deref().unwrap_or("standard"),
                        doc.engine_baseline
                            .map(|b| b.to_string())
                            .unwrap_or_else(|| "(none)".to_string()),
                    );
                    app.state.projects_ui.runtime_cfg = Some(doc);
                    set_ok(&mut app.state, msg);
                }
                Err(e) => set_err(&mut app.state, "Load profile failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_toggle_and_compile_profile(
    app: &mut MistelApp,
    proj_dir: PathBuf,
    work_dir: Option<PathBuf>,
    toggle_mem_mode: bool,
    cx: &mut Context<MistelApp>,
) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let current_doc = app.state.projects_ui.runtime_cfg.clone();
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                let mut doc = match current_doc {
                    Some(d) => d,
                    None => load_runtime_profile(&proj_dir)?,
                };
                if toggle_mem_mode {
                    let cur = doc.mem_mode.as_deref().unwrap_or("standard");
                    let pos = MEM_MODE_CYCLE.iter().position(|m| *m == cur).unwrap_or(0);
                    let next = MEM_MODE_CYCLE[(pos + 1) % MEM_MODE_CYCLE.len()];
                    doc.mem_mode = Some(next.to_string());
                    doc.present = true;
                    save_runtime_profile(&proj_dir, &doc)?;
                } else if !doc.present {
                    doc.present = true;
                    save_runtime_profile(&proj_dir, &doc)?;
                }
                let out_bin = work_dir.map(|w| w.join("profile.bin"));
                let compiled = compile_runtime_profile(&proj_dir, out_bin.as_deref())?;
                let reloaded = load_runtime_profile(&proj_dir)?;
                Ok::<_, mistel_core::Error>((reloaded, compiled))
            })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok((doc, compiled)) => {
                    app.state.projects_ui.runtime_cfg = Some(doc);
                    let sha_short: String = compiled.sha256.chars().take(12).collect();
                    set_ok(
                        &mut app.state,
                        format!(
                            "Compiled profile.bin ({} bytes, {}, mem={}, sha256={}...)",
                            compiled.byte_len, compiled.magic, compiled.mem_mode, sha_short
                        ),
                    );
                }
                Err(e) => set_err(&mut app.state, "Compile profile failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_check_patches(
    app: &mut MistelApp,
    proj_dir: PathBuf,
    dump_dir: Option<PathBuf>,
    cx: &mut Context<MistelApp>,
) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { load_and_check_patches(&proj_dir, dump_dir.as_deref()) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    let msg = format!(
                        "Patches check: ops={} cuts={} matched={} failed={} dump_checked={}",
                        rep.typed_op_count,
                        rep.raw_cut_count,
                        rep.matched_count,
                        rep.failed_count,
                        rep.dump_checked
                    );
                    app.state.projects_ui.patches_check = Some(rep);
                    set_ok(&mut app.state, msg);
                }
                Err(e) => set_err(&mut app.state, "Check patches failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_build_importer(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let env_cfg = load_env(&app.state);
    cx.notify();

    cx.spawn(async move |this, cx| {
        let opts = RecompBuildImporterOptions {
            build_dir: None,
            dry_run: false,
        };
        let res = cx
            .background_executor()
            .spawn(async move { recomp_build_importer(&env_cfg, &opts, &SystemRecompRunner) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    for note in &rep.notes {
                        push_log(&mut app.state, format!("importer: {note}"));
                    }
                    for w in &rep.warnings {
                        push_log(&mut app.state, format!("WARN importer: {w}"));
                    }
                    app.state.refresh_environment();
                    set_ok(
                        &mut app.state,
                        format!(
                            "Importer built ({}): {}",
                            rep.generator.as_deref().unwrap_or("default"),
                            rep.binary_path.as_deref().unwrap_or(&rep.build_dir)
                        ),
                    );
                }
                Err(e) => set_err(&mut app.state, "Build importer failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_pack(app: &mut MistelApp, inputs: Vec<PathBuf>, cx: &mut Context<MistelApp>) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let env_cfg = load_env(&app.state);
    cx.notify();

    cx.spawn(async move |this, cx| {
        let opts = RecompPackOptions {
            inputs,
            nup_out: None,
            update_version: None,
            any_version: false,
            code_only: false,
            dry_run: false,
        };
        let res = cx
            .background_executor()
            .spawn(async move { recomp_pack(&env_cfg, &opts, &SystemRecompRunner) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    for line in &rep.log_tail {
                        push_log(&mut app.state, format!("[pack] {line}"));
                    }
                    if rep.ok {
                        set_ok(
                            &mut app.state,
                            format!(
                                "Pack succeeded: {}",
                                rep.pack_path.as_deref().unwrap_or("done")
                            ),
                        );
                    } else {
                        set_err(
                            &mut app.state,
                            "Pack finished with errors",
                            format!("exit={} red_lines={}", rep.exit_code, rep.red_lines.len()),
                        );
                    }
                }
                Err(e) => set_err(&mut app.state, "Pack failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_list_content(app: &mut MistelApp, target: PathBuf, cx: &mut Context<MistelApp>) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { studio::list_content(&target, None) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    let msg = format!(
                        "Listed content {} ({}, {} entries, {} members)",
                        rep.path,
                        rep.format,
                        rep.entry_count,
                        rep.archive_members.len()
                    );
                    app.state.projects_ui.content_list = Some(rep);
                    set_ok(&mut app.state, msg);
                }
                Err(e) => set_err(&mut app.state, "List content failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_preview_content(
    app: &mut MistelApp,
    target: PathBuf,
    recipes: Vec<PathBuf>,
    cx: &mut Context<MistelApp>,
) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { studio::preview_content(&target, &recipes, Vec::new(), None) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    let msg = format!(
                        "Recipe preview: format={} applied={} skipped={} diffs={} conflicts={}",
                        rep.format,
                        rep.applied_recipes.len(),
                        rep.skipped_recipes.len(),
                        rep.diffs.len(),
                        rep.conflicts.len()
                    );
                    app.state.projects_ui.content_preview = Some(rep);
                    set_ok(&mut app.state, msg);
                }
                Err(e) => set_err(&mut app.state, "Preview recipe failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_apply_content(
    app: &mut MistelApp,
    input: PathBuf,
    output: PathBuf,
    recipes: Vec<PathBuf>,
    cx: &mut Context<MistelApp>,
) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(
                async move { studio::apply_content(&input, &output, &recipes, Vec::new(), None) },
            )
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    let msg = format!(
                        "Applied content to {} ({} bytes, written={})",
                        rep.output_path, rep.output_bytes, rep.written
                    );
                    app.state.projects_ui.content_preview = Some(rep.merge);
                    set_ok(&mut app.state, msg);
                }
                Err(e) => set_err(&mut app.state, "Apply recipe failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_plan_display(
    app: &mut MistelApp,
    screen_toml: PathBuf,
    aspect: String,
    panes_json: Option<PathBuf>,
    cx: &mut Context<MistelApp>,
) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                studio::plan_display(
                    &screen_toml,
                    &aspect,
                    None,
                    None,
                    panes_json.as_deref(),
                    None,
                )
            })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    let msg = format!(
                        "Display plan {} ({}): {}x{} [{}]",
                        rep.target_spec,
                        rep.grade,
                        rep.resolution.width,
                        rep.resolution.height,
                        rep.resolution.orientation
                    );
                    app.state.projects_ui.display_plan = Some(rep);
                    set_ok(&mut app.state, msg);
                }
                Err(e) => set_err(&mut app.state, "Plan display failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_discover_lab(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let (adb_path, managed_adb) = adb_paths(&app.state);
    cx.notify();

    cx.spawn(async move |this, cx| {
        let rep =
            cx.background_executor()
                .spawn(async move {
                    studio::discover_lab_with_adb(adb_path.as_deref(), Some(&managed_adb))
                })
                .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            app.state.devices_ui.adb_status = rep.adb.clone();
            for d in &rep.diagnostics {
                push_log(&mut app.state, format!("[lab] {d}"));
            }
            let count = rep.targets.len();
            let usable = rep.targets.iter().filter(|t| t.usable).count();
            app.state.projects_ui.lab_targets = rep.targets;
            if app.state.devices_ui.selected_serial.is_none() {
                if let Some(first) = selected_lab_target(&app.state) {
                    app.state.devices_ui.selected_serial = first.serial.or(Some(first.id));
                }
            }
            set_ok(
                &mut app.state,
                format!("Discovered {count} lab target(s) ({usable} usable)"),
            );
            cx.notify();
        });
    })
    .detach();
}

fn spawn_validate_target(app: &mut MistelApp, target_id: String, cx: &mut Context<MistelApp>) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let (adb_path, managed_adb) = adb_paths(&app.state);
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                studio::validate_lab_target_with_adb(
                    adb_path.as_deref(),
                    Some(&managed_adb),
                    &target_id,
                )
            })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(v) => set_ok(
                    &mut app.state,
                    format!(
                        "Target {}: allowed={} checked_on_device={} ({})",
                        v.target_id, v.allowed, v.checked_on_device, v.note
                    ),
                ),
                Err(e) => set_err(&mut app.state, "Validate target failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_push_artifact(
    app: &mut MistelApp,
    target_id: String,
    artifact: PathBuf,
    cx: &mut Context<MistelApp>,
) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let (adb_path, managed_adb) = adb_paths(&app.state);
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                studio::push_lab_artifact_with_adb(
                    adb_path.as_deref(),
                    Some(&managed_adb),
                    &target_id,
                    &artifact,
                    false,
                )
            })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => set_ok(
                    &mut app.state,
                    format!(
                        "Pushed {} ({} bytes) to {} ({})",
                        rep.artifact_kind, rep.bytes, rep.destination, rep.note
                    ),
                ),
                Err(e) => set_err(&mut app.state, "Push artifact failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_pull_seeds(
    app: &mut MistelApp,
    target_id: String,
    title_id: String,
    out_dir: PathBuf,
    cx: &mut Context<MistelApp>,
) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let (adb_path, managed_adb) = adb_paths(&app.state);
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                studio::pull_lab_seeds_with_adb(
                    adb_path.as_deref(),
                    Some(&managed_adb),
                    &target_id,
                    &title_id,
                    &out_dir,
                    false,
                )
            })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    for f in &rep.files {
                        push_log(
                            &mut app.state,
                            format!("[seed:{}] {} -> {}", f.status, f.name, f.local_path),
                        );
                    }
                    set_ok(
                        &mut app.state,
                        format!(
                            "Seeds pull ({}): {} pulled, {} unchanged",
                            rep.title_id, rep.pulled_count, rep.skipped_count
                        ),
                    );
                }
                Err(e) => set_err(&mut app.state, "Pull seeds failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_run_smoke(
    app: &mut MistelApp,
    target_id: String,
    title_id: String,
    seconds: u32,
    aspects: Vec<String>,
    cx: &mut Context<MistelApp>,
) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let (adb_path, managed_adb) = adb_paths(&app.state);
    let out_dir = studio::smoke_run_dir(&app.state.paths.data_dir, &title_id);
    cx.notify();

    cx.spawn(async move |this, cx| {
        let opts = SmokeOptions {
            title_id,
            aspects,
            seconds,
            out_dir: Some(out_dir),
            dry_run: false,
        };
        let res = cx
            .background_executor()
            .spawn(async move {
                studio::run_lab_smoke_with_adb(
                    adb_path.as_deref(),
                    Some(&managed_adb),
                    &target_id,
                    &opts,
                )
            })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    let ok = rep.ok;
                    let run_count = rep.runs.len();
                    for w in &rep.warnings {
                        push_log(&mut app.state, format!("WARN smoke: {w}"));
                    }
                    app.state.projects_ui.smoke_report = Some(rep);
                    if ok {
                        set_ok(
                            &mut app.state,
                            format!("Smoke passed across {run_count} aspect pass(es)"),
                        );
                    } else {
                        set_err(
                            &mut app.state,
                            "Smoke completed with failures",
                            format!("{run_count} aspect pass(es)"),
                        );
                    }
                }
                Err(e) => set_err(&mut app.state, "Run smoke failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_diagnose(app: &mut MistelApp, log_path: PathBuf, cx: &mut Context<MistelApp>) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let env_cfg = load_env(&app.state);
    cx.notify();

    cx.spawn(async move |this, cx| {
        let opts = RecompDiagnoseOptions {
            log_path,
            logcat_path: None,
            exit_info_path: None,
            tail_lines: 40,
        };
        let res = cx
            .background_executor()
            .spawn(async move { recomp_diagnose(&env_cfg, &opts, &SystemRecompRunner) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    let msg = format!(
                        "Diagnose verdict: {} ({}) | error groups={}",
                        rep.verdict_label, rep.verdict_kind, rep.error_group_count
                    );
                    app.state.projects_ui.diagnose_report = Some(rep);
                    set_ok(&mut app.state, msg);
                }
                Err(e) => set_err(&mut app.state, "Diagnose crash failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_export(
    app: &mut MistelApp,
    target: String,
    proj_dir: PathBuf,
    output_path: PathBuf,
    signed_key_id: Option<String>,
    cx: &mut Context<MistelApp>,
) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let config_dir = app.state.paths.config_dir.clone();
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                if let Some(kid) = signed_key_id {
                    let keys = settings::app_keys(&config_dir);
                    let trust = everyone(&keys, &TrustFile::new(&config_dir)).ok();
                    studio::export_signed_project(
                        &target,
                        &proj_dir,
                        &output_path,
                        false,
                        &keys,
                        &kid,
                        trust.as_ref(),
                    )
                } else {
                    studio::export_project(&target, &proj_dir, &output_path, false)
                }
            })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => set_ok(
                    &mut app.state,
                    format!(
                        "Exported {} ({} bytes, signed={}, tier={}) -> {}",
                        rep.target_id,
                        rep.archive_bytes,
                        rep.signed,
                        rep.verify_report.trust_tier,
                        rep.output_path
                    ),
                ),
                Err(e) => set_err(&mut app.state, "Export failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_verify_output(
    app: &mut MistelApp,
    artifact: PathBuf,
    dump_dir: Option<PathBuf>,
    cx: &mut Context<MistelApp>,
) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let config_dir = app.state.paths.config_dir.clone();
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                studio::verify_artifact_with_config(
                    &artifact,
                    dump_dir.as_deref(),
                    None,
                    Some(&config_dir),
                )
            })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    for w in &rep.warnings {
                        push_log(&mut app.state, format!("WARN verify: {w}"));
                    }
                    for e in &rep.errors {
                        push_log(&mut app.state, format!("ERR verify: {e}"));
                    }
                    let id = rep.identity.id.as_deref().unwrap_or("(unnamed)");
                    let ver = rep.identity.version.as_deref().unwrap_or("-");
                    if rep.ok {
                        set_ok(
                            &mut app.state,
                            format!(
                                "Verified {} ({id} v{ver}, tier={})",
                                rep.artifact_kind, rep.trust_tier
                            ),
                        );
                    } else {
                        set_err(
                            &mut app.state,
                            "Verification reported errors",
                            format!("{} error(s), tier={}", rep.errors.len(), rep.trust_tier),
                        );
                    }
                }
                Err(e) => set_err(&mut app.state, "Verify output failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_port_update(
    app: &mut MistelApp,
    proj_dir: PathBuf,
    old_exefs: PathBuf,
    new_exefs: PathBuf,
    cx: &mut Context<MistelApp>,
) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let env_cfg = load_env(&app.state);
    cx.notify();

    cx.spawn(async move |this, cx| {
        let opts = RecompPortUpdateOptions {
            old_exefs_dir: old_exefs,
            new_exefs_dir: new_exefs,
            project_dir: proj_dir,
            version_label: None,
            dry_run: false,
        };
        let res = cx
            .background_executor()
            .spawn(async move { recomp_port_update(&env_cfg, &opts, &SystemRecompRunner) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            match res {
                Ok(rep) => {
                    for item in &rep.ported_items {
                        push_log(
                            &mut app.state,
                            format!(
                                "[port:{}] {} 0x{:X} -> {} ({})",
                                item.method,
                                item.id,
                                item.old_offset,
                                item.new_offset
                                    .map(|o| format!("0x{o:X}"))
                                    .unwrap_or_else(|| "unmatched".to_string()),
                                item.detail
                            ),
                        );
                    }
                    for w in &rep.warnings {
                        push_log(&mut app.state, format!("WARN port: {w}"));
                    }
                    if !rep.build_toml_snippet.trim().is_empty() {
                        push_log(
                            &mut app.state,
                            format!("Build snippet:\n{}", rep.build_toml_snippet.trim()),
                        );
                    }
                    let msg = format!(
                        "Port update: {} -> {} ({} item(s), matched={} failed={})",
                        rep.old_build_id_16.as_deref().unwrap_or("?"),
                        rep.new_build_id_16.as_deref().unwrap_or("?"),
                        rep.ported_items.len(),
                        rep.patches_after.matched_count,
                        rep.patches_after.failed_count
                    );
                    app.state.projects_ui.patches_check = Some(rep.patches_after);
                    set_ok(&mut app.state, msg);
                }
                Err(e) => set_err(&mut app.state, "Port update failed", e),
            }
            cx.notify();
        });
    })
    .detach();
}

fn spawn_next_guide(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    if app.state.projects_ui.busy {
        return;
    }
    app.state.projects_ui.busy = true;
    let env_cfg = load_env(&app.state);
    let proj_dir = active_project_dir(&app.state);
    let work_dir = clean_path(&app.state.projects_ui.work_dir.value);
    cx.notify();

    cx.spawn(async move |this, cx| {
        let rep = cx
            .background_executor()
            .spawn(async move { recomp_next(&env_cfg, proj_dir.as_deref(), work_dir.as_deref()) })
            .await;
        let _ = this.update(cx, |app, cx| {
            app.state.projects_ui.busy = false;
            for st in &rep.stages {
                push_log(
                    &mut app.state,
                    format!(
                        "[rope:{}] {} - {} | {}",
                        st.status, st.id, st.title, st.detail
                    ),
                );
            }
            push_log(&mut app.state, format!("Next CLI: {}", rep.next_command));
            set_ok(
                &mut app.state,
                format!("Next stage: {} ({})", rep.current_stage, rep.next_mcp_tool),
            );
            cx.notify();
        });
    })
    .detach();
}

pub fn render(
    app: &mut MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    cx: &mut Context<MistelApp>,
) -> Div {
    let mono = app.state.fonts.mono.clone();
    let motion_mode = app.state.settings.motion;
    let active_phase = app.state.projects_ui.phase.min(4);
    let busy = app.state.projects_ui.busy;

    let head = render_header(app, p, dm, &mono, cx);
    let meta_and_engines = render_project_and_engine_strip(app, p, dm, &mono, cx);

    let phase_bar = div()
        .w_full()
        .px_6()
        .py_2p5()
        .border_b_1()
        .border_color(p.rule)
        .bg(p.wash)
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_3()
        .child(segment(
            "projects-phase-seg",
            &[
                (0usize, "1 Intake"),
                (1usize, "2 Profile"),
                (2usize, "3 Extend"),
                (3usize, "4 Lab"),
                (4usize, "5 Release"),
            ],
            active_phase,
            p,
            motion_mode,
            cx.listener_val(|this, val: usize, _, cx| {
                this.state.projects_ui.phase = val;
                cx.notify();
            }),
        ))
        .child(if busy {
            state_badge(Fit::Warn, "Working...", p)
        } else {
            state_badge(Fit::Ok, "Ready", p)
        });

    let phase_inner = match active_phase {
        0 => render_phase_0(app, p, dm, &mono, cx),
        1 => render_phase_1(app, p, dm, &mono, cx),
        2 => render_phase_2(app, p, dm, &mono, cx),
        3 => render_phase_3(app, p, dm, &mono, cx),
        _ => render_phase_4(app, p, dm, &mono, cx),
    };

    let revealed_phase = motion::reveal(
        div()
            .id(("projects-phase-wrap", active_phase))
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(phase_inner),
        ("projects-phase-anim", active_phase),
        motion_mode,
    );

    let phase_scroll = div()
        .id("projects-phase-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .px_6()
        .py_4()
        .child(revealed_phase);

    let log_strip = render_log_strip(app, p, dm, &mono, cx);

    div()
        .size_full()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(p.paper)
        .child(head)
        .child(meta_and_engines)
        .child(phase_bar)
        .child(phase_scroll)
        .child(log_strip)
}

fn render_header(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &mut Context<MistelApp>,
) -> Div {
    let busy = app.state.projects_ui.busy;
    let active_engine_name = app
        .state
        .active_engine()
        .map(|e| e.name.clone())
        .unwrap_or_else(|| "Peanuts Native".to_string());

    let (status_fit, status_label) = if let Some(ref proj) = app.state.projects_ui.project {
        (Fit::Ok, format!("{} ({})", proj.name, proj.engine))
    } else {
        (Fit::Off, format!("No project | {active_engine_name}"))
    };

    let next_engine_id = {
        let engines = &app.state.engines;
        let cur_id = app
            .state
            .active_engine()
            .map(|e| e.id.as_str())
            .unwrap_or("peanuts");
        if engines.len() > 1 {
            let idx = engines.iter().position(|e| e.id == cur_id).unwrap_or(0);
            Some(engines[(idx + 1) % engines.len()].id.clone())
        } else {
            None
        }
    };

    let right_actions = div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .child(state_badge(status_fit, status_label, p))
        .when_some(next_engine_id, |d, next_id| {
            d.child(btn_icon(
                "proj-head-switch-eng",
                Some(Icon::Engine),
                format!("Engine: {active_engine_name}"),
                BtnVariant::Ghost,
                None,
                busy,
                p,
                dm,
                mono,
                cx.listener(move |this, _, _, cx| {
                    this.state.select_engine(&next_id);
                    push_log(
                        &mut this.state,
                        format!("Switched active engine to {next_id}"),
                    );
                    cx.notify();
                }),
            ))
        })
        .child(btn_icon(
            "proj-head-open",
            Some(Icon::Folder),
            "Open Project...",
            BtnVariant::Secondary,
            None,
            busy,
            p,
            dm,
            mono,
            cx.listener(|this, _, _, cx| {
                if let Some(folder) = rfd::FileDialog::new()
                    .set_title("Open Mistel project folder")
                    .pick_folder()
                {
                    spawn_open_project(this, folder, cx);
                }
            }),
        ))
        .child(btn_icon(
            "proj-head-new",
            Some(Icon::Plus),
            "New from Dump...",
            BtnVariant::Primary,
            None,
            busy,
            p,
            dm,
            mono,
            cx.listener(|this, _, _, cx| {
                let dump_dir = clean_path(&this.state.projects_ui.dump_dir.value).or_else(|| {
                    rfd::FileDialog::new()
                        .set_title("Select decrypted dump folder (ExeFS + RomFS)")
                        .pick_folder()
                });
                let Some(dump) = dump_dir else {
                    return;
                };
                this.state
                    .projects_ui
                    .dump_dir
                    .set_value(dump.display().to_string());
                let out_dir = clean_path(&this.state.projects_ui.out_dir.value).or_else(|| {
                    rfd::FileDialog::new()
                        .set_title("Select output folder for new project")
                        .pick_folder()
                });
                let Some(out) = out_dir else {
                    return;
                };
                this.state
                    .projects_ui
                    .out_dir
                    .set_value(out.display().to_string());
                let name = clean_opt(&this.state.projects_ui.game_name.value);
                spawn_init_project(this, dump, out, name, cx);
            }),
        ))
        .into_any_element();

    page_head(
        "Projects",
        "Universal project hub and 5-phase recompilation workbench.",
        Some(right_actions),
        p,
    )
}

fn render_project_and_engine_strip(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &mut Context<MistelApp>,
) -> Div {
    let mut strip = div()
        .w_full()
        .px_6()
        .py_2p5()
        .border_b_1()
        .border_color(p.rule)
        .bg(p.paper)
        .flex()
        .flex_col()
        .gap_2();

    if let Some(ref proj) = app.state.projects_ui.project {
        let (dump_fit, dump_state_label) = dump_fit_and_label(proj.dump.state);
        let dump_detail = proj
            .dump
            .matched_version
            .as_deref()
            .map(|v| format!("{dump_state_label} (v{v})"))
            .unwrap_or_else(|| dump_state_label.to_string());

        let meta_bar = div()
            .w_full()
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
                    .child(tag_chip(format!("id: {}", proj.id), mono, p))
                    .child(tag_chip(format!("title_id: {}", proj.title_id), mono, p))
                    .child(tag_chip(format!("v{}", proj.version), mono, p))
                    .child(tag_chip(format!("engine: {}", proj.engine), mono, p))
                    .child(tag_chip(proj.source_format.clone(), mono, p)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(state_badge(dump_fit, format!("Dump: {dump_detail}"), p))
                    .when_some(proj.dump.path.as_ref(), |d, dp| {
                        d.child(
                            div()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.ink3)
                                .child(dp.clone()),
                        )
                    }),
            );
        strip = strip.child(meta_bar);
    }

    let active_eng_id = app
        .state
        .active_engine()
        .map(|e| e.id.clone())
        .unwrap_or_else(|| "peanuts".to_string());
    let mut eng_row = div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(p.ink3)
                .child("ENGINES"),
        );

    for (idx, eng) in app.state.engines.clone().into_iter().enumerate() {
        let is_selected = eng.id == active_eng_id;
        let eng_id = eng.id.clone();
        let chip_label = match eng.support {
            EngineSupport::Ready => {
                if eng.connected {
                    format!("{} ({})", eng.name, eng.artifact_format)
                } else {
                    format!("{} ({} | unlinked)", eng.name, eng.artifact_format)
                }
            }
            EngineSupport::Preview => format!("{} (preview)", eng.name),
        };
        eng_row = eng_row.child(btn_icon(
            ("proj-eng-strip", idx),
            if is_selected {
                Some(Icon::Check)
            } else {
                Some(Icon::Engine)
            },
            chip_label,
            if is_selected {
                BtnVariant::Primary
            } else {
                BtnVariant::Secondary
            },
            None,
            false,
            p,
            dm,
            mono,
            cx.listener(move |this, _, _, cx| {
                this.state.select_engine(&eng_id);
                push_log(&mut this.state, format!("Selected engine {eng_id}"));
                cx.notify();
            }),
        ));
    }

    strip.child(eng_row)
}

fn render_phase_0(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &mut Context<MistelApp>,
) -> Div {
    let ui = &app.state.projects_ui;
    let active_input = app.state.active_input;
    let busy = ui.busy;

    let inputs_box = rule_box(p)
        .p_4()
        .gap_3()
        .child(section_head_icon(
            Some(Icon::Folder),
            "1. Dump & Project Intake",
            None,
            p,
        ))
        .child(labeled_field(
            "proj-fld-dump",
            "Decrypted Dump Folder (ExeFS + RomFS)",
            InputId::ProjectsDumpDir,
            &ui.dump_dir,
            active_input,
            mono,
            p,
            cx,
            Some(
                btn_icon(
                    "proj-browse-dump",
                    Some(Icon::Folder),
                    "Browse...",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        if let Some(folder) = rfd::FileDialog::new()
                            .set_title("Select decrypted dump folder")
                            .pick_folder()
                        {
                            this.state
                                .projects_ui
                                .dump_dir
                                .set_value(folder.display().to_string());
                            cx.notify();
                        }
                    }),
                )
                .into_any_element(),
            ),
        ))
        .child(labeled_field(
            "proj-fld-out",
            "Project Directory",
            InputId::ProjectsOutDir,
            &ui.out_dir,
            active_input,
            mono,
            p,
            cx,
            Some(
                btn_icon(
                    "proj-browse-out",
                    Some(Icon::Folder),
                    "Browse...",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        if let Some(folder) = rfd::FileDialog::new()
                            .set_title("Select project directory")
                            .pick_folder()
                        {
                            this.state
                                .projects_ui
                                .out_dir
                                .set_value(folder.display().to_string());
                            cx.notify();
                        }
                    }),
                )
                .into_any_element(),
            ),
        ))
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .gap_3()
                .child(div().flex_1().min_w(px(220.0)).child(labeled_field(
                    "proj-fld-tid",
                    "Title ID (16 hex)",
                    InputId::ProjectsTitleId,
                    &ui.title_id,
                    active_input,
                    mono,
                    p,
                    cx,
                    None,
                )))
                .child(div().flex_1().min_w(px(220.0)).child(labeled_field(
                    "proj-fld-name",
                    "Game Name",
                    InputId::ProjectsGameName,
                    &ui.game_name,
                    active_input,
                    mono,
                    p,
                    cx,
                    None,
                ))),
        )
        .child(
            div()
                .w_full()
                .pt_2()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(btn_icon(
                    "proj-p0-inspect",
                    Some(Icon::Search),
                    "Inspect Dump",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(dump) = clean_path(&this.state.projects_ui.dump_dir.value) else {
                            set_err(&mut this.state, "Inspect Dump", "set Dump Folder first");
                            cx.notify();
                            return;
                        };
                        spawn_inspect_dump(this, dump, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p0-link",
                    Some(Icon::Link),
                    "Link Dump",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(proj) = active_project_dir(&this.state)
                            .or_else(|| clean_path(&this.state.projects_ui.out_dir.value))
                        else {
                            set_err(
                                &mut this.state,
                                "Link Dump",
                                "open or set a Project Directory first",
                            );
                            cx.notify();
                            return;
                        };
                        let Some(dump) = clean_path(&this.state.projects_ui.dump_dir.value) else {
                            set_err(&mut this.state, "Link Dump", "set Dump Folder first");
                            cx.notify();
                            return;
                        };
                        spawn_link_dump(this, proj, dump, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p0-init",
                    Some(Icon::Plus),
                    "Init Project",
                    BtnVariant::Primary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(dump) = clean_path(&this.state.projects_ui.dump_dir.value) else {
                            set_err(&mut this.state, "Init Project", "set Dump Folder first");
                            cx.notify();
                            return;
                        };
                        let Some(out) = clean_path(&this.state.projects_ui.out_dir.value) else {
                            set_err(
                                &mut this.state,
                                "Init Project",
                                "set Project Directory first",
                            );
                            cx.notify();
                            return;
                        };
                        let name = clean_opt(&this.state.projects_ui.game_name.value);
                        spawn_init_project(this, dump, out, name, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p0-doctor",
                    Some(Icon::Shield),
                    "Doctor",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        spawn_doctor(this, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p0-probe",
                    Some(Icon::Info),
                    "Probe",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(files) = rfd::FileDialog::new()
                            .set_title("Select .nsp, .xci, or .nup files to probe")
                            .pick_files()
                        else {
                            return;
                        };
                        if !files.is_empty() {
                            spawn_probe(this, files, cx);
                        }
                    }),
                ))
                .child(btn_icon(
                    "proj-p0-survey",
                    Some(Icon::Disasm),
                    "Survey",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let target = clean_path(&this.state.projects_ui.work_dir.value)
                            .or_else(|| clean_path(&this.state.projects_ui.dump_dir.value));
                        let Some(dir) = target else {
                            set_err(
                                &mut this.state,
                                "Survey",
                                "set Work Directory (Phase 2) or Dump Folder first",
                            );
                            cx.notify();
                            return;
                        };
                        spawn_survey(this, dir, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p0-ingest",
                    Some(Icon::Tools),
                    "Ingest",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(inputs) = rfd::FileDialog::new()
                            .set_title("Select .nsp, .xci, or .nup files to ingest")
                            .pick_files()
                        else {
                            return;
                        };
                        if inputs.is_empty() {
                            return;
                        }
                        let out_dir =
                            clean_path(&this.state.projects_ui.work_dir.value).or_else(|| {
                                rfd::FileDialog::new()
                                    .set_title("Select work output folder for .nup and ExeFS")
                                    .pick_folder()
                            });
                        let Some(work) = out_dir else {
                            return;
                        };
                        this.state
                            .projects_ui
                            .work_dir
                            .set_value(work.display().to_string());
                        let tid = clean_opt(&this.state.projects_ui.title_id.value);
                        spawn_ingest(this, inputs, work, tid, cx);
                    }),
                )),
        );

    let mut col = div().w_full().flex().flex_col().gap_4().child(inputs_box);

    if let Some(ref dump_rep) = ui.dump_report {
        col = col.child(render_dump_report(dump_rep, p, mono));
    }

    if let Some(ref probe) = ui.probe_report {
        let mut box_el = rule_box(p).p_4().gap_2().child(section_head_icon(
            Some(Icon::Info),
            "Container Probe Report",
            Some(
                state_badge(
                    if probe.ok { Fit::Ok } else { Fit::Warn },
                    format!(
                        "{} entries / {} groups",
                        probe.total_entries,
                        probe.groups.len()
                    ),
                    p,
                )
                .into_any_element(),
            ),
            p,
        ));
        for g in &probe.groups {
            box_el = box_el.child(kv_row(
                format!("{} ({})", g.name, g.app_id),
                format!(
                    "base={} update={} dlc={}",
                    g.has_base,
                    g.latest_update_version
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "none".to_string()),
                    g.dlc_count
                ),
                mono,
                p,
            ));
        }
        col = col.child(box_el);
    }

    if let Some(ref ingest) = ui.ingest_report {
        let box_el = rule_box(p)
            .p_4()
            .gap_2()
            .child(section_head_icon(
                Some(Icon::Tools),
                "Ingest Report",
                Some(
                    state_badge(
                        if ingest.ok { Fit::Ok } else { Fit::Warn },
                        if ingest.ok { "Ingested" } else { "Incomplete" },
                        p,
                    )
                    .into_any_element(),
                ),
                p,
            ))
            .child(kv_row(
                "Title ID",
                ingest.base_title_id.as_deref().unwrap_or("(auto)"),
                mono,
                p,
            ))
            .child(kv_row(".nup Output", &ingest.nup_path, mono, p))
            .child(kv_row("ExeFS Dir", &ingest.exefs_dir, mono, p))
            .child(kv_row(
                "Main Build ID",
                ingest.main_build_id_16.as_deref().unwrap_or("(none)"),
                mono,
                p,
            ))
            .child(kv_row(
                "Extracted Modules",
                if ingest.extracted_modules.is_empty() {
                    "(none)".to_string()
                } else {
                    ingest.extracted_modules.join(", ")
                },
                mono,
                p,
            ));
        col = col.child(box_el);
    }

    if let Some(ref survey) = ui.survey_report {
        let mut box_el = rule_box(p)
            .p_4()
            .gap_2()
            .child(section_head_icon(
                Some(Icon::Disasm),
                "Survey Report",
                Some(
                    state_badge(
                        if survey.ok { Fit::Ok } else { Fit::Warn },
                        format!("{} checklist", survey.checklist.len()),
                        p,
                    )
                    .into_any_element(),
                ),
                p,
            ))
            .child(kv_row("ExeFS Dir", &survey.exefs_dir, mono, p));
        if let Some(ref path) = survey.summary_json_path {
            box_el = box_el.child(kv_row("Summary JSON", path, mono, p));
        }
        for (k, v) in survey.insn_counts.iter().take(12) {
            box_el = box_el.child(kv_row(format!("insn: {k}"), v.to_string(), mono, p));
        }
        for item in &survey.checklist {
            box_el = box_el.child(kv_row(
                format!("[{}] {}", item.status, item.area),
                format!("{} -- {}", item.summary, item.next_hint),
                mono,
                p,
            ));
        }
        col = col.child(box_el);
    }

    col
}

fn render_dump_report(rep: &DumpReport, p: &Palette, mono: &SharedString) -> Div {
    let mut box_el = rule_box(p)
        .p_4()
        .gap_2()
        .child(section_head_icon(
            Some(Icon::Folder),
            "Dump Inspection",
            Some(
                state_badge(
                    if rep.exefs_present {
                        Fit::Ok
                    } else {
                        Fit::Warn
                    },
                    if rep.exefs_present {
                        "ExeFS Ready"
                    } else {
                        "RomFS Only"
                    },
                    p,
                )
                .into_any_element(),
            ),
            p,
        ))
        .child(kv_row("Dump Path", rep.path.display().to_string(), mono, p))
        .child(kv_row(
            "Title ID",
            rep.title_id.as_deref().unwrap_or("(undetected)"),
            mono,
            p,
        ))
        .child(kv_row(
            "Main Build ID (16)",
            rep.main_build_id_16.as_deref().unwrap_or("(none)"),
            mono,
            p,
        ))
        .child(kv_row(
            "RomFS",
            format!(
                "present={} files={} engine={}",
                rep.romfs.present,
                rep.romfs.file_count,
                rep.romfs.engine_hint.as_deref().unwrap_or("(none)")
            ),
            mono,
            p,
        ));

    for m in &rep.modules {
        box_el = box_el.child(kv_row(
            format!("module: {}", m.name),
            format!(
                "{} bytes | valid={} | build={}",
                m.size,
                m.header_valid,
                m.build_id_16.as_deref().unwrap_or("-")
            ),
            mono,
            p,
        ));
    }
    box_el
}

fn render_phase_1(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &mut Context<MistelApp>,
) -> Div {
    let ui = &app.state.projects_ui;
    let active_input = app.state.active_input;
    let busy = ui.busy;

    let controls = rule_box(p)
        .p_4()
        .gap_3()
        .child(section_head_icon(
            Some(Icon::Engine),
            "2. Build, Runtime Profile & Patches",
            None,
            p,
        ))
        .child(labeled_field(
            "proj-fld-work",
            "Recompilation Workspace Directory",
            InputId::ProjectsWorkDir,
            &ui.work_dir,
            active_input,
            mono,
            p,
            cx,
            Some(
                btn_icon(
                    "proj-browse-work",
                    Some(Icon::Folder),
                    "Browse...",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        if let Some(folder) = rfd::FileDialog::new()
                            .set_title("Select recompilation workspace directory")
                            .pick_folder()
                        {
                            this.state
                                .projects_ui
                                .work_dir
                                .set_value(folder.display().to_string());
                            cx.notify();
                        }
                    }),
                )
                .into_any_element(),
            ),
        ))
        .child(
            div()
                .w_full()
                .pt_1()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(btn_icon(
                    "proj-p1-load-prof",
                    Some(Icon::File),
                    "Load Profile",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(proj) = active_project_dir(&this.state) else {
                            set_err(&mut this.state, "Load Profile", "open a project first");
                            cx.notify();
                            return;
                        };
                        spawn_load_profile(this, proj, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p1-toggle-preset",
                    Some(Icon::Refresh),
                    "Toggle Preset / Compile Profile",
                    BtnVariant::Primary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(proj) = active_project_dir(&this.state) else {
                            set_err(&mut this.state, "Compile Profile", "open a project first");
                            cx.notify();
                            return;
                        };
                        let work = clean_path(&this.state.projects_ui.work_dir.value);
                        spawn_toggle_and_compile_profile(this, proj, work, true, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p1-compile-only",
                    Some(Icon::Check),
                    "Compile Profile",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(proj) = active_project_dir(&this.state) else {
                            set_err(&mut this.state, "Compile Profile", "open a project first");
                            cx.notify();
                            return;
                        };
                        let work = clean_path(&this.state.projects_ui.work_dir.value);
                        spawn_toggle_and_compile_profile(this, proj, work, false, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p1-check-patches",
                    Some(Icon::Shield),
                    "Check Patches",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(proj) = active_project_dir(&this.state) else {
                            set_err(&mut this.state, "Check Patches", "open a project first");
                            cx.notify();
                            return;
                        };
                        let dump = active_dump_dir(&this.state);
                        spawn_check_patches(this, proj, dump, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p1-build-imp",
                    Some(Icon::Tools),
                    "Build Importer",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        spawn_build_importer(this, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p1-pack",
                    Some(Icon::Packs),
                    "Pack",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let mut inputs = Vec::new();
                        if let Some(w) = clean_path(&this.state.projects_ui.work_dir.value) {
                            if w.exists() {
                                inputs.push(w);
                            }
                        }
                        if inputs.is_empty() {
                            if let Some(d) = active_dump_dir(&this.state) {
                                if d.exists() {
                                    inputs.push(d);
                                }
                            }
                        }
                        if inputs.is_empty() {
                            if let Some(picked) = rfd::FileDialog::new()
                                .set_title("Select .nsp/.xci/.nup files to pack")
                                .pick_files()
                            {
                                inputs = picked;
                            }
                        }
                        if inputs.is_empty() {
                            return;
                        }
                        spawn_pack(this, inputs, cx);
                    }),
                )),
        );

    let mut col = div().w_full().flex().flex_col().gap_4().child(controls);

    if let Some(ref cfg) = ui.runtime_cfg {
        col = col.child(render_runtime_cfg(cfg, p, mono));
    }

    if let Some(ref patches) = ui.patches_check {
        let fit = if !patches.valid {
            Fit::Bad
        } else if patches.failed_count > 0 {
            Fit::Warn
        } else {
            Fit::Ok
        };
        let mut box_el = rule_box(p)
            .p_4()
            .gap_2()
            .child(section_head_icon(
                Some(Icon::Shield),
                "Patch Rules & Dump Verification",
                Some(
                    state_badge(
                        fit,
                        format!(
                            "matched {} / failed {}",
                            patches.matched_count, patches.failed_count
                        ),
                        p,
                    )
                    .into_any_element(),
                ),
                p,
            ))
            .child(kv_row(
                "Counts",
                format!(
                    "present={} typed_ops={} raw_cuts={} dump_checked={}",
                    patches.present,
                    patches.typed_op_count,
                    patches.raw_cut_count,
                    patches.dump_checked
                ),
                mono,
                p,
            ));

        if let Some(ref err) = patches.parse_error {
            box_el = box_el.child(kv_row("Parse Error", err, mono, p));
        }

        for item in &patches.items {
            let item_fit = match item.status.as_str() {
                "ok" => Fit::Ok,
                "no_dump" | "no_site" => Fit::Warn,
                _ => Fit::Bad,
            };
            box_el = box_el.child(
                div()
                    .w_full()
                    .py_1p5()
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
                            .gap_2()
                            .child(state_badge(item_fit, item.status.clone(), p))
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .text_color(p.ink)
                                    .child(format!(
                                        "{} [{} {} @ {}]",
                                        item.id.as_deref().unwrap_or("(anon)"),
                                        item.kind,
                                        item.op_name,
                                        item.module
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_xs()
                            .text_color(p.ink3)
                            .child(format!("{} | {}", item.site_desc, item.detail)),
                    ),
            );
        }

        col = col.child(box_el);
    }

    col
}

fn render_runtime_cfg(cfg: &RuntimeConfigDoc, p: &Palette, mono: &SharedString) -> Div {
    let mut box_el = rule_box(p)
        .p_4()
        .gap_2()
        .child(section_head_icon(
            Some(Icon::File),
            "Runtime Profile (profile/runtime.toml)",
            Some(
                state_badge(
                    if cfg.present { Fit::Ok } else { Fit::Off },
                    if cfg.present { "Present" } else { "Default" },
                    p,
                )
                .into_any_element(),
            ),
            p,
        ))
        .child(kv_row("Engine Family", &cfg.engine_family, mono, p))
        .child(kv_row(
            "Engine Preset",
            cfg.engine_preset.as_deref().unwrap_or("(none)"),
            mono,
            p,
        ))
        .child(kv_row(
            "Memory Mode",
            cfg.mem_mode.as_deref().unwrap_or("standard"),
            mono,
            p,
        ))
        .child(kv_row(
            "Engine Baseline",
            cfg.engine_baseline
                .map(|v| v.to_string())
                .unwrap_or_else(|| "(none)".to_string()),
            mono,
            p,
        ))
        .child(kv_row(
            "Spin Budget (us)",
            cfg.spin_budget_us
                .map(|v| v.to_string())
                .unwrap_or_else(|| "(default)".to_string()),
            mono,
            p,
        ))
        .child(kv_row(
            "Policy Entries",
            format!(
                "gpu={} nvn={} host={} power={} driver_overrides={}",
                cfg.policies_gpu.len(),
                cfg.policies_nvn.len(),
                cfg.policies_host.len(),
                cfg.policies_power.len(),
                cfg.driver_overrides.len()
            ),
            mono,
            p,
        ));

    for hold in &cfg.engine_holds {
        box_el = box_el.child(kv_row(
            format!("hold: {}", hold.gate),
            &hold.reason,
            mono,
            p,
        ));
    }
    box_el
}

fn collect_recipe_paths(state: &MistelState) -> Option<Vec<PathBuf>> {
    if let Some(p) = clean_path(&state.projects_ui.recipe_path.value) {
        if p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
        {
            return Some(vec![p]);
        }
    }
    if let Some(ref proj) = state.projects_ui.project {
        if !proj.content_recipes.is_empty() {
            return Some(proj.content_recipes.iter().map(PathBuf::from).collect());
        }
    }
    rfd::FileDialog::new()
        .set_title("Select content recipe (.toml) files")
        .pick_files()
        .filter(|v| !v.is_empty())
}

fn render_phase_2(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &mut Context<MistelApp>,
) -> Div {
    let ui = &app.state.projects_ui;
    let active_input = app.state.active_input;
    let busy = ui.busy;

    let content_box = rule_box(p)
        .p_4()
        .gap_3()
        .child(section_head_icon(
            Some(Icon::File),
            "3A. Content Recipes (MSBT / BYML / SARC / JSON / INI)",
            None,
            p,
        ))
        .child(labeled_field(
            "proj-fld-recipe",
            "Recipe (.toml) or Target Content File",
            InputId::ProjectsRecipePath,
            &ui.recipe_path,
            active_input,
            mono,
            p,
            cx,
            Some(
                btn_icon(
                    "proj-browse-recipe",
                    Some(Icon::File),
                    "Browse...",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        if let Some(file) = rfd::FileDialog::new()
                            .set_title("Select content recipe or target file")
                            .pick_file()
                        {
                            this.state
                                .projects_ui
                                .recipe_path
                                .set_value(file.display().to_string());
                            cx.notify();
                        }
                    }),
                )
                .into_any_element(),
            ),
        ))
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(btn_icon(
                    "proj-p2-list",
                    Some(Icon::Search),
                    "List Content",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let picked = clean_path(&this.state.projects_ui.recipe_path.value)
                            .filter(|p| {
                                !p.extension()
                                    .and_then(|e| e.to_str())
                                    .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
                            })
                            .or_else(|| {
                                rfd::FileDialog::new()
                                    .set_title(
                                        "Select content file (.msbt, .sarc, .szs, .json, .ini)",
                                    )
                                    .pick_file()
                            });
                        let Some(target) = picked else {
                            return;
                        };
                        spawn_list_content(this, target, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p2-preview",
                    Some(Icon::Eye),
                    "Preview Recipe",
                    BtnVariant::Primary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(recipes) = collect_recipe_paths(&this.state) else {
                            return;
                        };
                        let target = this
                            .state
                            .projects_ui
                            .content_list
                            .as_ref()
                            .map(|c| PathBuf::from(&c.path))
                            .or_else(|| {
                                rfd::FileDialog::new()
                                    .set_title("Select target content file to preview against")
                                    .pick_file()
                            });
                        let Some(target_path) = target else {
                            return;
                        };
                        spawn_preview_content(this, target_path, recipes, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p2-apply",
                    Some(Icon::Check),
                    "Apply Recipe",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(recipes) = collect_recipe_paths(&this.state) else {
                            return;
                        };
                        let input = this
                            .state
                            .projects_ui
                            .content_list
                            .as_ref()
                            .map(|c| PathBuf::from(&c.path))
                            .or_else(|| {
                                rfd::FileDialog::new()
                                    .set_title("Select input content file")
                                    .pick_file()
                            });
                        let Some(input_path) = input else {
                            return;
                        };
                        let Some(output_path) = rfd::FileDialog::new()
                            .set_title("Save patched content output")
                            .save_file()
                        else {
                            return;
                        };
                        spawn_apply_content(this, input_path, output_path, recipes, cx);
                    }),
                )),
        );

    let display_box = rule_box(p)
        .p_4()
        .gap_3()
        .child(section_head_icon(
            Some(Icon::Sparkles),
            "3B. Native Screen Fill Display Planner",
            None,
            p,
        ))
        .child(labeled_field(
            "proj-fld-aspect",
            "Target Aspect Ratio (e.g. 21:9, 19.5:9, 16:10)",
            InputId::ProjectsDisplayAspect,
            &ui.display_aspect,
            active_input,
            mono,
            p,
            cx,
            Some(
                btn_icon(
                    "proj-p2-plan-display",
                    Some(Icon::Play),
                    "Plan Display",
                    BtnVariant::Primary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let aspect = clean_opt(&this.state.projects_ui.display_aspect.value)
                            .unwrap_or_else(|| "21:9".to_string());
                        let proj_screen = this
                            .state
                            .projects_ui
                            .project
                            .as_ref()
                            .and_then(|p| p.display_config_path.as_deref().map(PathBuf::from))
                            .filter(|p| p.is_file());
                        let screen_toml = proj_screen.or_else(|| {
                            rfd::FileDialog::new()
                                .set_title("Select display/screen.toml")
                                .pick_file()
                        });
                        let Some(screen_path) = screen_toml else {
                            return;
                        };
                        let panes_json = active_project_dir(&this.state)
                            .map(|d| d.join("display").join("panes.json"))
                            .filter(|p| p.is_file());
                        spawn_plan_display(this, screen_path, aspect, panes_json, cx);
                    }),
                )
                .into_any_element(),
            ),
        ));

    let mut col = div()
        .w_full()
        .flex()
        .flex_col()
        .gap_4()
        .child(content_box)
        .child(display_box);

    if let Some(ref cl) = ui.content_list {
        let mut box_el = rule_box(p)
            .p_4()
            .gap_2()
            .child(section_head_icon(
                Some(Icon::File),
                "Content File Listing",
                Some(
                    state_badge(
                        Fit::Ok,
                        format!("{} ({} entries)", cl.format, cl.entry_count),
                        p,
                    )
                    .into_any_element(),
                ),
                p,
            ))
            .child(kv_row("Path", &cl.path, mono, p))
            .child(kv_row("Yaz0", cl.was_yaz0.to_string(), mono, p));
        for m in cl.archive_members.iter().take(12) {
            box_el = box_el.child(kv_row(
                format!("member: {}", m.name),
                format!("{} ({} bytes)", m.format, m.size),
                mono,
                p,
            ));
        }
        for (k, v) in cl.entries.iter().take(12) {
            box_el = box_el.child(kv_row(k.clone(), v.clone(), mono, p));
        }
        col = col.child(box_el);
    }

    if let Some(ref cp) = ui.content_preview {
        let mut box_el = rule_box(p)
            .p_4()
            .gap_2()
            .child(section_head_icon(
                Some(Icon::Eye),
                "Content Recipe Merge Preview",
                Some(
                    state_badge(
                        if cp.conflicts.is_empty() && cp.ok {
                            Fit::Ok
                        } else {
                            Fit::Warn
                        },
                        format!(
                            "{} applied / {} diffs / {} conflicts",
                            cp.applied_recipes.len(),
                            cp.diffs.len(),
                            cp.conflicts.len()
                        ),
                        p,
                    )
                    .into_any_element(),
                ),
                p,
            ))
            .child(kv_row("Changed", cp.changed.to_string(), mono, p));
        for diff in cp.diffs.iter().take(15) {
            box_el = box_el.child(kv_row(
                format!("{} :: {}", diff.target, diff.key),
                format!(
                    "{} -> {}",
                    diff.before.as_deref().unwrap_or("(new)"),
                    diff.after
                ),
                mono,
                p,
            ));
        }
        for conf in &cp.conflicts {
            box_el = box_el.child(kv_row(
                format!("CONFLICT {} :: {}", conf.target, conf.key),
                format!(
                    "winner={} loser={}",
                    conf.winner_recipe_id, conf.loser_recipe_id
                ),
                mono,
                p,
            ));
        }
        col = col.child(box_el);
    }

    if let Some(ref plan) = ui.display_plan {
        let mut box_el = rule_box(p)
            .p_4()
            .gap_2()
            .child(section_head_icon(
                Some(Icon::Sparkles),
                "Display Plan Output",
                Some(
                    state_badge(
                        if plan.ok { Fit::Ok } else { Fit::Warn },
                        format!("{} ({})", plan.grade, plan.target_spec),
                        p,
                    )
                    .into_any_element(),
                ),
                p,
            ))
            .child(kv_row(
                "Resolution",
                format!(
                    "{}x{} (base {}x{}, {}, strategy={})",
                    plan.resolution.width,
                    plan.resolution.height,
                    plan.resolution.base_width,
                    plan.resolution.base_height,
                    plan.resolution.orientation,
                    plan.resolution.strategy
                ),
                mono,
                p,
            ))
            .child(kv_row(
                "Scale & Camera",
                format!(
                    "scale=({:.3}, {:.3}) fov={} movie={} ({:.0}x{:.0})",
                    plan.resolution.aspect_scale_x,
                    plan.resolution.aspect_scale_y,
                    plan.camera.fov_mode,
                    plan.camera.movie.fit_kind,
                    plan.camera.movie.pixels.w,
                    plan.camera.movie.pixels.h
                ),
                mono,
                p,
            ));

        if let Some(ref ui_plan) = plan.ui {
            box_el = box_el.child(kv_row(
                "Safe Area",
                format!(
                    "mode={} live={:.0}x{:.0} safe=({:.1}, {:.1}, {:.1}, {:.1})",
                    ui_plan.ui_mode,
                    ui_plan.live_width,
                    ui_plan.live_height,
                    ui_plan.safe_rect.x,
                    ui_plan.safe_rect.y,
                    ui_plan.safe_rect.w,
                    ui_plan.safe_rect.h
                ),
                mono,
                p,
            ));
            for pane in &ui_plan.panes {
                box_el = box_el.child(kv_row(
                    format!("pane: {} ({}, {})", pane.id, pane.role, pane.anchor),
                    format!(
                        "placed=({:.1}, {:.1}, {:.1}x{:.1}) delta=({:+.1}, {:+.1}) clamped={}",
                        pane.placed.x,
                        pane.placed.y,
                        pane.placed.w,
                        pane.placed.h,
                        pane.delta_x,
                        pane.delta_y,
                        pane.safe_area_clamped
                    ),
                    mono,
                    p,
                ));
            }
            for warn in &ui_plan.warnings {
                box_el = box_el.child(kv_row(
                    format!("WARN pane {} [{}]", warn.pane_id, warn.code),
                    &warn.message,
                    mono,
                    p,
                ));
            }
        }
        col = col.child(box_el);
    }

    col
}

fn render_phase_3(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &mut Context<MistelApp>,
) -> Div {
    let ui = &app.state.projects_ui;
    let active_input = app.state.active_input;
    let busy = ui.busy;
    let sel_target = selected_lab_target(&app.state);

    let actions_box = rule_box(p)
        .p_4()
        .gap_3()
        .child(section_head_icon(
            Some(Icon::Devices),
            "4. Device Lab, Smoke & Crash Diagnosis",
            Some(
                state_badge(
                    if sel_target.as_ref().is_some_and(|t| t.usable) {
                        Fit::Ok
                    } else {
                        Fit::Off
                    },
                    sel_target
                        .as_ref()
                        .map(|t| format!("Selected: {}", t.label))
                        .unwrap_or_else(|| "No target selected".to_string()),
                    p,
                )
                .into_any_element(),
            ),
            p,
        ))
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(btn_icon(
                    "proj-p3-discover",
                    Some(Icon::Refresh),
                    "Discover Targets",
                    BtnVariant::Primary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        spawn_discover_lab(this, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p3-validate",
                    Some(Icon::Shield),
                    "Validate Target",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(t) = selected_lab_target(&this.state) else {
                            set_err(
                                &mut this.state,
                                "Validate Target",
                                "discover and select a target first",
                            );
                            cx.notify();
                            return;
                        };
                        spawn_validate_target(this, t.id, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p3-push",
                    Some(Icon::ArrowRight),
                    "Push Artifact",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(t) = selected_lab_target(&this.state) else {
                            set_err(
                                &mut this.state,
                                "Push Artifact",
                                "discover and select a target first",
                            );
                            cx.notify();
                            return;
                        };
                        let Some(artifact) = rfd::FileDialog::new()
                            .set_title("Select .pnk, .mnmf, or .mncf artifact to push")
                            .pick_file()
                        else {
                            return;
                        };
                        spawn_push_artifact(this, t.id, artifact, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p3-pull",
                    Some(Icon::ArrowLeft),
                    "Pull Seeds",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(t) = selected_lab_target(&this.state) else {
                            set_err(
                                &mut this.state,
                                "Pull Seeds",
                                "discover and select a target first",
                            );
                            cx.notify();
                            return;
                        };
                        let Some(tid) =
                            clean_opt(&this.state.projects_ui.title_id.value).or_else(|| {
                                this.state
                                    .projects_ui
                                    .project
                                    .as_ref()
                                    .map(|p| p.title_id.clone())
                            })
                        else {
                            set_err(
                                &mut this.state,
                                "Pull Seeds",
                                "set Title ID or open a project first",
                            );
                            cx.notify();
                            return;
                        };
                        let out_dir = this
                            .state
                            .projects_ui
                            .project
                            .as_ref()
                            .map(|p| PathBuf::from(&p.seeds_dir))
                            .or_else(|| {
                                rfd::FileDialog::new()
                                    .set_title("Select folder to store pulled seeds")
                                    .pick_folder()
                            });
                        let Some(dest) = out_dir else {
                            return;
                        };
                        spawn_pull_seeds(this, t.id, tid, dest, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p3-diagnose",
                    Some(Icon::Terminal),
                    "Diagnose Crash",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(log_path) = rfd::FileDialog::new()
                            .set_title("Select run log file for diagnosis")
                            .pick_file()
                        else {
                            return;
                        };
                        spawn_diagnose(this, log_path, cx);
                    }),
                )),
        )
        .child(labeled_field(
            "proj-fld-smoke",
            "Smoke Arguments (seconds and/or aspects, e.g. 20 16:9 21:9)",
            InputId::ProjectsSmokeArgs,
            &ui.smoke_args,
            active_input,
            mono,
            p,
            cx,
            Some(
                btn_icon(
                    "proj-p3-smoke",
                    Some(Icon::Play),
                    "Run Smoke",
                    BtnVariant::Primary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(t) = selected_lab_target(&this.state) else {
                            set_err(
                                &mut this.state,
                                "Run Smoke",
                                "discover and select a target first",
                            );
                            cx.notify();
                            return;
                        };
                        let Some(tid) =
                            clean_opt(&this.state.projects_ui.title_id.value).or_else(|| {
                                this.state
                                    .projects_ui
                                    .project
                                    .as_ref()
                                    .map(|p| p.title_id.clone())
                            })
                        else {
                            set_err(
                                &mut this.state,
                                "Run Smoke",
                                "set Title ID or open a project first",
                            );
                            cx.notify();
                            return;
                        };
                        let (secs, aspects) = parse_smoke_args(
                            &this.state.projects_ui.smoke_args.value,
                            &this.state.projects_ui.display_aspect.value,
                        );
                        spawn_run_smoke(this, t.id, tid, secs, aspects, cx);
                    }),
                )
                .into_any_element(),
            ),
        ));

    let mut targets_box = rule_box(p).overflow_hidden().child(table_head(
        &[
            ("Target", None, false),
            ("Kind", Some(110.0), false),
            ("Arch", Some(90.0), false),
            ("Isolation", Some(160.0), false),
            ("Status", Some(120.0), true),
        ],
        p,
    ));

    if ui.lab_targets.is_empty() {
        targets_box = targets_box.child(div().px_6().py_4().text_xs().text_color(p.ink3).child(
            "No lab targets discovered yet. Click Discover Targets to scan ADB and local targets.",
        ));
    } else {
        for (idx, target) in ui.lab_targets.clone().into_iter().enumerate() {
            let is_sel = sel_target.as_ref().is_some_and(|s| s.id == target.id);
            let kind_str = match target.kind {
                TargetKind::AndroidAdb => "android-adb",
                TargetKind::DesktopLocal => "desktop-local",
            };
            let fit = if target.usable { Fit::Ok } else { Fit::Bad };
            let status_txt = if target.usable {
                "Usable"
            } else {
                target.reason.as_deref().unwrap_or("Blocked")
            };
            let sel_key = target.serial.clone().unwrap_or_else(|| target.id.clone());
            let label_txt = target.label.clone();
            let sub_txt = format!("{} | {}", target.id, target.target);

            targets_box = targets_box.child(
                list_row(
                    ("proj-lab-row", idx),
                    is_sel,
                    p,
                    dm,
                    cx.listener(move |this, _, _, cx| {
                        this.state.devices_ui.selected_serial = Some(sel_key.clone());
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
                                .text_sm()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .child(label_txt),
                        )
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.ink3)
                                .child(sub_txt),
                        ),
                )
                .child(
                    div()
                        .w(px(110.0))
                        .flex_none()
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(p.ink2)
                        .child(kind_str),
                )
                .child(
                    div()
                        .w(px(90.0))
                        .flex_none()
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(p.ink2)
                        .child(target.arch),
                )
                .child(
                    div()
                        .w(px(160.0))
                        .flex_none()
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(p.ink3)
                        .child(format!(
                            "{}={}",
                            target.save_isolation.env_var, target.save_isolation.strategy
                        )),
                )
                .child(
                    div()
                        .w(px(120.0))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .child(state_badge(fit, status_txt.to_string(), p)),
                ),
            );
        }
    }

    let mut col = div()
        .w_full()
        .flex()
        .flex_col()
        .gap_4()
        .child(actions_box)
        .child(targets_box);

    if let Some(ref smoke) = ui.smoke_report {
        let mut box_el = rule_box(p)
            .p_4()
            .gap_2()
            .child(section_head_icon(
                Some(Icon::Play),
                "Smoke Run Report",
                Some(
                    state_badge(
                        if smoke.ok { Fit::Ok } else { Fit::Bad },
                        if smoke.ok { "Passed" } else { "Failed" },
                        p,
                    )
                    .into_any_element(),
                ),
                p,
            ))
            .child(kv_row(
                "Target & Save",
                format!(
                    "{} | save_isolated={} env_restored={}",
                    smoke.target_id, smoke.save_isolated, smoke.env_restored
                ),
                mono,
                p,
            ));
        for run in &smoke.runs {
            box_el = box_el.child(kv_row(
                format!("aspect {}", run.aspect),
                format!(
                    "started={} stopped={} fps_avg={} fps_p1={} temp_peak={} errors={}",
                    run.started,
                    run.stopped,
                    run.fps_avg
                        .map(|v| format!("{v:.1}"))
                        .unwrap_or_else(|| "-".to_string()),
                    run.fps_p1
                        .map(|v| format!("{v:.1}"))
                        .unwrap_or_else(|| "-".to_string()),
                    run.temp_c_peak
                        .map(|v| format!("{v:.1}C"))
                        .unwrap_or_else(|| "-".to_string()),
                    run.error_lines.len()
                ),
                mono,
                p,
            ));
        }
        col = col.child(box_el);
    }

    if let Some(ref diag) = ui.diagnose_report {
        let mut box_el = rule_box(p)
            .p_4()
            .gap_2()
            .child(section_head_icon(
                Some(Icon::Terminal),
                "Crash Diagnosis",
                Some(
                    state_badge(
                        if diag.ok { Fit::Ok } else { Fit::Bad },
                        format!("{} ({})", diag.verdict_label, diag.verdict_kind),
                        p,
                    )
                    .into_any_element(),
                ),
                p,
            ))
            .child(kv_row(
                "Stage",
                format!(
                    "{} {}",
                    diag.stage_number
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "-".to_string()),
                    diag.stage_name.as_deref().unwrap_or("")
                ),
                mono,
                p,
            ));
        if let Some(ref s) = diag.verdict_sentence {
            box_el = box_el.child(kv_row("Verdict", s, mono, p));
        }
        if let Some(ref c) = diag.verdict_cause {
            box_el = box_el.child(kv_row("Cause", c, mono, p));
        }
        if let Some(ref crash) = diag.crash_text {
            box_el = box_el.child(kv_row("Crash", crash, mono, p));
        }
        if let Some(ref frame) = diag.first_game_frame {
            box_el = box_el.child(kv_row("First Game Frame", frame, mono, p));
        }
        for act in &diag.recommended_actions {
            box_el = box_el.child(kv_row(
                format!("fix [{}]", act.area),
                format!("{} -- {}", act.action, act.reason),
                mono,
                p,
            ));
        }
        col = col.child(box_el);
    }

    col
}

fn render_phase_4(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &mut Context<MistelApp>,
) -> Div {
    let busy = app.state.projects_ui.busy;
    let first_key = app
        .state
        .settings_ui
        .key_rows
        .iter()
        .find(|k| k.keychain && k.info.state == "active")
        .or_else(|| app.state.settings_ui.key_rows.iter().find(|k| k.keychain))
        .or_else(|| app.state.settings_ui.key_rows.first())
        .cloned();

    let key_badge = match &first_key {
        Some(k) if k.keychain => state_badge(
            Fit::Ok,
            format!("Key: {} ({})", k.info.name, k.info.key_id),
            p,
        ),
        Some(k) => state_badge(
            Fit::Warn,
            format!("Key locked: {} ({})", k.info.name, k.info.key_id),
            p,
        ),
        None => state_badge(Fit::Warn, "No own signing key configured", p),
    };

    let release_box = rule_box(p)
        .p_4()
        .gap_3()
        .child(section_head_icon(
            Some(Icon::Release),
            "5. Export, Sign, Verify, Port Update & Rope",
            Some(key_badge.into_any_element()),
            p,
        ))
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(btn_icon(
                    "proj-p4-export-unsigned",
                    Some(Icon::Release),
                    "Export Unsigned",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(proj) = active_project_dir(&this.state) else {
                            set_err(&mut this.state, "Export Unsigned", "open a project first");
                            cx.notify();
                            return;
                        };
                        let default_name = this
                            .state
                            .projects_ui
                            .project
                            .as_ref()
                            .map(|p| format!("{}-{}.pnk", p.title_id, p.version))
                            .unwrap_or_else(|| "kit.pnk".to_string());
                        let Some(out) = rfd::FileDialog::new()
                            .set_title("Export unsigned .pnk kit")
                            .set_file_name(default_name)
                            .save_file()
                        else {
                            return;
                        };
                        spawn_export(this, "peanuts".to_string(), proj, out, None, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p4-export-signed",
                    Some(Icon::Key),
                    "Export Signed",
                    BtnVariant::Primary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(proj) = active_project_dir(&this.state) else {
                            set_err(&mut this.state, "Export Signed", "open a project first");
                            cx.notify();
                            return;
                        };
                        let chosen_key = this
                            .state
                            .settings_ui
                            .key_rows
                            .iter()
                            .find(|k| k.keychain && k.info.state == "active")
                            .or_else(|| {
                                this.state
                                    .settings_ui
                                    .key_rows
                                    .iter()
                                    .find(|k| k.keychain)
                            });
                        let Some(key_row) = chosen_key else {
                            set_err(
                                &mut this.state,
                                "Export Signed",
                                "no unlocked signing key found; create or unlock one in Settings -> Signing & Trust",
                            );
                            cx.notify();
                            return;
                        };
                        let kid = key_row.info.key_id.clone();
                        let default_name = this
                            .state
                            .projects_ui
                            .project
                            .as_ref()
                            .map(|p| format!("{}-{}.pnk", p.title_id, p.version))
                            .unwrap_or_else(|| "kit-signed.pnk".to_string());
                        let Some(out) = rfd::FileDialog::new()
                            .set_title("Export signed .pnk kit")
                            .set_file_name(default_name)
                            .save_file()
                        else {
                            return;
                        };
                        spawn_export(this, "peanuts".to_string(), proj, out, Some(kid), cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p4-verify",
                    Some(Icon::Shield),
                    "Verify Output",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(artifact) = rfd::FileDialog::new()
                            .set_title("Select .pnk, .mnmf, or .mncf artifact to verify")
                            .pick_file()
                        else {
                            return;
                        };
                        let dump = active_dump_dir(&this.state);
                        spawn_verify_output(this, artifact, dump, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p4-port",
                    Some(Icon::Port),
                    "Port Update",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        let Some(proj) = active_project_dir(&this.state) else {
                            set_err(&mut this.state, "Port Update", "open a project first");
                            cx.notify();
                            return;
                        };
                        let old_dir = active_dump_dir(&this.state).or_else(|| {
                            rfd::FileDialog::new()
                                .set_title("Select OLD version ExeFS or dump folder")
                                .pick_folder()
                        });
                        let Some(old_exefs) = old_dir else {
                            return;
                        };
                        let Some(new_exefs) = rfd::FileDialog::new()
                            .set_title("Select NEW version ExeFS or dump folder")
                            .pick_folder()
                        else {
                            return;
                        };
                        spawn_port_update(this, proj, old_exefs, new_exefs, cx);
                    }),
                ))
                .child(btn_icon(
                    "proj-p4-next",
                    Some(Icon::ArrowRight),
                    "Next Step Guide",
                    BtnVariant::Secondary,
                    None,
                    busy,
                    p,
                    dm,
                    mono,
                    cx.listener(|this, _, _, cx| {
                        spawn_next_guide(this, cx);
                    }),
                )),
        )
        .child(kv_row(
            "Signing Trust",
            format!(
                "keychain={} | own_keys={} | trusted_keys={}",
                app.state.keychain.ok,
                app.state.settings_ui.key_rows.len(),
                app.state.settings_ui.trust_list.len()
            ),
            mono,
            p,
        ));

    let mut col = div().w_full().flex().flex_col().gap_4().child(release_box);

    if let Some(ref proj) = app.state.projects_ui.project {
        col = col.child(
            rule_box(p)
                .p_4()
                .gap_2()
                .child(section_head_icon(
                    Some(Icon::Info),
                    "Project Release Context",
                    None,
                    p,
                ))
                .child(kv_row("Project Dir", &proj.project_dir, mono, p))
                .child(kv_row("Manifest", &proj.manifest_path, mono, p))
                .child(kv_row(
                    "Builds",
                    if proj.builds.is_empty() {
                        "(none)".to_string()
                    } else {
                        proj.builds.join(", ")
                    },
                    mono,
                    p,
                ))
                .child(kv_row("Seeds Dir", &proj.seeds_dir, mono, p)),
        );
    } else {
        col = col.child(rule_box(p).child(row_line_icon(
            Some(Icon::Info),
            "No active project",
            "Open an existing project or initialize one from a dump in Phase 1 before exporting.",
            tag_chip("idle", mono, p).into_any_element(),
            p,
            dm,
        )));
    }

    col
}

fn render_log_strip(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &mut Context<MistelApp>,
) -> Div {
    let ui = &app.state.projects_ui;

    let header = div()
        .w_full()
        .px_6()
        .py_1p5()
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
                .gap_2()
                .child(icon(Icon::Terminal, 13.0, p.ink3))
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(p.ink3)
                        .child("DIAGNOSTIC LOG"),
                )
                .child(tag_chip(format!("{} lines", ui.log_lines.len()), mono, p)),
        )
        .child(btn_icon(
            "proj-clear-log",
            Some(Icon::Trash),
            "Clear",
            BtnVariant::Ghost,
            None,
            ui.log_lines.is_empty() && ui.last_error.is_none(),
            p,
            dm,
            mono,
            cx.listener(|this, _, _, cx| {
                this.state.projects_ui.log_lines.clear();
                this.state.projects_ui.last_error = None;
                cx.notify();
            }),
        ));

    let mut scroll = div()
        .id("projects-log-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .px_6()
        .py_2()
        .flex()
        .flex_col()
        .gap_1();

    if let Some(ref err) = ui.last_error {
        scroll = scroll.child(
            div()
                .w_full()
                .px_2p5()
                .py_1p5()
                .rounded(px(4.0))
                .border_1()
                .border_color(p.bad_line)
                .bg(p.bad_bg)
                .font_family(mono.clone())
                .text_xs()
                .text_color(p.bad)
                .child(format!("LAST ERROR: {err}")),
        );
    }

    if ui.log_lines.is_empty() {
        scroll = scroll.child(
            div()
                .font_family(mono.clone())
                .text_xs()
                .text_color(p.ink3)
                .child("No workbench output yet."),
        );
    } else {
        for line in &ui.log_lines {
            let color = if line.starts_with("ERROR") || line.starts_with("ERR ") {
                p.bad
            } else if line.starts_with("WARN") {
                p.warn
            } else {
                p.ink2
            };
            scroll = scroll.child(
                div()
                    .font_family(mono.clone())
                    .text_xs()
                    .text_color(color)
                    .child(line.clone()),
            );
        }
    }

    div()
        .w_full()
        .h(px(164.0))
        .flex_none()
        .border_t_1()
        .border_color(p.rule)
        .bg(p.paper)
        .flex()
        .flex_col()
        .child(header)
        .child(scroll)
}
