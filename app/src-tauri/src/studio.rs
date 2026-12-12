//! Universal Studio commands for Mistel (`studio.rs`): target listing, artifact verification
//! (`.pnk`, `.mnmf`, `.mncf`), unsigned project export (`mistel.toml` / `kit.toml`), `.pnk` diffing,
//! content recipe inspection/preview/apply, and Native Screen Fill planning.
//!
//! Every command runs blocking `mistel_core` work off the window's main thread.

use std::path::{Path, PathBuf};

use mistel_core::content_patch::{
    apply_content_recipes, list_content_file, preview_content_recipes, save_content_recipe,
    ContentApplyReport, ContentListReport, ContentMergeReport, MergeOptions, RecipeDraft,
    RecipeSaveReport,
};
use mistel_core::display_plan::{
    plan_display_from_files, DisplayPlanReport, OperationMode, SafeInsets,
};
use mistel_core::kit_verify::{diff_kits, load_trust_list_file, KitDiffReport};
use mistel_core::targets::{
    TargetInfo, TargetRegistry, UniversalExportReport, UniversalVerifyReport,
};
use mistel_core::trust::{everyone, TrustFile};
use mistel_core::{Error, Result as CoreResult};
use mncf::signature::TrustList;
use serde::Deserialize;
use tauri::AppHandle;

use crate::{blocking_core, config_dir, settings};

/// Accepts either a `"left,top,right,bottom"` CSV string or a structured [`SafeInsets`] object.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum InsetsParam {
    Csv(String),
    Struct(SafeInsets),
}

fn clean_opt_path(path: Option<PathBuf>) -> Option<PathBuf> {
    path.filter(|p| !p.as_os_str().is_empty())
}

fn clean_opt_str(value: Option<String>) -> Option<String> {
    value
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn resolve_trust_list(
    trust_path: Option<&Path>,
    app_config_dir: Option<&Path>,
) -> CoreResult<Option<TrustList>> {
    if let Some(path) = trust_path {
        return load_trust_list_file(path).map(Some);
    }
    if let Some(dir) = app_config_dir {
        if let Ok(list) = everyone(&settings::app_keys(dir), &TrustFile::new(dir)) {
            return Ok(Some(list));
        }
    }
    Ok(None)
}

fn parse_insets_param(insets: Option<&InsetsParam>) -> CoreResult<SafeInsets> {
    match insets {
        None => Ok(SafeInsets::default()),
        Some(InsetsParam::Csv(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                Ok(SafeInsets::default())
            } else {
                SafeInsets::parse_csv(trimmed)
            }
        }
        Some(InsetsParam::Struct(si)) => {
            si.validate()?;
            Ok(*si)
        }
    }
}

fn merge_options(features: Option<Vec<String>>, locale: Option<String>) -> MergeOptions {
    let mut opts = MergeOptions::with_features(
        features
            .unwrap_or_default()
            .into_iter()
            .map(|f| f.trim().to_string())
            .filter(|f| !f.is_empty()),
    );
    if let Some(loc) = clean_opt_str(locale) {
        opts.locale = loc;
    }
    opts
}

pub fn list_targets() -> Vec<TargetInfo> {
    TargetRegistry::with_defaults().list_targets()
}

pub fn verify_artifact_with_config(
    path: &Path,
    dump: Option<&Path>,
    trust_path: Option<&Path>,
    app_config_dir: Option<&Path>,
) -> CoreResult<UniversalVerifyReport> {
    let trust_list = resolve_trust_list(trust_path, app_config_dir)?;
    TargetRegistry::with_defaults().verify_artifact(path, dump, trust_list.as_ref())
}

pub fn export_project(
    target: &str,
    project_dir: &Path,
    output_path: &Path,
    dry_run: bool,
) -> CoreResult<UniversalExportReport> {
    let registry = TargetRegistry::with_defaults();
    let effective_output = if dry_run && output_path.as_os_str().is_empty() {
        let ext = registry
            .list_targets()
            .into_iter()
            .find(|t| t.id.eq_ignore_ascii_case(target.trim()))
            .map(|t| t.extension)
            .unwrap_or_else(|| "out".to_string());
        PathBuf::from(format!("dry-run.{ext}"))
    } else if !dry_run && output_path.as_os_str().is_empty() {
        return Err(Error::Value(
            "outputPath is required when dryRun is false".into(),
        ));
    } else {
        output_path.to_path_buf()
    };
    registry.export(target, project_dir, &effective_output, dry_run)
}

pub fn diff_pnk_artifacts(old_path: &Path, new_path: &Path) -> CoreResult<KitDiffReport> {
    diff_kits(old_path, new_path)
}

pub fn list_content(path: &Path, inner: Option<&str>) -> CoreResult<ContentListReport> {
    list_content_file(path, inner)
}

pub fn preview_content(
    target: &Path,
    recipes: &[PathBuf],
    features: Vec<String>,
    locale: Option<String>,
) -> CoreResult<ContentMergeReport> {
    let opts = merge_options(Some(features), locale);
    preview_content_recipes(target, recipes, &opts)
}

pub fn apply_content(
    input: &Path,
    output: &Path,
    recipes: &[PathBuf],
    features: Vec<String>,
    locale: Option<String>,
) -> CoreResult<ContentApplyReport> {
    let opts = merge_options(Some(features), locale);
    apply_content_recipes(input, output, recipes, &opts)
}

pub fn save_recipe(
    output_path: &Path,
    draft: &RecipeDraft,
    source_file: Option<&Path>,
) -> CoreResult<RecipeSaveReport> {
    save_content_recipe(output_path, draft, source_file)
}

pub fn plan_display(
    screen_toml_path: &Path,
    aspect: &str,
    mode: Option<&str>,
    insets: Option<&InsetsParam>,
    panes_json_path: Option<&Path>,
    blyt_path: Option<&Path>,
) -> CoreResult<DisplayPlanReport> {
    let op_mode = match mode.map(str::trim).filter(|s| !s.is_empty()) {
        Some(m) => OperationMode::parse(m)?,
        None => OperationMode::Handheld,
    };
    let parsed_insets = parse_insets_param(insets)?;
    plan_display_from_files(
        screen_toml_path,
        aspect,
        op_mode,
        parsed_insets,
        panes_json_path,
        blyt_path,
    )
}

#[tauri::command]
pub async fn studio_targets() -> CoreResult<Vec<TargetInfo>> {
    blocking_core(|| Ok(list_targets())).await
}

#[tauri::command]
pub async fn studio_verify(
    app: AppHandle,
    path: PathBuf,
    dump: Option<PathBuf>,
    trust: Option<PathBuf>,
) -> CoreResult<UniversalVerifyReport> {
    let dir = config_dir(&app).ok();
    let dump = clean_opt_path(dump);
    let trust = clean_opt_path(trust);
    blocking_core(move || {
        verify_artifact_with_config(&path, dump.as_deref(), trust.as_deref(), dir.as_deref())
    })
    .await
}

#[tauri::command]
pub async fn studio_export(
    target: String,
    project_dir: PathBuf,
    output_path: PathBuf,
    dry_run: bool,
) -> CoreResult<UniversalExportReport> {
    blocking_core(move || export_project(&target, &project_dir, &output_path, dry_run)).await
}

#[tauri::command]
pub async fn studio_diff(old_path: PathBuf, new_path: PathBuf) -> CoreResult<KitDiffReport> {
    blocking_core(move || diff_pnk_artifacts(&old_path, &new_path)).await
}

#[tauri::command]
pub async fn studio_content_list(
    path: PathBuf,
    inner: Option<String>,
) -> CoreResult<ContentListReport> {
    let inner = clean_opt_str(inner);
    blocking_core(move || list_content(&path, inner.as_deref())).await
}

#[tauri::command]
pub async fn studio_content_preview(
    target: PathBuf,
    recipes: Vec<PathBuf>,
    features: Option<Vec<String>>,
    locale: Option<String>,
) -> CoreResult<ContentMergeReport> {
    let features = features.unwrap_or_default();
    blocking_core(move || preview_content(&target, &recipes, features, locale)).await
}

#[tauri::command]
pub async fn studio_content_apply(
    input: PathBuf,
    output: PathBuf,
    recipes: Vec<PathBuf>,
    features: Option<Vec<String>>,
    locale: Option<String>,
) -> CoreResult<ContentApplyReport> {
    let features = features.unwrap_or_default();
    blocking_core(move || apply_content(&input, &output, &recipes, features, locale)).await
}

#[tauri::command]
pub async fn studio_content_save_recipe(
    output_path: PathBuf,
    draft: RecipeDraft,
    source_file: Option<PathBuf>,
) -> CoreResult<RecipeSaveReport> {
    let source_file = clean_opt_path(source_file);
    blocking_core(move || save_recipe(&output_path, &draft, source_file.as_deref())).await
}

#[tauri::command]
pub async fn studio_display_plan(
    screen_toml_path: PathBuf,
    aspect: String,
    mode: Option<String>,
    insets: Option<InsetsParam>,
    panes_json_path: Option<PathBuf>,
    blyt_path: Option<PathBuf>,
) -> CoreResult<DisplayPlanReport> {
    let panes = clean_opt_path(panes_json_path);
    let blyt = clean_opt_path(blyt_path);
    blocking_core(move || {
        plan_display(
            &screen_toml_path,
            &aspect,
            mode.as_deref(),
            insets.as_ref(),
            panes.as_deref(),
            blyt.as_deref(),
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "mistel-studio-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write_file(path: &Path, content: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }

    fn create_universal_project(dir: &Path) {
        write_file(
            &dir.join("mistel.toml"),
            br#"format = "mistel-project/1"
id = "example/studio-fixture"
title_id = "0100000000ABC000"
name = "Studio Fixture"
version = "1.0.0"
authors = ["tester"]
license = "MIT"
summary = "Synthetic universal project for Studio backend tests."

[game]
platform = "switch"
program_id = "0100000000ABC000"
engine = "ue4"
category = "action"

[builds."1.0.0"]
main = "112233445566778899AABBCCDDEEFF00"
status = "verified"
shaders = "base"

[capabilities]
runtime_tuning = true
typed_patches = true
raw_code_cuts = false
content_recipes = true
native_screen_fill = true
custom_readers = false
anchors = false

[targets.peanuts]
core_api = 2
min_app = "0.3.0"
profile_schema = 7
shader_chain = 1

[targets.mnmf]
kinds = ["text"]
part_id = "online-labels"
part_name = "Online Labels"
"#,
        );
        write_file(
            &dir.join("compat.toml"),
            br#"format = "pnk-compat/1"

[overall]
status = "playable"
confidence = "device-verified"
tested_versions = ["1.0.0"]
recommended_version = "1.0.0"
summary = "Synthetic fixture runs cleanly."
"#,
        );
        write_file(
            &dir.join("profile/game.tsv"),
            b"title\t0100000000ABC000\nengine\tue4\n",
        );
        write_file(
            &dir.join("profile/patches.toml"),
            br#"format = "patch-ops/1"

[[op]]
id = "fps-interval"
op = "fps_interval"
site = 0x1040
expect = "1F 20 03 D5"
mode = "from_target_fps"
"#,
        );
        write_file(
            &dir.join("shaders/base/shader_map.tsv"),
            b"hash\tname\n0123456789abcdef\tbase_vs\n",
        );
        write_file(
            &dir.join("display/screen.toml"),
            br#"format = "pnk-display/1"

[support]
min_aspect = 1.0
max_aspect = 2.4
modes = ["native_fill", "16:9", "20:9", "21:9", "4:3", "1:1"]
grade = "full"
respect_safe_insets = true

[resolution]
strategy = "hor_plus_vert_plus"
base_handheld = [1280, 720]
base_docked = [1920, 1080]
align = 8

[camera]
wider_fov_mode = "maintain_y_fov"
taller_fov_mode = "maintain_x_fov"
unconstrain_aspect = true
movies = "aspect_fit"

[ui]
mode = "reanchor"
safe_area_margin_pct = 1.5
"#,
        );
        write_file(
            &dir.join("content/online.toml"),
            br#"format = "mistel-content-patch/1"

[[patch]]
id = "online-label"
when = "feature:peanuts_online"
kind = "json"
target = "config.json"
expect_format = "json"

[patch.entries]
"network.mode" = "peanuts_online"
"#,
        );
    }

    #[test]
    fn studio_targets_lists_registered_adapters() {
        let targets = list_targets();
        let ids: Vec<&str> = targets.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["peanuts", "mnmf", "mncf"]);
        assert!(
            targets
                .iter()
                .find(|t| t.id == "peanuts")
                .unwrap()
                .can_export
        );
        assert!(targets.iter().find(|t| t.id == "mnmf").unwrap().can_export);
        assert!(!targets.iter().find(|t| t.id == "mncf").unwrap().can_export);
    }

    #[test]
    fn studio_export_dry_run_and_verify_across_pnk_and_mnmf_and_rejects_game_data() {
        let root = temp_dir("export-verify");
        let project = root.join("proj");
        create_universal_project(&project);

        // Dry-run export succeeds without writing to disk, even with empty output path.
        let dry_pnk = export_project("peanuts", &project, Path::new(""), true).unwrap();
        assert!(dry_pnk.ok && dry_pnk.dry_run && !dry_pnk.written && !dry_pnk.signed);
        assert_eq!(dry_pnk.target_id, "peanuts");

        let dry_mnmf = export_project("mnmf", &project, Path::new(""), true).unwrap();
        assert!(dry_mnmf.ok && dry_mnmf.dry_run && !dry_mnmf.written && !dry_mnmf.signed);
        assert_eq!(dry_mnmf.target_id, "mnmf");

        // Real unsigned exports + universal verification.
        let pnk_out = root.join("out.pnk");
        let mnmf_out = root.join("out.mnmf");
        let exp_pnk = export_project("peanuts", &project, &pnk_out, false).unwrap();
        let exp_mnmf = export_project("mnmf", &project, &mnmf_out, false).unwrap();
        assert!(exp_pnk.written && pnk_out.exists());
        assert!(exp_mnmf.written && mnmf_out.exists());

        let v_pnk = verify_artifact_with_config(&pnk_out, None, None, None).unwrap();
        assert!(v_pnk.ok, "pnk verify errors: {:?}", v_pnk.errors);
        assert_eq!(v_pnk.artifact_kind, "pnk");
        assert_eq!(v_pnk.trust_tier, "local_unsigned");

        let v_mnmf = verify_artifact_with_config(&mnmf_out, None, None, None).unwrap();
        assert!(v_mnmf.ok, "mnmf verify errors: {:?}", v_mnmf.errors);
        assert_eq!(v_mnmf.artifact_kind, "mnmf");
        assert_eq!(v_mnmf.trust_tier, "local_unsigned");

        // Zero-game-data rejection across targets.
        write_file(&project.join("content/prod.keys"), b"forbidden");
        for target in ["peanuts", "mnmf"] {
            let err = export_project(target, &project, &root.join(format!("bad.{target}")), true)
                .unwrap_err();
            assert!(err.to_string().contains("forbidden"), "{err}");
        }

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn studio_content_preview_and_apply_preserve_original_and_detect_diffs() {
        let root = temp_dir("content");
        let target = root.join("config.json");
        let output = root.join("overlay/config.json");
        let recipe = root.join("online.toml");

        write_file(
            &target,
            b"{\n  \"network\": {\n    \"mode\": \"stock\"\n  },\n  \"audio\": 1\n}\n",
        );
        write_file(
            &recipe,
            br#"format = "mistel-content-patch/1"

[[patch]]
id = "online-mode"
when = "feature:peanuts_online"
kind = "json"
target = "config.json"
expect_format = "json"

[patch.entries]
"network.mode" = "peanuts_online"
"#,
        );

        let listed = list_content(&target, None).unwrap();
        assert_eq!(listed.format, "json");
        assert_eq!(
            listed.entries.get("network.mode").map(String::as_str),
            Some("stock")
        );

        // Feature off -> skipped.
        let skipped =
            preview_content(&target, std::slice::from_ref(&recipe), vec![], None).unwrap();
        assert!(skipped.ok);
        assert!(!skipped.changed);
        assert_eq!(skipped.skipped_recipes.len(), 1);
        assert_eq!(skipped.skipped_recipes[0].reason, "feature-disabled");

        // Feature on -> applied cleanly.
        let prev = preview_content(
            &target,
            std::slice::from_ref(&recipe),
            vec!["peanuts_online".to_string()],
            None,
        )
        .unwrap();
        assert!(prev.ok && prev.changed);
        assert_eq!(prev.applied_recipes.len(), 1);
        assert_eq!(prev.diffs.len(), 1);
        assert_eq!(prev.diffs[0].before.as_deref(), Some("stock"));
        assert_eq!(prev.diffs[0].after, "peanuts_online");
        assert!(prev.conflicts.is_empty());

        // Atomic write refuses input == output, succeeds on separate output.
        assert!(apply_content(
            &target,
            &target,
            std::slice::from_ref(&recipe),
            vec!["peanuts_online".to_string()],
            None,
        )
        .is_err());
        let applied = apply_content(
            &target,
            &output,
            &[recipe],
            vec!["peanuts_online".to_string()],
            None,
        )
        .unwrap();
        assert!(applied.written && output.exists());
        assert_eq!(applied.merge.output_sha256, prev.output_sha256);

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn studio_display_plan_computes_resolution_and_panes() {
        let root = temp_dir("display");
        let project = root.join("proj");
        create_universal_project(&project);
        let screen_toml = project.join("display/screen.toml");
        let panes_json = root.join("panes.json");
        write_file(
            &panes_json,
            br#"{
  "designWidth": 1920,
  "designHeight": 1080,
  "panes": [
    { "id": "minimap", "x": 1680, "y": 40, "w": 200, "h": 200 }
  ]
}"#,
        );

        let insets = InsetsParam::Csv("0.02,0.01,0.02,0.01".to_string());
        let report = plan_display(
            &screen_toml,
            "20:9",
            Some("docked"),
            Some(&insets),
            Some(&panes_json),
            None,
        )
        .unwrap();
        assert!(report.ok);
        assert_eq!(report.resolution.width, 2400);
        assert_eq!(report.resolution.height, 1080);
        assert_eq!(report.resolution.orientation, "wider_hor_plus");
        assert_eq!(report.camera.fov_mode, "maintain_y_fov");
        assert_eq!(report.camera.movie.fit_kind, "pillarbox");
        let ui = report.ui.unwrap();
        assert_eq!(ui.panes.len(), 1);
        assert_eq!(ui.panes[0].anchor, "top_right");

        std::fs::remove_dir_all(&root).unwrap();
    }

    fn build_synthetic_le_flyt(canvas_w: f32, canvas_h: f32) -> Vec<u8> {
        let mut lyt1 = Vec::new();
        lyt1.extend_from_slice(b"lyt1");
        lyt1.extend_from_slice(&20u32.to_le_bytes());
        lyt1.push(1); // drawn_from_center = true
        lyt1.extend_from_slice(&[0u8; 3]);
        lyt1.extend_from_slice(&canvas_w.to_bits().to_le_bytes());
        lyt1.extend_from_slice(&canvas_h.to_bits().to_le_bytes());

        let mut pic1 = Vec::with_capacity(0x54);
        pic1.extend_from_slice(b"pic1");
        pic1.extend_from_slice(&0x54u32.to_le_bytes());
        pic1.push(1); // flags
        pic1.push(0); // origin center
        pic1.push(255); // alpha
        pic1.push(0);
        let mut name_buf = [0u8; 24];
        let name = b"P_HudTopLeft";
        name_buf[..name.len()].copy_from_slice(name);
        pic1.extend_from_slice(&name_buf);
        pic1.extend_from_slice(&[0u8; 8]); // userdata
        let tx = (32.0f32 + 160.0f32) - canvas_w / 2.0;
        let ty = canvas_h / 2.0 - (24.0f32 + 32.0f32);
        for v in [
            tx, ty, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 1.0f32, 1.0f32, 320.0f32, 64.0f32,
        ] {
            pic1.extend_from_slice(&v.to_bits().to_le_bytes());
        }

        let total_size = (20 + lyt1.len() + pic1.len()) as u32;
        let mut out = Vec::with_capacity(total_size as usize);
        out.extend_from_slice(b"FLYT");
        out.extend_from_slice(&[0xFF, 0xFE]);
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0x0502_0000u32.to_le_bytes());
        out.extend_from_slice(&total_size.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&lyt1);
        out.extend_from_slice(&pic1);
        out
    }

    #[test]
    fn studio_content_save_recipe_and_blyt_display_plan_work_end_to_end() {
        let root = temp_dir("save-and-blyt");
        let project = root.join("proj");
        create_universal_project(&project);

        let src_json = root.join("config.json");
        write_file(
            &src_json,
            b"{\n  \"network\": {\n    \"mode\": \"stock\"\n  }\n}\n",
        );

        let mut entries = std::collections::BTreeMap::new();
        entries.insert("network.mode".to_string(), "peanuts_online".to_string());
        let draft = RecipeDraft {
            id: "visual-online".to_string(),
            layer: "kit_content".to_string(),
            when: Some("feature:peanuts_online".to_string()),
            kind: "json".to_string(),
            target: "config.json".to_string(),
            expect_sha256: None,
            expect_format: Some("json".to_string()),
            locale: "en".to_string(),
            entries,
        };
        let recipe_out = root.join("recipes/visual_online.toml");
        let saved = save_recipe(&recipe_out, &draft, Some(&src_json)).unwrap();
        assert!(saved.ok && recipe_out.exists());

        let preview = preview_content(
            &src_json,
            &[recipe_out],
            vec!["peanuts_online".to_string()],
            Some("en".to_string()),
        )
        .unwrap();
        assert!(preview.changed);
        assert_eq!(preview.diffs[0].after, "peanuts_online");

        // Synthetic LE FLYT layout extracts panes cleanly via studio display planner.
        let blyt_path = root.join("Hud.bflyt");
        write_file(&blyt_path, &build_synthetic_le_flyt(1280.0, 720.0));
        let screen_toml = project.join("display/screen.toml");
        let plan = plan_display(
            &screen_toml,
            "20:9",
            Some("docked"),
            None,
            None,
            Some(&blyt_path),
        )
        .unwrap();
        let ui = plan.ui.unwrap();
        assert_eq!(ui.design_width, 1280.0);
        assert_eq!(ui.design_height, 720.0);
        assert_eq!(ui.panes.len(), 1);
        assert_eq!(ui.panes[0].id, "P_HudTopLeft");
        assert_eq!(ui.panes[0].anchor, "top_left");

        std::fs::remove_dir_all(&root).unwrap();
    }
}
