// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx

//! Non-destructive, round-trip-safe workflows for kit authoring:
//! - Custom FPS (`[pacing]`, `[policies.host].audio_clock`, `fps_interval` / `fps_step` / `fpslocker_plan`)
//! - Options, sharpness/upscaling policies, and driver recommendations (`[[options]]`, `[[driver_rules]]`)
//! - Automatic `CompatFeatures` derivation and drift audit against `compat.toml`

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use pnk::reports::{driver_kind, gpu_name};
use pnk::{
    parse_compat_report, parse_patches, parse_runtime_config, parse_runtime_toml, parse_screen_config, RuntimeProfile,
    ScreenFillGrade,
};
use serde::{Deserialize, Serialize};
use toml_edit as te;

use crate::display_plan::{
    parse_aspect_with_half, plan_display_from_config, DisplayPlanReport, OperationMode, SafeInsets,
};
use crate::error::{io_error, read, write_atomic, Error, Result};
use crate::profile_edit::{
    check_patches_bytes_against_dump, preview_typed_patch_op, upsert_typed_patch_op, PatchOpDraft, PatchesCheckReport,
};
use crate::project::load_project_manifest as load_project;
use crate::toml_roundtrip::{
    ensure_table, parse_doc, render_doc, set_or_remove_bool, set_or_remove_in_nested_table, set_or_remove_int,
    set_or_remove_str, set_or_remove_value,
};

const VALID_PRESENT_INTERVALS: [&str; 2] = ["game", "display"];
const VALID_AUDIO_CLOCKS: [&str; 4] = ["frames", "own", "wall", "hybrid"];
const VALID_OPTION_SCOPES: [&str; 2] = ["restart", "live"];

/// Editable Custom FPS settings backed by `profile/runtime.toml` (`[pacing]` + `[policies.host]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FpsConfigDoc {
    pub fps_limit: u16,
    pub fps_limit_max: u16,
    pub fps_limit_min: u16,
    pub fps_target: u16,
    #[serde(default)]
    pub fps_modes: Vec<u16>,
    pub present_interval: String,
    pub fps_limit_present: bool,
    pub fps_hold: bool,
    #[serde(default)]
    pub fps_decouple: Option<String>,
    pub fps_owned_default: bool,
    pub fps_step_elapsed: bool,
    pub audio_clock: String,
    pub audio_feeder_ring: bool,
    /// Optional `fpslocker` / `fpslocker_plan` reference validated against `[builds]` and patches.
    #[serde(default)]
    pub fpslocker_plan: Vec<String>,
    /// Optional typed FPS patch operation (`fps_interval` or `fps_step`) to validate/upsert.
    #[serde(default)]
    pub patch_draft: Option<PatchOpDraft>,
}

impl Default for FpsConfigDoc {
    fn default() -> Self {
        Self {
            fps_limit: 0,
            fps_limit_max: 0,
            fps_limit_min: 0,
            fps_target: 0,
            fps_modes: Vec::new(),
            present_interval: "game".to_string(),
            fps_limit_present: false,
            fps_hold: true,
            fps_decouple: None,
            fps_owned_default: false,
            fps_step_elapsed: false,
            audio_clock: "frames".to_string(),
            audio_feeder_ring: true,
            fpslocker_plan: Vec::new(),
            patch_draft: None,
        }
    }
}

/// Preview / save validation report for the Custom FPS workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FpsWorkflowReport {
    pub ok: bool,
    pub written: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub preview_toml: String,
    pub patch_check: Option<PatchesCheckReport>,
}

/// Editable player-facing option entry (`[[options]]` in `profile/runtime.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameOptionDoc {
    pub id: String,
    pub label: String,
    pub description: String,
    #[serde(default)]
    pub default: bool,
    #[serde(default = "default_restart_scope")]
    pub scope: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub implies: Option<String>,
    #[serde(default)]
    pub needs: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub bind_patch_set: Option<String>,
}

fn default_restart_scope() -> String {
    "restart".to_string()
}

/// One structured action entry inside a `[[driver_rules]]` rule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverActionDoc {
    /// `"driver"`, `"option"`, or `"setting"`.
    pub kind: String,
    pub key: String,
    pub value: String,
}

/// Editable driver/GPU rule (`[[driver_rules]]` in `profile/runtime.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverRuleDoc {
    #[serde(default)]
    pub any: bool,
    #[serde(default)]
    pub driver_id: Option<u32>,
    #[serde(default)]
    pub driver_version: Option<String>,
    #[serde(default)]
    pub driver_version_expr: Vec<String>,
    #[serde(default)]
    pub gpu_vendor: Option<u32>,
    #[serde(default)]
    pub gpu_device: Option<u32>,
    #[serde(default)]
    pub gpu_device_mask: Option<String>,
    #[serde(default)]
    pub features: BTreeMap<String, String>,
    #[serde(default)]
    pub raw_terms: Vec<String>,
    #[serde(default)]
    pub recommend: Option<String>,
    #[serde(default)]
    pub set_option: Option<String>,
    #[serde(default)]
    pub set_policy: Option<String>,
    #[serde(default)]
    pub actions: Vec<DriverActionDoc>,
    #[serde(default)]
    pub note: Option<String>,
}

/// Combined Options, Sharpness/Upscaling policy, and driver recommendation document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionsWorkflowDoc {
    #[serde(default)]
    pub options: Vec<GameOptionDoc>,
    #[serde(default)]
    pub driver_rules: Vec<DriverRuleDoc>,
    /// Optional GPU/driver policy overrides (for example sharpness/upscaling/resolution keys).
    #[serde(default)]
    pub display_policies: BTreeMap<String, String>,
}

/// One driver rule evaluation match for a target GPU and driver.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverRuleMatch {
    pub rule_index: usize,
    pub matched: bool,
    pub reason: String,
    pub recommend: Option<String>,
    pub set_option: Option<String>,
    pub set_policy: Option<String>,
    #[serde(default)]
    pub actions: Vec<DriverActionDoc>,
    pub note: Option<String>,
}

/// Preview / save report for the Options / Sharpness / Recommend workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionsWorkflowReport {
    pub ok: bool,
    pub written: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub display_schema_ok: bool,
    pub preview_toml: String,
    pub gpu_group: Option<String>,
    pub driver_kind: Option<String>,
    pub rule_matches: Vec<DriverRuleMatch>,
}

/// Automatically derived `CompatFeatures` summary aligned with `PLAN-0.3.0.md`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DerivedCompatFeatures {
    pub derived: BTreeMap<String, String>,
    pub current: BTreeMap<String, String>,
    pub mismatches: Vec<String>,
    pub signals: Vec<String>,
}

fn ensure_runtime_text(project_dir: &Path) -> Result<(std::path::PathBuf, String)> {
    let path = project_dir.join("profile").join("runtime.toml");
    let text = if path.is_file() {
        mncf::decode(&read(&path)?)?
    } else {
        "format = \"pnk-runtime/1\"\n\n[engine]\nfamily = \"custom\"\n".to_string()
    };
    Ok((path, text))
}

fn is_valid_option_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn validate_fps_doc(doc: &FpsConfigDoc, errors: &mut Vec<String>, warnings: &mut Vec<String>) {
    if doc.fps_limit_max > 0 && doc.fps_limit_min > doc.fps_limit_max {
        errors.push(format!("fps_limit_min ({}) exceeds fps_limit_max ({})", doc.fps_limit_min, doc.fps_limit_max));
    }
    if doc.fps_limit > 0 && doc.fps_limit_max > 0 && doc.fps_limit > doc.fps_limit_max {
        errors.push(format!("fps_limit ({}) exceeds fps_limit_max ({})", doc.fps_limit, doc.fps_limit_max));
    }
    if doc.fps_limit > 0 && doc.fps_limit_min > 0 && doc.fps_limit < doc.fps_limit_min {
        errors.push(format!("fps_limit ({}) is below fps_limit_min ({})", doc.fps_limit, doc.fps_limit_min));
    }
    if doc.fps_target > 0 && doc.fps_limit_max > 0 && doc.fps_target > doc.fps_limit_max {
        warnings.push(format!("fps_target ({}) exceeds fps_limit_max ({})", doc.fps_target, doc.fps_limit_max));
    }
    if !doc.fps_modes.is_empty() {
        let mut prev = 0u16;
        for &mode in &doc.fps_modes {
            if mode == 0 || mode > 240 {
                errors.push(format!("fps_modes entry {mode} must be within 1..=240"));
            }
            if mode <= prev {
                errors.push("fps_modes must be strictly ascending without duplicates".to_string());
                break;
            }
            if doc.fps_limit_min > 0 && mode < doc.fps_limit_min {
                errors.push(format!("fps_modes entry {mode} is below fps_limit_min ({})", doc.fps_limit_min));
            }
            if doc.fps_limit_max > 0 && mode > doc.fps_limit_max {
                errors.push(format!("fps_modes entry {mode} exceeds fps_limit_max ({})", doc.fps_limit_max));
            }
            prev = mode;
        }
    }
    let pi = doc.present_interval.trim();
    if !VALID_PRESENT_INTERVALS.contains(&pi) {
        errors
            .push(format!("unknown present_interval {pi:?} (expected one of: {})", VALID_PRESENT_INTERVALS.join(", ")));
    }
    let ac = doc.audio_clock.trim();
    if !VALID_AUDIO_CLOCKS.contains(&ac) {
        errors.push(format!("unknown audio_clock {ac:?} (expected one of: {})", VALID_AUDIO_CLOCKS.join(", ")));
    }
    for (idx, plan) in doc.fpslocker_plan.iter().enumerate() {
        let trimmed = plan.trim();
        if trimmed.is_empty() {
            errors.push(format!("fpslocker_plan[{idx}] must not be empty"));
        }
    }
    if let Some(ref draft) = doc.patch_draft {
        let op = draft.op.trim();
        if op != "fps_interval" && op != "fps_step" {
            errors.push(format!("FPS workflow patch_draft.op must be \"fps_interval\" or \"fps_step\", got {op:?}"));
        }
    }
}

fn apply_fps_to_doc(existing: &str, doc: &FpsConfigDoc) -> Result<String> {
    let mut parsed = parse_doc(existing)?;
    if !parsed.contains_key("format") {
        parsed.insert("format", te::Item::Value(te::Value::from("pnk-runtime/1")));
    }
    let pacing = ensure_table(&mut parsed, "pacing")?;
    set_or_remove_int(pacing, "fps_limit", Some(i64::from(doc.fps_limit)));
    set_or_remove_int(pacing, "fps_limit_max", Some(i64::from(doc.fps_limit_max)));
    set_or_remove_int(pacing, "fps_limit_min", Some(i64::from(doc.fps_limit_min)));
    set_or_remove_int(pacing, "fps_target", Some(i64::from(doc.fps_target)));
    if doc.fps_modes.is_empty() {
        set_or_remove_value(pacing, "fps_modes", None);
    } else {
        let mut arr = te::Array::new();
        for &m in &doc.fps_modes {
            arr.push(i64::from(m));
        }
        set_or_remove_value(pacing, "fps_modes", Some(te::Value::Array(arr)));
    }
    set_or_remove_str(pacing, "present_interval", Some(doc.present_interval.trim()));
    set_or_remove_bool(pacing, "fps_limit_present", Some(doc.fps_limit_present));
    set_or_remove_bool(pacing, "fps_hold", Some(doc.fps_hold));
    set_or_remove_str(pacing, "fps_decouple", doc.fps_decouple.as_deref().map(str::trim).filter(|s| !s.is_empty()));
    set_or_remove_bool(pacing, "fps_owned_default", Some(doc.fps_owned_default));
    set_or_remove_bool(pacing, "fps_step_elapsed", Some(doc.fps_step_elapsed));

    set_or_remove_in_nested_table(
        &mut parsed,
        "policies",
        "host",
        "audio_clock",
        Some(te::Value::from(doc.audio_clock.trim())),
    )?;
    set_or_remove_in_nested_table(
        &mut parsed,
        "policies",
        "host",
        "audio_feeder_ring",
        Some(te::Value::from(doc.audio_feeder_ring)),
    )?;
    Ok(render_doc(&parsed))
}

/// Reads the current Custom FPS settings from `profile/runtime.toml`.
pub fn load_fps_config(project_dir: &Path) -> Result<FpsConfigDoc> {
    let _project = load_project(project_dir)?;
    let path = project_dir.join("profile").join("runtime.toml");
    if !path.is_file() {
        return Ok(FpsConfigDoc::default());
    }
    let profile = parse_runtime_toml(&read(&path)?).map_err(|e| Error::Value(e.to_string()))?;
    Ok(FpsConfigDoc {
        fps_limit: profile.pacing.fps_limit,
        fps_limit_max: profile.pacing.fps_limit_max,
        fps_limit_min: profile.pacing.fps_limit_min,
        fps_target: profile.pacing.fps_target,
        fps_modes: profile.pacing.fps_modes,
        present_interval: profile.pacing.present_interval,
        fps_limit_present: profile.pacing.fps_limit_present,
        fps_hold: profile.pacing.fps_hold,
        fps_decouple: profile.pacing.fps_decouple,
        fps_owned_default: profile.pacing.fps_owned_default,
        fps_step_elapsed: profile.pacing.fps_step_elapsed,
        audio_clock: profile.policies.host.audio_clock,
        audio_feeder_ring: profile.policies.host.audio_feeder_ring,
        fpslocker_plan: Vec::new(),
        patch_draft: None,
    })
}

/// Dry-runs a Custom FPS change, returning the round-tripped TOML preview and validation results
/// without modifying any file on disk.
pub fn preview_fps_config(
    project_dir: &Path,
    doc: &FpsConfigDoc,
    dump_dir: Option<&Path>,
) -> Result<FpsWorkflowReport> {
    let project = load_project(project_dir)?;
    let (_, existing) = ensure_runtime_text(project_dir)?;
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    validate_fps_doc(doc, &mut errors, &mut warnings);

    let preview_toml = apply_fps_to_doc(&existing, doc)?;
    if let Err(e) = parse_runtime_config(preview_toml.as_bytes()) {
        errors.push(format!("runtime config rejected: {e}"));
    }
    if let Err(e) = parse_runtime_toml(preview_toml.as_bytes()) {
        errors.push(format!("runtime TOML rejected: {e}"));
    }

    let patches_path = project_dir.join("profile").join("patches.toml");
    let patch_check = if let Some(ref draft) = doc.patch_draft {
        match preview_typed_patch_op(project_dir, draft, dump_dir) {
            Ok((_rendered, rep)) => {
                if rep.conflict_count > 0 {
                    errors.push(format!("patch draft introduces {} conflict(s)", rep.conflict_count));
                }
                if !rep.valid || rep.failed_count > 0 {
                    errors.push(format!("patch draft failed verification ({} failed)", rep.failed_count));
                }
                Some(rep)
            }
            Err(e) => {
                errors.push(format!("patch draft invalid: {e}"));
                None
            }
        }
    } else if patches_path.is_file() {
        let rep = check_patches_bytes_against_dump(&read(&patches_path)?, &project.builds, dump_dir);
        if rep.conflict_count > 0 {
            errors.push(format!("profile/patches.toml contains {} conflict(s)", rep.conflict_count));
        }
        Some(rep)
    } else {
        None
    };

    if !project.builds.is_empty() {
        for plan in &doc.fpslocker_plan {
            let trimmed = plan.trim();
            if !trimmed.is_empty()
                && !project.builds.contains_key(trimmed)
                && !project.builds.values().any(|b| b.version == trimmed)
            {
                warnings.push(format!(
                    "fpslocker_plan entry {trimmed:?} does not match any build key or version in [builds]"
                ));
            }
        }
    }

    if doc.fps_limit_max > 60 && patch_check.as_ref().is_none_or(|p| p.typed_op_count == 0) && doc.patch_draft.is_none()
    {
        warnings.push("fps_limit_max > 60 without an fps_interval/fps_step patch op in profile/patches.toml".into());
    }

    Ok(FpsWorkflowReport { ok: errors.is_empty(), written: false, errors, warnings, preview_toml, patch_check })
}

/// Validates and atomically saves Custom FPS settings (and optional FPS patch draft) using `toml_edit`,
/// preserving all unrelated keys, tables, and comments.
pub fn save_fps_config(project_dir: &Path, doc: &FpsConfigDoc, dump_dir: Option<&Path>) -> Result<FpsWorkflowReport> {
    let mut report = preview_fps_config(project_dir, doc, dump_dir)?;
    if !report.ok {
        return Err(Error::Value(format!("FPS validation failed: {}", report.errors.join("; "))));
    }
    let (rt_path, _) = ensure_runtime_text(project_dir)?;
    if let Some(parent) = rt_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
    }
    write_atomic(&rt_path, report.preview_toml.as_bytes())?;
    report.written = true;

    if let Some(ref draft) = doc.patch_draft {
        let patch_rep = upsert_typed_patch_op(project_dir, draft, dump_dir)?;
        report.patch_check = Some(patch_rep);
    }
    Ok(report)
}

fn read_str_vec(tbl: &te::Table, key: &str) -> Vec<String> {
    tbl.get(key)
        .and_then(te::Item::as_value)
        .and_then(te::Value::as_array)
        .map(|arr| arr.iter().filter_map(te::Value::as_str).map(str::to_string).collect())
        .unwrap_or_default()
}

fn read_opt_str(tbl: &te::Table, key: &str) -> Option<String> {
    tbl.get(key).and_then(te::Item::as_value).and_then(te::Value::as_str).map(str::to_string)
}

fn read_opt_u32(tbl: &te::Table, key: &str) -> Option<u32> {
    tbl.get(key).and_then(te::Item::as_value).and_then(te::Value::as_integer).and_then(|v| u32::try_from(v).ok())
}

fn read_opt_str_or_joined(tbl: &te::Table, key: &str) -> Option<String> {
    if let Some(s) = read_opt_str(tbl, key) {
        return Some(s);
    }
    let arr = tbl.get(key)?.as_value()?.as_array()?;
    let parts: Vec<&str> = arr.iter().filter_map(te::Value::as_str).map(str::trim).filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(","))
    }
}

/// Loads `[[options]]`, `[[driver_rules]]`, and existing `[policies.gpu]` scalar entries from `profile/runtime.toml`.
pub fn load_options_workflow(project_dir: &Path) -> Result<OptionsWorkflowDoc> {
    let _project = load_project(project_dir)?;
    let path = project_dir.join("profile").join("runtime.toml");
    if !path.is_file() {
        return Ok(OptionsWorkflowDoc::default());
    }
    let text = mncf::decode(&read(&path)?)?;
    let parsed = parse_doc(&text)?;
    let mut out = OptionsWorkflowDoc::default();

    if let Some(arr) = parsed.get("options").and_then(te::Item::as_array_of_tables) {
        for t in arr.iter() {
            out.options.push(GameOptionDoc {
                id: read_opt_str(t, "id").unwrap_or_default(),
                label: read_opt_str(t, "label").unwrap_or_default(),
                description: read_opt_str(t, "description").unwrap_or_default(),
                default: t.get("default").and_then(te::Item::as_value).and_then(te::Value::as_bool).unwrap_or(false),
                scope: read_opt_str(t, "scope").unwrap_or_else(default_restart_scope),
                value: read_opt_str(t, "value"),
                implies: read_opt_str_or_joined(t, "implies"),
                needs: read_opt_str_or_joined(t, "needs"),
                group: read_opt_str(t, "group"),
                bind_patch_set: read_opt_str(t, "bind_patch_set"),
            });
        }
    }

    if let Some(arr) = parsed.get("driver_rules").and_then(te::Item::as_array_of_tables) {
        for t in arr.iter() {
            let when = t.get("when").and_then(te::Item::as_table);
            let mut features = BTreeMap::new();
            if let Some(ft) = when.and_then(|w| w.get("features")).and_then(te::Item::as_table) {
                for (fk, fv) in ft.iter() {
                    if let Some(s) = fv.as_value().and_then(te::Value::as_str) {
                        features.insert(fk.to_string(), s.to_string());
                    }
                }
            }
            let mut actions = Vec::new();
            if let Some(acts) = t.get("actions").and_then(te::Item::as_array_of_tables) {
                for at in acts.iter() {
                    let kind = read_opt_str(at, "kind").unwrap_or_default();
                    let (key, value) = match kind.as_str() {
                        "driver" => ("driver".to_string(), read_opt_str(at, "value").unwrap_or_default()),
                        "option" => (
                            read_opt_str(at, "name").unwrap_or_default(),
                            read_opt_str(at, "value").unwrap_or_default(),
                        ),
                        "setting" => {
                            (read_opt_str(at, "key").unwrap_or_default(), read_opt_str(at, "value").unwrap_or_default())
                        }
                        _ => (String::new(), read_opt_str(at, "value").unwrap_or_default()),
                    };
                    if !kind.is_empty() {
                        actions.push(DriverActionDoc { kind, key, value });
                    }
                }
            }
            out.driver_rules.push(DriverRuleDoc {
                any: when
                    .and_then(|w| w.get("any"))
                    .and_then(te::Item::as_value)
                    .and_then(te::Value::as_bool)
                    .unwrap_or(false),
                driver_id: when.and_then(|w| read_opt_u32(w, "driver_id")),
                driver_version: when.and_then(|w| read_opt_str(w, "driver_version")),
                driver_version_expr: when.map(|w| read_str_vec(w, "driver_version_expr")).unwrap_or_default(),
                gpu_vendor: when.and_then(|w| read_opt_u32(w, "gpu_vendor")),
                gpu_device: when.and_then(|w| read_opt_u32(w, "gpu_device")),
                gpu_device_mask: when.and_then(|w| read_opt_str(w, "gpu_device_mask")),
                features,
                raw_terms: when.map(|w| read_str_vec(w, "raw_terms")).unwrap_or_default(),
                recommend: read_opt_str(t, "recommend"),
                set_option: read_opt_str(t, "set_option"),
                set_policy: read_opt_str(t, "set_policy"),
                actions,
                note: read_opt_str(t, "note"),
            });
        }
    }

    if let Some(gpu) =
        parsed.get("policies").and_then(te::Item::as_table).and_then(|p| p.get("gpu")).and_then(te::Item::as_table)
    {
        for (k, item) in gpu.iter() {
            if let Some(v) = item.as_value() {
                if let Some(s) = v.as_str() {
                    out.display_policies.insert(k.to_string(), s.to_string());
                } else if let Some(b) = v.as_bool() {
                    out.display_policies.insert(k.to_string(), b.to_string());
                } else if let Some(i) = v.as_integer() {
                    out.display_policies.insert(k.to_string(), i.to_string());
                } else if let Some(f) = v.as_float() {
                    out.display_policies.insert(k.to_string(), f.to_string());
                }
            }
        }
    }

    Ok(out)
}

fn apply_options_to_doc(existing: &str, doc: &OptionsWorkflowDoc) -> Result<String> {
    let mut parsed = parse_doc(existing)?;
    if !parsed.contains_key("format") {
        parsed.insert("format", te::Item::Value(te::Value::from("pnk-runtime/1")));
    }

    if doc.options.is_empty() {
        parsed.remove("options");
    } else {
        let mut arr = te::ArrayOfTables::new();
        for opt in &doc.options {
            let mut t = te::Table::new();
            t.insert("id", te::Item::Value(te::Value::from(opt.id.trim())));
            t.insert("label", te::Item::Value(te::Value::from(opt.label.trim())));
            t.insert("description", te::Item::Value(te::Value::from(opt.description.trim())));
            t.insert("default", te::Item::Value(te::Value::from(opt.default)));
            t.insert("scope", te::Item::Value(te::Value::from(opt.scope.trim())));
            if let Some(val) = opt.value.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                t.insert("value", te::Item::Value(te::Value::from(val)));
            }
            if let Some(imp) = opt.implies.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                t.insert("implies", te::Item::Value(te::Value::from(imp)));
            }
            if let Some(need) = opt.needs.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                t.insert("needs", te::Item::Value(te::Value::from(need)));
            }
            if let Some(g) = opt.group.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                t.insert("group", te::Item::Value(te::Value::from(g)));
            }
            if let Some(bp) = opt.bind_patch_set.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                t.insert("bind_patch_set", te::Item::Value(te::Value::from(bp)));
            }
            arr.push(t);
        }
        parsed.insert("options", te::Item::ArrayOfTables(arr));
    }

    if doc.driver_rules.is_empty() {
        parsed.remove("driver_rules");
    } else {
        let mut arr = te::ArrayOfTables::new();
        for rule in &doc.driver_rules {
            let mut t = te::Table::new();
            let mut when = te::Table::new();
            when.set_implicit(false);
            if rule.any {
                when.insert("any", te::Item::Value(te::Value::from(true)));
            }
            if let Some(id) = rule.driver_id {
                when.insert("driver_id", te::Item::Value(te::Value::from(i64::from(id))));
            }
            if let Some(ver) = rule.driver_version.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                when.insert("driver_version", te::Item::Value(te::Value::from(ver)));
            }
            if !rule.driver_version_expr.is_empty() {
                let mut a = te::Array::new();
                for s in &rule.driver_version_expr {
                    a.push(s.trim());
                }
                when.insert("driver_version_expr", te::Item::Value(te::Value::Array(a)));
            }
            if let Some(v) = rule.gpu_vendor {
                when.insert("gpu_vendor", te::Item::Value(te::Value::from(i64::from(v))));
            }
            if let Some(d) = rule.gpu_device {
                when.insert("gpu_device", te::Item::Value(te::Value::from(i64::from(d))));
            }
            if let Some(m) = rule.gpu_device_mask.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                when.insert("gpu_device_mask", te::Item::Value(te::Value::from(m)));
            }
            if !rule.features.is_empty() {
                let mut ft = te::Table::new();
                ft.set_implicit(false);
                for (fk, fv) in &rule.features {
                    ft.insert(fk.trim(), te::Item::Value(te::Value::from(fv.trim())));
                }
                when.insert("features", te::Item::Table(ft));
            }
            if !rule.raw_terms.is_empty() {
                let mut a = te::Array::new();
                for s in &rule.raw_terms {
                    a.push(s.trim());
                }
                when.insert("raw_terms", te::Item::Value(te::Value::Array(a)));
            }
            t.insert("when", te::Item::Table(when));
            if let Some(rec) = rule.recommend.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                t.insert("recommend", te::Item::Value(te::Value::from(rec)));
            }
            if let Some(so) = rule.set_option.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                t.insert("set_option", te::Item::Value(te::Value::from(so)));
            }
            if let Some(sp) = rule.set_policy.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                t.insert("set_policy", te::Item::Value(te::Value::from(sp)));
            }
            if !rule.actions.is_empty() {
                let mut acts = te::ArrayOfTables::new();
                for act in &rule.actions {
                    let mut at = te::Table::new();
                    let kind = act.kind.trim();
                    at.insert("kind", te::Item::Value(te::Value::from(kind)));
                    match kind {
                        "driver" => {
                            at.insert("value", te::Item::Value(te::Value::from(act.value.trim())));
                        }
                        "option" => {
                            at.insert("name", te::Item::Value(te::Value::from(act.key.trim())));
                            at.insert("value", te::Item::Value(te::Value::from(act.value.trim())));
                        }
                        _ => {
                            at.insert("key", te::Item::Value(te::Value::from(act.key.trim())));
                            at.insert("value", te::Item::Value(te::Value::from(act.value.trim())));
                        }
                    }
                    acts.push(at);
                }
                t.insert("actions", te::Item::ArrayOfTables(acts));
            }
            if let Some(note) = rule.note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                t.insert("note", te::Item::Value(te::Value::from(note)));
            }
            arr.push(t);
        }
        parsed.insert("driver_rules", te::Item::ArrayOfTables(arr));
    }

    for (k, v) in &doc.display_policies {
        let trimmed_k = k.trim();
        let trimmed_v = v.trim();
        if trimmed_k.is_empty() {
            continue;
        }
        let val = if trimmed_v.is_empty() || trimmed_v.eq_ignore_ascii_case("none") {
            None
        } else if let Ok(b) = trimmed_v.parse::<bool>() {
            Some(te::Value::from(b))
        } else if let Ok(i) = trimmed_v.parse::<i64>() {
            Some(te::Value::from(i))
        } else {
            Some(te::Value::from(trimmed_v))
        };
        set_or_remove_in_nested_table(&mut parsed, "policies", "gpu", trimmed_k, val)?;
    }

    Ok(render_doc(&parsed))
}

fn evaluate_rule_match(
    idx: usize,
    rule: &DriverRuleDoc,
    target_gpu: Option<&str>,
    target_driver: Option<&str>,
) -> DriverRuleMatch {
    let gpu_info = target_gpu.map(gpu_name);
    let drv_kind = target_driver.map(driver_kind);

    let (matched, reason) = if rule.any {
        (true, "matches any GPU/driver".to_string())
    } else if rule.driver_id.is_some() || rule.gpu_vendor.is_some() || rule.gpu_device.is_some() {
        let mut parts = Vec::new();
        if let Some(v) = rule.gpu_vendor {
            parts.push(format!("vendor=0x{v:x}"));
        }
        if let Some(d) = rule.gpu_device {
            parts.push(format!("device=0x{d:x}"));
        }
        if let Some(id) = rule.driver_id {
            parts.push(format!("driver_id={id}"));
        }
        let vendor_hit = match (rule.gpu_vendor, gpu_info.as_ref().map(|g| g.group)) {
            (Some(0x5143), Some(g)) => g.starts_with("adreno"),
            (Some(0x13b5), Some("mali")) => true,
            (Some(0x144d), Some("xclipse")) => true,
            (Some(0x1010), Some("powervr")) => true,
            (None, _) => true,
            _ => false,
        };
        let drv_hit = matches!(
            (rule.driver_id, drv_kind),
            (Some(2 | 18), Some("turnip"))
                | (Some(8), Some("qualcomm"))
                | (Some(26), Some("panvk"))
                | (Some(10), Some("arm"))
                | (None, _)
        );
        (vendor_hit && drv_hit, parts.join(", "))
    } else {
        (false, "no predicate set".to_string())
    };

    DriverRuleMatch {
        rule_index: idx,
        matched,
        reason,
        recommend: rule.recommend.clone(),
        set_option: rule.set_option.clone(),
        set_policy: rule.set_policy.clone(),
        actions: rule.actions.clone(),
        note: rule.note.clone(),
    }
}

/// Validates and previews `[[options]]`, `[[driver_rules]]`, sharpness/upscaling policies,
/// `pnk-display/1` schema, and optional GPU/driver rule matching without modifying disk.
pub fn preview_options_workflow(
    project_dir: &Path,
    doc: &OptionsWorkflowDoc,
    target_gpu: Option<&str>,
    target_driver: Option<&str>,
) -> Result<OptionsWorkflowReport> {
    let _project = load_project(project_dir)?;
    let (_, existing) = ensure_runtime_text(project_dir)?;
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut ids = BTreeSet::new();

    for (idx, opt) in doc.options.iter().enumerate() {
        let id = opt.id.trim();
        if !is_valid_option_id(id) {
            errors.push(format!("options[{idx}].id {id:?} must match [A-Za-z][A-Za-z0-9_-]* (max 64 chars)"));
        }
        if !ids.insert(id.to_string()) {
            errors.push(format!("duplicate option id {id:?}"));
        }
        if opt.label.trim().is_empty() {
            errors.push(format!("options[{idx}] ({id}): label must be non-empty"));
        }
        if !VALID_OPTION_SCOPES.contains(&opt.scope.trim()) {
            errors.push(format!("options[{idx}] ({id}): invalid scope {:?}", opt.scope));
        }
    }

    for opt in &doc.options {
        for raw in opt.implies.iter().chain(opt.needs.iter()) {
            for dep in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if !ids.contains(dep) {
                    errors.push(format!("option {:?} references unknown option {:?}", opt.id, dep));
                }
            }
        }
    }

    for (idx, rule) in doc.driver_rules.iter().enumerate() {
        if let Some(so) = rule.set_option.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            for token in so.split_whitespace() {
                let entry = token.strip_prefix("option.").unwrap_or(token);
                let opt_id = entry.split_once('=').map(|(k, _)| k.trim()).unwrap_or(entry);
                if let Some((_, val)) = entry.split_once('=') {
                    let v = val.trim().to_ascii_lowercase();
                    if !matches!(v.as_str(), "on" | "off" | "true" | "false" | "1" | "0") {
                        errors.push(format!(
                            "driver_rules[{idx}].set_option value {val:?} must be on/off/true/false/1/0"
                        ));
                    }
                }
                if !ids.is_empty() && !ids.contains(opt_id) {
                    errors.push(format!("driver_rules[{idx}].set_option references unknown option {token:?}"));
                }
            }
        }
        for (act_idx, act) in rule.actions.iter().enumerate() {
            match act.kind.as_str() {
                "driver" => {
                    if act.value.trim().is_empty() {
                        errors.push(format!("driver_rules[{idx}].actions[{act_idx}]: driver value must not be empty"));
                    }
                }
                "option" => {
                    let opt_id = act.key.trim();
                    if opt_id.is_empty() {
                        errors.push(format!("driver_rules[{idx}].actions[{act_idx}]: option name must not be empty"));
                    } else if !ids.is_empty() && !ids.contains(opt_id) {
                        errors.push(format!("driver_rules[{idx}].actions[{act_idx}]: unknown option {opt_id:?}"));
                    }
                    let v = act.value.trim().to_ascii_lowercase();
                    let matches_declared_val = doc.options.iter().any(|o| {
                        o.id == opt_id && o.value.as_deref().is_some_and(|dv| dv.eq_ignore_ascii_case(act.value.trim()))
                    });
                    if !matches!(v.as_str(), "on" | "off" | "true" | "false" | "1" | "0") && !matches_declared_val {
                        errors.push(format!(
                            "driver_rules[{idx}].actions[{act_idx}]: option value {:?} must be on/off/true/false/1/0 or match option.value",
                            act.value
                        ));
                    }
                }
                "setting" => {
                    if act.key.trim().is_empty() || act.value.trim().is_empty() {
                        errors.push(format!(
                            "driver_rules[{idx}].actions[{act_idx}]: setting requires non-empty key and value"
                        ));
                    }
                }
                other => {
                    errors.push(format!(
                        "driver_rules[{idx}].actions[{act_idx}]: unknown action kind {other:?} (expected driver, option, or setting)"
                    ));
                }
            }
        }
        if rule.recommend.is_none()
            && rule.set_option.is_none()
            && rule.set_policy.is_none()
            && rule.actions.is_empty()
            && rule.note.is_none()
        {
            warnings.push(format!("driver_rules[{idx}] has no recommend, set_option, set_policy, actions, or note"));
        }
    }

    // Check any `when = "option:<id>"` references inside profile/patches.toml.
    let patches_path = project_dir.join("profile").join("patches.toml");
    if patches_path.is_file() {
        if let Ok(pm) = parse_patches(&read(&patches_path)?) {
            for op in &pm.ops {
                if let Some(opt_ref) = op.when.as_deref().and_then(|w| w.strip_prefix("option:")) {
                    if !ids.contains(opt_ref.trim()) {
                        warnings.push(format!(
                            "patch {:?} references option:{opt_ref} which is not declared in [[options]]",
                            op.id.as_deref().unwrap_or("<unnamed>")
                        ));
                    }
                }
            }
        }
    }

    // Check optional display/screen.toml schema.
    let screen_path = project_dir.join("display").join("screen.toml");
    let display_schema_ok = if screen_path.is_file() {
        match parse_screen_config(&read(&screen_path)?) {
            Ok(_) => true,
            Err(e) => {
                errors.push(format!("display/screen.toml invalid: {e}"));
                false
            }
        }
    } else {
        true
    };

    let preview_toml = apply_options_to_doc(&existing, doc)?;
    if let Err(e) = parse_runtime_config(preview_toml.as_bytes()) {
        errors.push(format!("runtime config rejected: {e}"));
    }
    if let Err(e) = parse_runtime_toml(preview_toml.as_bytes()) {
        errors.push(format!("runtime TOML rejected: {e}"));
    }

    let gpu_group = target_gpu.map(|g| gpu_name(g).group.to_string());
    let drv_kind = target_driver.map(|d| driver_kind(d).to_string());
    let rule_matches = doc
        .driver_rules
        .iter()
        .enumerate()
        .map(|(idx, r)| evaluate_rule_match(idx, r, target_gpu, target_driver))
        .collect();

    Ok(OptionsWorkflowReport {
        ok: errors.is_empty(),
        written: false,
        errors,
        warnings,
        display_schema_ok,
        preview_toml,
        gpu_group,
        driver_kind: drv_kind,
        rule_matches,
    })
}

/// Validates and atomically saves `[[options]]`, `[[driver_rules]]`, and display/upscaling policies.
pub fn save_options_workflow(project_dir: &Path, doc: &OptionsWorkflowDoc) -> Result<OptionsWorkflowReport> {
    let mut report = preview_options_workflow(project_dir, doc, None, None)?;
    if !report.ok {
        return Err(Error::Value(format!("Options validation failed: {}", report.errors.join("; "))));
    }
    let (rt_path, _) = ensure_runtime_text(project_dir)?;
    if let Some(parent) = rt_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
    }
    write_atomic(&rt_path, report.preview_toml.as_bytes())?;
    report.written = true;
    Ok(report)
}

/// Derives recommended `CompatFeatures` values from a kit project's runtime, patches, and display
/// config (aligned with Peanuts Native 0.3.0 `PLAN-0.3.0.md`) and compares against `compat.toml`.
pub fn derive_compat_features(project_dir: &Path) -> Result<DerivedCompatFeatures> {
    let _project = load_project(project_dir)?;
    let mut derived = BTreeMap::new();
    let mut current = BTreeMap::new();
    let mut signals = Vec::new();
    let mut mismatches = Vec::new();

    let rt_path = project_dir.join("profile").join("runtime.toml");
    let runtime: Option<RuntimeProfile> =
        if rt_path.is_file() { parse_runtime_toml(&read(&rt_path)?).ok() } else { None };

    let patches_path = project_dir.join("profile").join("patches.toml");
    let has_fps_patch = if patches_path.is_file() {
        parse_patches(&read(&patches_path)?)
            .map(|pm| {
                pm.ops.iter().any(|op| {
                    matches!(op.op, pnk::TypedPatchOp::FpsInterval { .. } | pnk::TypedPatchOp::FpsStep { .. })
                })
            })
            .unwrap_or(false)
    } else {
        false
    };

    if let Some(ref rt) = runtime {
        let max_fps = rt
            .pacing
            .fps_modes
            .iter()
            .copied()
            .max()
            .unwrap_or(0)
            .max(rt.pacing.fps_limit_max)
            .max(rt.pacing.fps_limit);
        if max_fps >= 60 {
            if has_fps_patch {
                derived.insert("fps_60".to_string(), "stable".to_string());
                signals.push(format!("fps_limit/modes reaches {max_fps} with typed FPS patch"));
            } else {
                derived.insert("fps_60".to_string(), "native".to_string());
                signals.push(format!("fps_limit/modes reaches {max_fps}"));
            }
        } else if has_fps_patch {
            derived.insert("fps_60".to_string(), "partial".to_string());
            signals.push("typed FPS patch present without fps_limit >= 60".to_string());
        } else if max_fps > 0 && max_fps < 60 {
            derived.insert("fps_60".to_string(), "unsupported".to_string());
            signals.push(format!("fps_limit capped at {max_fps}"));
        }
        if !rt.options.is_empty() {
            signals.push(format!("{} player option(s) declared", rt.options.len()));
        }
        if !rt.driver_rules.is_empty() {
            signals.push(format!("{} driver recommendation rule(s) declared", rt.driver_rules.len()));
        }
    } else if has_fps_patch {
        derived.insert("fps_60".to_string(), "partial".to_string());
        signals.push("typed FPS patch present in profile/patches.toml".to_string());
    }

    let screen_path = project_dir.join("display").join("screen.toml");
    if screen_path.is_file() {
        if let Ok(sc) = parse_screen_config(&read(&screen_path)?) {
            let val = match sc.grade {
                ScreenFillGrade::Full => "full",
                ScreenFillGrade::PillarboxUi => "pillarbox-ui",
                ScreenFillGrade::ThreeDOnly => "3d-only",
            };
            derived.insert("native_screen_fill".to_string(), val.to_string());
            signals.push(format!("display/screen.toml grade={val}"));
        }
    }

    let compat_path = project_dir.join("compat.toml");
    if compat_path.is_file() {
        if let Ok(c) = parse_compat_report(&read(&compat_path)?) {
            if let Some(v) = c.features.native_screen_fill {
                current.insert("native_screen_fill".to_string(), v);
            }
            if let Some(v) = c.features.fps_60 {
                current.insert("fps_60".to_string(), v);
            }
            if let Some(v) = c.features.audio {
                current.insert("audio".to_string(), v);
            }
            if let Some(v) = c.features.saves {
                current.insert("saves".to_string(), v);
            }
            if let Some(v) = c.features.dual_screen_companion {
                current.insert("dual_screen_companion".to_string(), v);
            }
            if let Some(v) = c.features.online_local {
                current.insert("online_local".to_string(), v);
            }
        }
    }

    for (k, dv) in &derived {
        match current.get(k) {
            Some(cv) if cv != dv => {
                mismatches.push(format!("features.{k}: compat.toml says {cv:?}, kit implies {dv:?}"));
            }
            None => {
                mismatches.push(format!("features.{k}: missing in compat.toml (kit implies {dv:?})"));
            }
            _ => {}
        }
    }

    Ok(DerivedCompatFeatures { derived, current, mismatches, signals })
}

const VALID_SCREEN_GRADES: [&str; 3] = ["full", "pillarbox-ui", "3d-only"];
const VALID_ASPECT_FORMULAS: [&str; 4] = ["ratio", "inv_ratio", "width_px", "height_px"];

/// Editable `display/screen.toml` (`pnk-display/1`) and optional `profile/runtime.toml`
/// `[display_defaults]` document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenConfigDoc {
    pub min_aspect: f64,
    pub max_aspect: f64,
    #[serde(default)]
    pub modes: Vec<String>,
    pub grade: String,
    #[serde(default = "default_true")]
    pub respect_safe_insets: bool,
    #[serde(default)]
    pub half_aspect: bool,
    #[serde(default)]
    pub resolution_strategy: Option<String>,
    #[serde(default = "default_handheld")]
    pub base_handheld: [u32; 2],
    #[serde(default = "default_docked")]
    pub base_docked: [u32; 2],
    #[serde(default = "default_align")]
    pub align: u32,
    #[serde(default)]
    pub resolution_anchor: Option<String>,
    #[serde(default)]
    pub wider_fov_mode: Option<String>,
    #[serde(default)]
    pub taller_fov_mode: Option<String>,
    #[serde(default = "default_true")]
    pub unconstrain_aspect: bool,
    #[serde(default)]
    pub movies: Option<String>,
    #[serde(default)]
    pub ui_mode: Option<String>,
    #[serde(default)]
    pub engine_rules: Option<String>,
    #[serde(default)]
    pub safe_area_margin_pct: f64,
    /// Optional `[display_defaults]` keys to sync into `profile/runtime.toml` on save.
    #[serde(default)]
    pub screen_mode: Option<String>,
    #[serde(default)]
    pub screen_mode_free: Option<bool>,
    #[serde(default)]
    pub screen_mode_handheld: Option<String>,
    #[serde(default)]
    pub screen_mode_note: Option<String>,
    #[serde(default)]
    pub render_base: Option<String>,
    #[serde(default)]
    pub ram_saver: Option<bool>,
}

fn default_true() -> bool {
    true
}

fn default_handheld() -> [u32; 2] {
    [1280, 720]
}

fn default_docked() -> [u32; 2] {
    [1920, 1080]
}

fn default_align() -> u32 {
    8
}

impl Default for ScreenConfigDoc {
    fn default() -> Self {
        Self {
            min_aspect: 1.0,
            max_aspect: 2.4,
            modes: vec!["native_fill".to_string(), "16:9".to_string()],
            grade: "full".to_string(),
            respect_safe_insets: true,
            half_aspect: false,
            resolution_strategy: Some("hor_plus_vert_plus".to_string()),
            base_handheld: default_handheld(),
            base_docked: default_docked(),
            align: default_align(),
            resolution_anchor: None,
            wider_fov_mode: Some("maintain_y_fov".to_string()),
            taller_fov_mode: Some("maintain_x_fov".to_string()),
            unconstrain_aspect: true,
            movies: Some("aspect_fit".to_string()),
            ui_mode: Some("reanchor".to_string()),
            engine_rules: None,
            safe_area_margin_pct: 0.0,
            screen_mode: None,
            screen_mode_free: None,
            screen_mode_handheld: None,
            screen_mode_note: None,
            render_base: None,
            ram_saver: None,
        }
    }
}

/// Preview / save report for editing `display/screen.toml` and `[display_defaults]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenWorkflowReport {
    pub ok: bool,
    pub written: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub preview_toml: String,
    pub plan: Option<DisplayPlanReport>,
    pub manifest_updated: bool,
}

/// Guided draft for an `aspect_float` typed patch entry bound to Build IDs and dump bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AspectPatchDraft {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default = "default_main_module")]
    pub module: String,
    pub offset: u64,
    #[serde(default = "default_ratio_formula")]
    pub formula: String,
    #[serde(default)]
    pub builds: Vec<String>,
    #[serde(default)]
    pub when: Option<String>,
    #[serde(default)]
    pub expect_hex: Option<String>,
}

fn default_main_module() -> String {
    "main".to_string()
}

fn default_ratio_formula() -> String {
    "ratio".to_string()
}

/// Preview / save report for guided `aspect_float` patch editing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AspectPatchReport {
    pub ok: bool,
    pub written: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub preview_toml: String,
    pub patch_check: Option<PatchesCheckReport>,
}

fn screen_grade_wire(grade: ScreenFillGrade) -> &'static str {
    match grade {
        ScreenFillGrade::Full => "full",
        ScreenFillGrade::PillarboxUi => "pillarbox-ui",
        ScreenFillGrade::ThreeDOnly => "3d-only",
    }
}

/// Reads `display/screen.toml` and optional `profile/runtime.toml` `[display_defaults]` into a `ScreenConfigDoc`.
pub fn load_screen_config_doc(project_dir: &Path) -> Result<ScreenConfigDoc> {
    let _project = load_project(project_dir)?;
    let mut doc = ScreenConfigDoc::default();
    let screen_path = project_dir.join("display").join("screen.toml");
    if screen_path.is_file() {
        let cfg = parse_screen_config(&read(&screen_path)?).map_err(|e| Error::Value(e.to_string()))?;
        doc.min_aspect = cfg.min_aspect;
        doc.max_aspect = cfg.max_aspect;
        doc.modes = cfg.modes;
        doc.grade = screen_grade_wire(cfg.grade).to_string();
        doc.respect_safe_insets = cfg.respect_safe_insets;
        doc.half_aspect = cfg.half_aspect;
        doc.resolution_strategy = cfg.resolution_strategy;
        doc.base_handheld = cfg.base_handheld;
        doc.base_docked = cfg.base_docked;
        doc.align = cfg.align;
        doc.resolution_anchor = cfg.resolution_anchor;
        doc.wider_fov_mode = cfg.wider_fov_mode;
        doc.taller_fov_mode = cfg.taller_fov_mode;
        doc.unconstrain_aspect = cfg.unconstrain_aspect;
        doc.movies = cfg.movies;
        doc.ui_mode = cfg.ui_mode;
        doc.engine_rules = cfg.engine_rules;
        doc.safe_area_margin_pct = cfg.safe_area_margin_pct;
    }

    let rt_path = project_dir.join("profile").join("runtime.toml");
    if rt_path.is_file() {
        if let Ok(rt) = parse_runtime_toml(&read(&rt_path)?) {
            doc.screen_mode = Some(rt.display_defaults.screen_mode);
            doc.screen_mode_free = Some(rt.display_defaults.screen_mode_free);
            doc.screen_mode_handheld = rt.display_defaults.screen_mode_handheld;
            doc.screen_mode_note = rt.display_defaults.screen_mode_note;
            doc.render_base = rt.display_defaults.render_base;
            doc.ram_saver = if rt.display_defaults.ram_saver { Some(true) } else { None };
        }
    }
    Ok(doc)
}

fn apply_screen_to_doc(existing: &str, doc: &ScreenConfigDoc) -> Result<String> {
    let mut parsed = parse_doc(existing)?;
    if !parsed.contains_key("format") {
        parsed.insert("format", te::Item::Value(te::Value::from("pnk-display/1")));
    }

    let sup = ensure_table(&mut parsed, "support")?;
    set_or_remove_value(sup, "min_aspect", Some(te::Value::from(doc.min_aspect)));
    set_or_remove_value(sup, "max_aspect", Some(te::Value::from(doc.max_aspect)));
    if doc.modes.is_empty() {
        set_or_remove_value(sup, "modes", None);
    } else {
        let mut arr = te::Array::new();
        for m in &doc.modes {
            let trimmed = m.trim();
            if !trimmed.is_empty() {
                arr.push(trimmed);
            }
        }
        set_or_remove_value(sup, "modes", Some(te::Value::Array(arr)));
    }
    set_or_remove_str(sup, "grade", Some(doc.grade.trim()));
    set_or_remove_bool(sup, "respect_safe_insets", Some(doc.respect_safe_insets));
    if doc.half_aspect {
        set_or_remove_bool(sup, "half_aspect", Some(true));
    } else if sup.contains_key("half_aspect") {
        set_or_remove_bool(sup, "half_aspect", Some(false));
    }

    let res = ensure_table(&mut parsed, "resolution")?;
    set_or_remove_str(res, "strategy", doc.resolution_strategy.as_deref().map(str::trim).filter(|s| !s.is_empty()));
    let mut hh = te::Array::new();
    hh.push(i64::from(doc.base_handheld[0]));
    hh.push(i64::from(doc.base_handheld[1]));
    set_or_remove_value(res, "base_handheld", Some(te::Value::Array(hh)));
    let mut dk = te::Array::new();
    dk.push(i64::from(doc.base_docked[0]));
    dk.push(i64::from(doc.base_docked[1]));
    set_or_remove_value(res, "base_docked", Some(te::Value::Array(dk)));
    set_or_remove_int(res, "align", Some(i64::from(doc.align)));
    set_or_remove_str(res, "anchor", doc.resolution_anchor.as_deref().map(str::trim).filter(|s| !s.is_empty()));

    let cam = ensure_table(&mut parsed, "camera")?;
    set_or_remove_str(cam, "wider_fov_mode", doc.wider_fov_mode.as_deref().map(str::trim).filter(|s| !s.is_empty()));
    set_or_remove_str(cam, "taller_fov_mode", doc.taller_fov_mode.as_deref().map(str::trim).filter(|s| !s.is_empty()));
    set_or_remove_bool(cam, "unconstrain_aspect", Some(doc.unconstrain_aspect));
    set_or_remove_str(cam, "movies", doc.movies.as_deref().map(str::trim).filter(|s| !s.is_empty()));

    let ui = ensure_table(&mut parsed, "ui")?;
    set_or_remove_str(ui, "mode", doc.ui_mode.as_deref().map(str::trim).filter(|s| !s.is_empty()));
    set_or_remove_str(ui, "engine_rules", doc.engine_rules.as_deref().map(str::trim).filter(|s| !s.is_empty()));
    set_or_remove_value(ui, "safe_area_margin_pct", Some(te::Value::from(doc.safe_area_margin_pct)));

    Ok(render_doc(&parsed))
}

/// Validates and previews a `display/screen.toml` edit without modifying any file on disk.
pub fn preview_screen_config(
    project_dir: &Path,
    doc: &ScreenConfigDoc,
    target_aspect: Option<&str>,
    mode: OperationMode,
) -> Result<ScreenWorkflowReport> {
    let _project = load_project(project_dir)?;
    let screen_path = project_dir.join("display").join("screen.toml");
    let existing = if screen_path.is_file() {
        mncf::decode(&read(&screen_path)?)?
    } else {
        "format = \"pnk-display/1\"\n".to_string()
    };

    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    if !doc.min_aspect.is_finite()
        || !doc.max_aspect.is_finite()
        || doc.min_aspect <= 0.0
        || doc.min_aspect > doc.max_aspect
    {
        errors.push("require finite 0.0 < min_aspect <= max_aspect".to_string());
    }
    let grade = doc.grade.trim();
    if !VALID_SCREEN_GRADES.contains(&grade) {
        errors.push(format!("unknown support.grade {grade:?} (expected one of: {})", VALID_SCREEN_GRADES.join(", ")));
    }
    if !(1..=256).contains(&doc.align) {
        errors.push(format!("resolution.align ({}) must be in 1..=256", doc.align));
    }
    if !(0.0..=25.0).contains(&doc.safe_area_margin_pct) {
        errors.push(format!("ui.safe_area_margin_pct ({}) must be in 0.0..=25.0", doc.safe_area_margin_pct));
    }

    let preview_toml = apply_screen_to_doc(&existing, doc)?;
    let plan = match parse_screen_config(preview_toml.as_bytes()) {
        Ok(cfg) => {
            let aspect_str = target_aspect.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("20:9");
            match parse_aspect_with_half(aspect_str, doc.half_aspect) {
                Ok(target) => match plan_display_from_config(&cfg, &target, mode, SafeInsets::default(), None) {
                    Ok(p) => {
                        warnings.extend(p.warnings.clone());
                        Some(p)
                    }
                    Err(e) => {
                        errors.push(format!("display plan preview failed: {e}"));
                        None
                    }
                },
                Err(e) => {
                    errors.push(format!("invalid preview aspect {aspect_str:?}: {e}"));
                    None
                }
            }
        }
        Err(e) => {
            errors.push(format!("display/screen.toml rejected: {e}"));
            None
        }
    };

    Ok(ScreenWorkflowReport {
        ok: errors.is_empty(),
        written: false,
        errors,
        warnings,
        preview_toml,
        plan,
        manifest_updated: false,
    })
}

/// Validates and atomically saves `display/screen.toml`, optionally updates `[display_defaults]`
/// in `profile/runtime.toml`, and enables `capabilities.native_screen_fill = true` in the manifest.
pub fn save_screen_config(
    project_dir: &Path,
    doc: &ScreenConfigDoc,
    target_aspect: Option<&str>,
    mode: OperationMode,
) -> Result<ScreenWorkflowReport> {
    let mut report = preview_screen_config(project_dir, doc, target_aspect, mode)?;
    if !report.ok {
        return Err(Error::Value(format!("display screen validation failed: {}", report.errors.join("; "))));
    }

    let screen_path = project_dir.join("display").join("screen.toml");
    if let Some(parent) = screen_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
    }
    write_atomic(&screen_path, report.preview_toml.as_bytes())?;
    report.written = true;

    let has_rt_defaults = doc.screen_mode.is_some()
        || doc.screen_mode_free.is_some()
        || doc.screen_mode_handheld.is_some()
        || doc.screen_mode_note.is_some()
        || doc.render_base.is_some()
        || doc.ram_saver.is_some();
    if has_rt_defaults {
        let (rt_path, existing_rt) = ensure_runtime_text(project_dir)?;
        let mut parsed = parse_doc(&existing_rt)?;
        if !parsed.contains_key("format") {
            parsed.insert("format", te::Item::Value(te::Value::from("pnk-runtime/1")));
        }
        let dd = ensure_table(&mut parsed, "display_defaults")?;
        if let Some(ref s) = doc.screen_mode {
            set_or_remove_str(dd, "screen_mode", Some(s.trim()).filter(|v| !v.is_empty()));
        }
        if let Some(b) = doc.screen_mode_free {
            set_or_remove_bool(dd, "screen_mode_free", Some(b));
        }
        if let Some(ref s) = doc.screen_mode_handheld {
            set_or_remove_str(dd, "screen_mode_handheld", Some(s.trim()).filter(|v| !v.is_empty()));
        }
        if let Some(ref s) = doc.screen_mode_note {
            set_or_remove_str(dd, "screen_mode_note", Some(s.trim()).filter(|v| !v.is_empty()));
        }
        if let Some(ref s) = doc.render_base {
            set_or_remove_str(dd, "render_base", Some(s.trim()).filter(|v| !v.is_empty()));
        }
        if let Some(b) = doc.ram_saver {
            set_or_remove_bool(dd, "ram_saver", if b { Some(true) } else { None });
        }
        let rendered_rt = render_doc(&parsed);
        if let Err(e) = parse_runtime_config(rendered_rt.as_bytes()) {
            return Err(Error::Value(format!("runtime display_defaults rejected: {e}")));
        }
        if let Some(parent) = rt_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
        }
        write_atomic(&rt_path, rendered_rt.as_bytes())?;
    }

    let manifest_path = if project_dir.join("mistel.toml").is_file() {
        project_dir.join("mistel.toml")
    } else {
        project_dir.join("kit.toml")
    };
    if manifest_path.is_file() {
        let mut mf = parse_doc(&mncf::decode(&read(&manifest_path)?)?)?;
        let caps = ensure_table(&mut mf, "capabilities")?;
        let prev = caps.get("native_screen_fill").and_then(te::Item::as_value).and_then(te::Value::as_bool);
        if prev != Some(true) {
            set_or_remove_bool(caps, "native_screen_fill", Some(true));
            write_atomic(&manifest_path, render_doc(&mf).as_bytes())?;
            report.manifest_updated = true;
        }
    }

    Ok(report)
}

fn is_build_id_hex(raw: &str) -> bool {
    (16..=64).contains(&raw.len()) && raw.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Validates and previews a Build-ID-bound `aspect_float` patch entry against `profile/patches.toml`
/// and an optional linked Switch dump without writing to disk.
pub fn preview_aspect_patch(
    project_dir: &Path,
    draft: &AspectPatchDraft,
    dump_dir: Option<&Path>,
) -> Result<AspectPatchReport> {
    let project = load_project(project_dir)?;
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    let formula = draft.formula.trim();
    if !VALID_ASPECT_FORMULAS.contains(&formula) {
        errors.push(format!(
            "unknown aspect_float formula {formula:?} (expected one of: {})",
            VALID_ASPECT_FORMULAS.join(", ")
        ));
    }
    if draft.offset % 4 != 0 {
        errors.push(format!("ARM64 aspect patch offset 0x{:X} must be 4-byte aligned", draft.offset));
    }

    let clean_builds: Vec<String> =
        draft.builds.iter().map(|b| b.trim().to_string()).filter(|b| !b.is_empty()).collect();
    if clean_builds.is_empty() {
        errors.push("aspect_float patch must be bound to at least one Build ID in `builds`".to_string());
    } else if !project.builds.is_empty() {
        for b in &clean_builds {
            let known = project.builds.contains_key(b)
                || project.builds.values().any(|pb| {
                    pb.version == *b
                        || pb.main.eq_ignore_ascii_case(b)
                        || (pb.main.len() >= 16
                            && b.len() >= 16
                            && pb.main.to_ascii_lowercase().starts_with(&b.to_ascii_lowercase()))
                });
            if !known {
                errors.push(format!("build binding {b:?} does not match any build in [builds]"));
            }
        }
    } else {
        for b in &clean_builds {
            if !is_build_id_hex(b) {
                errors.push(format!("build binding {b:?} must be a 16..=64 hex Build ID when [builds] is empty"));
            }
        }
    }

    let patch_draft = PatchOpDraft {
        id: draft.id.clone(),
        op: "aspect_float".to_string(),
        module: if draft.module.trim().is_empty() { "main".to_string() } else { draft.module.trim().to_string() },
        offset: draft.offset,
        builds: clean_builds,
        when: draft.when.clone(),
        expect_hex: draft.expect_hex.clone(),
        params: BTreeMap::from([("formula".to_string(), formula.to_string())]),
    };

    let (preview_toml, patch_check) = match preview_typed_patch_op(project_dir, &patch_draft, dump_dir) {
        Ok((rendered, check)) => {
            if check.conflict_count > 0 {
                errors.push(format!("aspect_float patch introduces {} conflict(s)", check.conflict_count));
            }
            for item in &check.items {
                if matches!(
                    item.status.as_str(),
                    "expect_mismatch"
                        | "unaligned"
                        | "out_of_bounds"
                        | "pattern_not_found"
                        | "pattern_ambiguous"
                        | "module_missing"
                        | "missing_expect"
                        | "unsupported_site"
                ) {
                    errors.push(format!("patch check failed ({}): {}", item.status, item.detail));
                }
            }
            if dump_dir.is_none() {
                warnings.push("no dump linked; original 4-byte word could not be verified against binary".into());
            }
            (rendered, Some(check))
        }
        Err(e) => {
            errors.push(format!("aspect_float patch invalid: {e}"));
            (String::new(), None)
        }
    };

    Ok(AspectPatchReport { ok: errors.is_empty(), written: false, errors, warnings, preview_toml, patch_check })
}

/// Validates and atomically upserts a Build-ID-bound `aspect_float` entry into `profile/patches.toml`.
pub fn save_aspect_patch(
    project_dir: &Path,
    draft: &AspectPatchDraft,
    dump_dir: Option<&Path>,
) -> Result<AspectPatchReport> {
    let mut report = preview_aspect_patch(project_dir, draft, dump_dir)?;
    if !report.ok {
        return Err(Error::Value(format!("aspect patch validation failed: {}", report.errors.join("; "))));
    }
    let clean_builds: Vec<String> =
        draft.builds.iter().map(|b| b.trim().to_string()).filter(|b| !b.is_empty()).collect();
    let patch_draft = PatchOpDraft {
        id: draft.id.clone(),
        op: "aspect_float".to_string(),
        module: if draft.module.trim().is_empty() { "main".to_string() } else { draft.module.trim().to_string() },
        offset: draft.offset,
        builds: clean_builds,
        when: draft.when.clone(),
        expect_hex: draft.expect_hex.clone(),
        params: BTreeMap::from([("formula".to_string(), draft.formula.trim().to_string())]),
    };
    let check = upsert_typed_patch_op(project_dir, &patch_draft, dump_dir)?;
    report.patch_check = Some(check);
    report.written = true;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{init_blank, ProjectInitOptions};

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("mistel-workflows-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn fps_workflow_roundtrips_comments_and_rejects_bad_ranges() {
        let root = temp_dir("fps");
        let proj = root.join("proj");
        init_blank(&proj, &ProjectInitOptions { title_id: Some("0100000000ABC000".into()), ..Default::default() })
            .unwrap();
        let rt_path = proj.join("profile").join("runtime.toml");
        std::fs::create_dir_all(rt_path.parent().unwrap()).unwrap();
        std::fs::write(
            &rt_path,
            "format = \"pnk-runtime/1\"\n# Keep top comment\n\n[engine]\nfamily = \"unity_modern\"\n\n[custom_extra]\nflag = 1\n",
        )
        .unwrap();

        let bad = FpsConfigDoc {
            fps_limit: 90,
            fps_limit_max: 60,
            fps_limit_min: 30,
            fps_modes: vec![60, 30],
            present_interval: "invalid".into(),
            audio_clock: "bogus".into(),
            ..FpsConfigDoc::default()
        };
        let bad_rep = preview_fps_config(&proj, &bad, None).unwrap();
        assert!(!bad_rep.ok);
        assert!(bad_rep.errors.len() >= 4);

        let good = FpsConfigDoc {
            fps_limit: 60,
            fps_limit_max: 120,
            fps_limit_min: 30,
            fps_target: 60,
            fps_modes: vec![30, 60, 120],
            present_interval: "display".into(),
            fps_limit_present: true,
            fps_hold: true,
            fps_decouple: Some("delta".into()),
            fps_owned_default: false,
            fps_step_elapsed: true,
            audio_clock: "wall".into(),
            audio_feeder_ring: true,
            fpslocker_plan: vec!["1.0.0".into()],
            patch_draft: None,
        };
        let saved = save_fps_config(&proj, &good, None).unwrap();
        assert!(saved.ok && saved.written);
        let text = std::fs::read_to_string(&rt_path).unwrap();
        assert!(text.contains("# Keep top comment"));
        assert!(text.contains("family = \"unity_modern\""));
        assert!(text.contains("[custom_extra]\nflag = 1"));
        assert_eq!(load_fps_config(&proj).unwrap().fps_modes, vec![30, 60, 120]);
        assert_eq!(load_fps_config(&proj).unwrap().audio_clock, "wall");

        let own_clock = FpsConfigDoc { audio_clock: "own".into(), ..good };
        assert!(preview_fps_config(&proj, &own_clock, None).unwrap().ok);

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn options_workflow_validates_refs_previews_gpu_rules_and_derives_compat_features() {
        let root = temp_dir("options");
        let proj = root.join("proj");
        init_blank(&proj, &ProjectInitOptions { title_id: Some("0100000000ABC000".into()), ..Default::default() })
            .unwrap();
        let rt_path = proj.join("profile").join("runtime.toml");
        std::fs::create_dir_all(rt_path.parent().unwrap()).unwrap();
        std::fs::write(
            &rt_path,
            "format = \"pnk-runtime/1\"\n# Keep me\n[engine]\nfamily = \"sead\"\n\n[pacing]\nfps_limit = 60\nfps_limit_max = 120\nfps_modes = [30, 60]\n",
        )
        .unwrap();

        let bad = OptionsWorkflowDoc {
            options: vec![GameOptionDoc {
                id: "water_fix".into(),
                label: "Water fix".into(),
                description: "Fixes flicker".into(),
                default: false,
                scope: "restart".into(),
                implies: Some("missing_opt".into()),
                ..Default::default()
            }],
            driver_rules: vec![DriverRuleDoc {
                any: true,
                set_option: Some("nonexistent".into()),
                ..Default::default()
            }],
            display_policies: BTreeMap::new(),
        };
        assert!(!preview_options_workflow(&proj, &bad, None, None).unwrap().ok);

        let good = OptionsWorkflowDoc {
            options: vec![
                GameOptionDoc {
                    id: "sharp_mode".into(),
                    label: "Sharp scaling".into(),
                    description: "Enable crisp scaling".into(),
                    default: true,
                    scope: "live".into(),
                    value: None,
                    implies: None,
                    needs: None,
                    group: Some("visuals".into()),
                    bind_patch_set: None,
                },
                GameOptionDoc {
                    id: "crisp_ui".into(),
                    label: "Crisp UI".into(),
                    description: "Pair sharp scaling with UI filter".into(),
                    default: false,
                    scope: "live".into(),
                    value: Some("2".into()),
                    implies: Some("sharp_mode".into()),
                    needs: Some("sharp_mode".into()),
                    group: Some("visuals".into()),
                    bind_patch_set: None,
                },
                GameOptionDoc {
                    id: "EXAMPLE_OPT_FLAG".into(),
                    label: "Example toggle".into(),
                    description: "Allows uppercase option IDs used by real kits".into(),
                    default: false,
                    scope: "restart".into(),
                    value: None,
                    implies: None,
                    needs: None,
                    group: None,
                    bind_patch_set: None,
                },
            ],
            driver_rules: vec![DriverRuleDoc {
                any: false,
                gpu_vendor: Some(0x5143),
                driver_id: Some(2),
                driver_version_expr: vec![">=25.0.0".into()],
                features: BTreeMap::from([("bundled_query_wait_v3".into(), "1".into())]),
                raw_terms: vec!["adreno7xx".into()],
                recommend: Some("turnip".into()),
                set_option: Some("sharp_mode=on option.EXAMPLE_OPT_FLAG=off".into()),
                actions: vec![
                    DriverActionDoc { kind: "option".into(), key: "crisp_ui".into(), value: "2".into() },
                    DriverActionDoc { kind: "setting".into(), key: "res_preset".into(), value: "balanced".into() },
                ],
                note: Some("Verified on Adreno 7xx".into()),
                ..Default::default()
            }],
            display_policies: BTreeMap::from([("max_aniso".into(), "8".into())]),
        };
        let prev = preview_options_workflow(&proj, &good, Some("Adreno (TM) 740"), Some("Turnip 25.0.0")).unwrap();
        assert!(prev.ok, "errors: {:?}", prev.errors);
        assert_eq!(prev.gpu_group.as_deref(), Some("adreno-7xx"));
        assert_eq!(prev.driver_kind.as_deref(), Some("turnip"));
        assert!(prev.rule_matches[0].matched);

        save_options_workflow(&proj, &good).unwrap();
        let text = std::fs::read_to_string(&rt_path).unwrap();
        assert!(text.contains("# Keep me"));
        let reloaded = load_options_workflow(&proj).unwrap();
        assert_eq!(reloaded.options[0].id, "sharp_mode");
        assert_eq!(reloaded.options[1].value.as_deref(), Some("2"));
        assert_eq!(reloaded.options[1].implies.as_deref(), Some("sharp_mode"));
        assert_eq!(reloaded.options[1].needs.as_deref(), Some("sharp_mode"));
        assert_eq!(reloaded.driver_rules[0].features.get("bundled_query_wait_v3").map(String::as_str), Some("1"));
        assert_eq!(reloaded.driver_rules[0].actions.len(), 2);
        assert_eq!(reloaded.driver_rules[0].driver_version_expr, vec![">=25.0.0".to_string()]);
        assert_eq!(reloaded.driver_rules[0].raw_terms, vec!["adreno7xx".to_string()]);
        assert_eq!(reloaded.display_policies.get("max_aniso").map(String::as_str), Some("8"));

        let derived = derive_compat_features(&proj).unwrap();
        assert_eq!(derived.derived.get("fps_60").map(String::as_str), Some("native"));

        // Verify FPS patch draft is checked before saving.
        let bad_fps = FpsConfigDoc {
            fps_limit: 60,
            fps_limit_max: 60,
            patch_draft: Some(PatchOpDraft {
                id: Some("fps-bad".into()),
                op: "fps_interval".into(),
                module: "main".into(),
                offset: 0x10,
                builds: Vec::new(),
                when: None,
                expect_hex: None,
                params: BTreeMap::new(),
            }),
            ..FpsConfigDoc::default()
        };
        let bad_fps_rep = preview_fps_config(&proj, &bad_fps, None).unwrap();
        assert!(!bad_fps_rep.ok);
        assert!(bad_fps_rep.errors.iter().any(|e| e.contains("patch draft invalid")));

        std::fs::remove_dir_all(&root).unwrap();
    }

    fn synthetic_nso_with_word(build_id: [u8; 16], code: &[u8]) -> Vec<u8> {
        let mut buf = vec![0u8; 0x100 + code.len()];
        buf[0..4].copy_from_slice(b"NSO0");
        buf[0x10..0x14].copy_from_slice(&0x100u32.to_le_bytes());
        buf[0x18..0x1C].copy_from_slice(&(code.len() as u32).to_le_bytes());
        let end = 0x100 + code.len();
        buf[0x20..0x24].copy_from_slice(&(end as u32).to_le_bytes());
        buf[0x24..0x28].copy_from_slice(&(code.len() as u32).to_le_bytes());
        buf[0x30..0x34].copy_from_slice(&(end as u32).to_le_bytes());
        buf[0x34..0x38].copy_from_slice(&(code.len() as u32).to_le_bytes());
        buf[0x40..0x50].copy_from_slice(&build_id);
        buf[0x100..].copy_from_slice(code);
        buf
    }

    #[test]
    fn screen_and_aspect_patch_workflows_enforce_safety_and_roundtrip() {
        let root = temp_dir("aspect");
        let dump = root.join("dump").join("0100000000ABC000");
        std::fs::create_dir_all(dump.join("exefs")).unwrap();
        std::fs::create_dir_all(dump.join("romfs")).unwrap();
        let bid = [0xA1, 0xB2, 0xC3, 0xD4, 0xE5, 0xF6, 0x07, 0x18, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF, 0x00];
        let mut code = vec![0x1F, 0x20, 0x03, 0xD5, 0x00, 0x10, 0x2E, 0x1E];
        code.resize(0x40, 0x00);
        std::fs::write(dump.join("exefs").join("main"), synthetic_nso_with_word(bid, &code)).unwrap();

        let proj = root.join("proj");
        crate::project::init_from_dump(&dump, &proj, &ProjectInitOptions::default()).unwrap();
        let screen_path = proj.join("display").join("screen.toml");
        std::fs::create_dir_all(screen_path.parent().unwrap()).unwrap();
        std::fs::write(
            &screen_path,
            "format = \"pnk-display/1\"\n# Keep screen comment\n\n[support]\nmin_aspect = 1.0\nmax_aspect = 2.4\nmodes = [\"native_fill\"]\ngrade = \"full\"\n",
        )
        .unwrap();

        let sc_doc = ScreenConfigDoc {
            half_aspect: true,
            modes: vec!["native_fill".into(), "half_aspect".into()],
            screen_mode: Some("free".into()),
            screen_mode_free: Some(true),
            ram_saver: Some(true),
            ..ScreenConfigDoc::default()
        };
        let sc_saved = save_screen_config(&proj, &sc_doc, Some("20:9"), OperationMode::Handheld).unwrap();
        assert!(sc_saved.ok && sc_saved.written);
        assert!(sc_saved.plan.as_ref().unwrap().half_aspect);
        assert!(std::fs::read_to_string(&screen_path).unwrap().contains("# Keep screen comment"));
        let loaded_sc = load_screen_config_doc(&proj).unwrap();
        assert!(loaded_sc.half_aspect);
        assert_eq!(loaded_sc.ram_saver, Some(true));
        let rt_on = std::fs::read_to_string(proj.join("profile").join("runtime.toml")).unwrap();
        assert!(rt_on.contains("ram_saver = true"));
        assert!(parse_runtime_toml(rt_on.as_bytes()).unwrap().display_defaults.ram_saver);

        let sc_off = ScreenConfigDoc { ram_saver: Some(false), ..loaded_sc };
        save_screen_config(&proj, &sc_off, Some("20:9"), OperationMode::Handheld).unwrap();
        let rt_off = std::fs::read_to_string(proj.join("profile").join("runtime.toml")).unwrap();
        assert!(!rt_off.contains("ram_saver"));
        assert!(!parse_runtime_toml(rt_off.as_bytes()).unwrap().display_defaults.ram_saver);

        let build_id_hex = "A1B2C3D4E5F6071899AABBCCDDEEFF00".to_string();

        // Reject missing Build ID binding.
        let no_build = AspectPatchDraft {
            id: Some("aspect-main".into()),
            offset: 0x04,
            formula: "ratio".into(),
            expect_hex: Some("00 10 2E 1E".into()),
            ..AspectPatchDraft::default()
        };
        assert!(!preview_aspect_patch(&proj, &no_build, Some(&dump)).unwrap().ok);

        // Reject unaligned offset.
        let unaligned = AspectPatchDraft {
            id: Some("aspect-main".into()),
            offset: 0x06,
            formula: "ratio".into(),
            builds: vec![build_id_hex.clone()],
            expect_hex: Some("00 10 2E 1E".into()),
            ..AspectPatchDraft::default()
        };
        assert!(!preview_aspect_patch(&proj, &unaligned, Some(&dump)).unwrap().ok);

        // Reject wrong original 4-byte word against linked dump.
        let bad_word = AspectPatchDraft {
            id: Some("aspect-main".into()),
            offset: 0x04,
            formula: "ratio".into(),
            builds: vec![build_id_hex.clone()],
            expect_hex: Some("FF FF FF FF".into()),
            ..AspectPatchDraft::default()
        };
        let bad_word_rep = preview_aspect_patch(&proj, &bad_word, Some(&dump)).unwrap();
        assert!(!bad_word_rep.ok);
        assert!(bad_word_rep.errors.iter().any(|e| e.contains("mismatch")));

        // Save valid Build-ID-bound aspect_float patch.
        let good = AspectPatchDraft {
            id: Some("aspect-main".into()),
            offset: 0x04,
            formula: "ratio".into(),
            builds: vec![build_id_hex.clone()],
            expect_hex: Some("00 10 2E 1E".into()),
            ..AspectPatchDraft::default()
        };
        let saved = save_aspect_patch(&proj, &good, Some(&dump)).unwrap();
        assert!(saved.ok && saved.written);

        // Reject overlapping conflict with existing patch.
        let overlap = AspectPatchDraft {
            id: Some("aspect-dup".into()),
            offset: 0x04,
            formula: "inv_ratio".into(),
            builds: vec![build_id_hex],
            expect_hex: Some("00 10 2E 1E".into()),
            ..AspectPatchDraft::default()
        };
        let overlap_rep = preview_aspect_patch(&proj, &overlap, Some(&dump)).unwrap();
        assert!(!overlap_rep.ok);
        assert!(overlap_rep.errors.iter().any(|e| e.contains("conflict")));

        std::fs::remove_dir_all(&root).unwrap();
    }
}
