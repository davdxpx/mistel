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

use crate::error::{io_error, read, write_atomic, Error, Result};
use crate::profile_edit::{
    check_patches_bytes_against_dump, preview_typed_patch_op, upsert_typed_patch_op, PatchOpDraft, PatchesCheckReport,
};
use crate::project::load_project;
use crate::toml_roundtrip::{
    ensure_table, parse_doc, render_doc, set_or_remove_bool, set_or_remove_in_nested_table, set_or_remove_int,
    set_or_remove_str, set_or_remove_value,
};

const VALID_PRESENT_INTERVALS: [&str; 2] = ["game", "display"];
const VALID_AUDIO_CLOCKS: [&str; 3] = ["frames", "wall", "hybrid"];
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
    pub raw_terms: Vec<String>,
    #[serde(default)]
    pub recommend: Option<String>,
    #[serde(default)]
    pub set_option: Option<String>,
    #[serde(default)]
    pub set_policy: Option<String>,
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
        && id.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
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
                raw_terms: when.map(|w| read_str_vec(w, "raw_terms")).unwrap_or_default(),
                recommend: read_opt_str(t, "recommend"),
                set_option: read_opt_str(t, "set_option"),
                set_policy: read_opt_str(t, "set_policy"),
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
            (Some(2), Some("turnip"))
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
            errors.push(format!("options[{idx}].id {id:?} must match [a-z][a-z0-9_-]* (max 64 chars)"));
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
        if let Some(ref so) = rule.set_option.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if !ids.is_empty() && !ids.contains(*so) {
                errors.push(format!("driver_rules[{idx}].set_option references unknown option {so:?}"));
            }
        }
        if rule.recommend.is_none() && rule.set_option.is_none() && rule.set_policy.is_none() && rule.note.is_none() {
            warnings.push(format!("driver_rules[{idx}] has no recommend, set_option, set_policy, or note"));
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
                    implies: Some("sharp_mode".into()),
                    needs: Some("sharp_mode".into()),
                    group: Some("visuals".into()),
                    bind_patch_set: None,
                },
            ],
            driver_rules: vec![DriverRuleDoc {
                any: false,
                gpu_vendor: Some(0x5143),
                driver_id: Some(2),
                driver_version_expr: vec![">=25.0.0".into()],
                raw_terms: vec!["adreno7xx".into()],
                recommend: Some("turnip".into()),
                set_option: Some("sharp_mode".into()),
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
        assert_eq!(reloaded.options[1].implies.as_deref(), Some("sharp_mode"));
        assert_eq!(reloaded.options[1].needs.as_deref(), Some("sharp_mode"));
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
}
