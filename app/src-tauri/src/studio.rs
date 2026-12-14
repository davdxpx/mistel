//! Universal Studio commands for Mistel (`studio.rs`): target listing, artifact verification
//! (`.pnk`, `.mnmf`, `.mncf`), unsigned project export (`mistel.toml` / `kit.toml`), `.pnk` diffing,
//! content recipe inspection/preview/apply, and Native Screen Fill planning.
//!
//! Every command runs blocking `mistel_core` work off the window's main thread.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mistel_core::content_patch::{
    apply_content_recipes, list_content_file, preview_content_recipes, save_content_recipe,
    ContentApplyReport, ContentListReport, ContentMergeReport, MergeOptions, RecipeDraft,
    RecipeSaveReport,
};
use mistel_core::display_plan::{
    plan_display_from_files, DisplayPlanReport, OperationMode, SafeInsets,
};
use mistel_core::dump::{inspect_dump, DumpReport};
use mistel_core::dump_link::{check_dump_link, DumpLink, DumpLinkState};
use mistel_core::keystore::Keys;
use mistel_core::kit_cert::{
    inspect_kit_cert_bytes, inspect_kit_cert_file, parse_revoked_input, parse_root_keys_map,
    CertificateInfo, MAX_CERT_FILE,
};
use mistel_core::kit_verify::{diff_kits, load_trust_list_file, KitDiffReport, VerifyOptions};
use mistel_core::lab::{
    LabPullReport, LabPushReport, LabRegistry, LabTarget, SmokeOptions, SmokeReport,
    TargetValidation,
};
use mistel_core::profile_edit::{
    compile_runtime_profile, load_and_check_patches, load_runtime_profile, save_patches_toml,
    save_runtime_profile, CompileProfileReport, PatchesCheckReport, RuntimeConfigDoc,
    RuntimeSaveReport,
};
use mistel_core::project::{
    append_device_report, init_from_dump, load_project, validate_project_tree, DeviceReportDraft,
    ProjectInitOptions, ProjectInitReport,
};
use mistel_core::recomp::{
    list_engines, load_recomp_env, recomp_build_importer, recomp_connect_engine, recomp_diagnose,
    recomp_doctor, recomp_ingest, recomp_next, recomp_pack, recomp_port_update, recomp_probe,
    recomp_survey, save_recomp_env, ConnectEngineOptions, ConnectEngineReport, EngineDescriptor,
    RecompBuildImporterOptions, RecompBuildImporterReport, RecompDiagnoseOptions,
    RecompDiagnoseReport, RecompDoctorReport, RecompEnvConfig, RecompGuideReport,
    RecompIngestOptions, RecompIngestReport, RecompPackOptions, RecompPackReport,
    RecompPortUpdateOptions, RecompPortUpdateReport, RecompProbeReport, RecompSurveyOptions,
    RecompSurveyReport, SystemRecompRunner,
};
use mistel_core::targets::{
    peanuts::PeanutsTarget, verify_artifact_with_options, TargetInfo, TargetRegistry,
    UniversalExportReport, UniversalVerifyReport,
};
use mistel_core::trust::{everyone, TrustFile};
use mistel_core::{Error, Result as CoreResult};
use mncf::signature::TrustList;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use zeroize::Zeroizing;

use crate::{blocking_core, config_dir, data_dir, settings, toolchain};

fn engines_dir(app: &AppHandle) -> CoreResult<PathBuf> {
    data_dir(app)
        .or_else(|_| config_dir(app))
        .map(|d| d.join("engines"))
}

/// Summary of an opened Kit Studio project used to share context across Studio steps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioProjectInfo {
    pub project_dir: String,
    pub manifest_path: String,
    pub source_format: String,
    pub id: String,
    pub title_id: String,
    pub name: String,
    pub version: String,
    pub engine: String,
    pub romfs_marker: Option<String>,
    pub builds: Vec<String>,
    pub has_display_config: bool,
    pub display_config_path: Option<String>,
    pub seeds_dir: String,
    pub content_recipes: Vec<String>,
    /// The project's dump on this computer, checked on open (never stored in the project).
    pub dump: DumpLink,
}

/// ADB availability reported to the Studio UI (`found`, resolved path, managed vs system, searched paths).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioAdbStatus {
    pub found: bool,
    pub path: Option<String>,
    pub managed: bool,
    pub looked: Vec<String>,
}

/// Combined ADB status and discovered lab targets (`android-adb` + `desktop-local`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioLabDiscoveryReport {
    pub adb: StudioAdbStatus,
    pub targets: Vec<LabTarget>,
    pub diagnostics: Vec<String>,
}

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

pub fn inspect_dump_dir(dump_dir: &Path) -> CoreResult<DumpReport> {
    let report = inspect_dump(dump_dir)?;
    if !report.exefs_present && !report.romfs.present {
        return Err(Error::coded(
            "dump.no_exefs",
            format!(
                "dump inspect: neither exefs/ nor romfs/ under {}",
                dump_dir.display()
            ),
        ));
    }
    Ok(report)
}

/// The file in Mistel's config folder that keeps each kit project's dump folder on this computer.
const KIT_DUMPS_FILE: &str = "kit-dumps.json";

/// Dump folders per project id, as this computer knows them. A missing or unreadable file is no links at all.
pub fn read_dump_links(config_dir: &Path) -> BTreeMap<String, String> {
    std::fs::read(config_dir.join(KIT_DUMPS_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Sets (or with `None` removes) the dump folder of one project id.
pub fn write_dump_link(
    config_dir: &Path,
    project_id: &str,
    dump_dir: Option<&Path>,
) -> CoreResult<()> {
    let mut links = read_dump_links(config_dir);
    match dump_dir {
        Some(d) => {
            links.insert(project_id.to_string(), d.display().to_string());
        }
        None => {
            links.remove(project_id);
        }
    }
    std::fs::create_dir_all(config_dir)
        .map_err(|e| mistel_core::error::io_error(config_dir, &e))?;
    let bytes = serde_json::to_vec_pretty(&links).map_err(|e| Error::Value(e.to_string()))?;
    mistel_core::error::write_atomic(&config_dir.join(KIT_DUMPS_FILE), &bytes)
}

/// Opens a project and checks its dump link from this computer's settings.
pub fn open_project_with_links(
    project_dir: &Path,
    config_dir: &Path,
) -> CoreResult<StudioProjectInfo> {
    let id = load_project(project_dir)?.id;
    let links = read_dump_links(config_dir);
    let dump = links.get(&id).map(PathBuf::from);
    open_studio_project_with_dump(project_dir, dump.as_deref())
}

/// Checks a dump folder against the project and remembers it. The link is kept when the folder holds this game
/// (also in a version the kit does not list yet, which the app then shows as a problem to resolve); another game
/// or an unreadable folder is refused and nothing is stored.
pub fn link_project_dump(
    project_dir: &Path,
    dump_dir: &Path,
    config_dir: &Path,
) -> CoreResult<StudioProjectInfo> {
    let project = load_project(project_dir)?;
    inspect_dump_dir(dump_dir)?;
    let link = check_dump_link(&project, Some(dump_dir));
    match link.state {
        DumpLinkState::OtherTitle => {
            return Err(Error::coded(
                "dump.other_title",
                format!(
                    "dump Title ID {} is not the kit's {}",
                    link.title_id.as_deref().unwrap_or("(none)"),
                    project.title_id
                ),
            ))
        }
        DumpLinkState::Missing => {
            return Err(Error::coded(
                "dump.missing",
                format!("dump link: {} cannot be read", dump_dir.display()),
            ))
        }
        _ => {}
    }
    write_dump_link(config_dir, &project.id, Some(dump_dir))?;
    open_studio_project_with_dump(project_dir, Some(dump_dir))
}

/// Reads a screenshot for the window as a data URL. Only image files Mistel writes are read, up to 16 MiB.
pub fn read_image_data_url(path: &Path) -> CoreResult<String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        _ => {
            return Err(Error::Value(format!(
                "{} is not a png, jpeg or webp image",
                path.display()
            )))
        }
    };
    let meta = std::fs::metadata(path).map_err(|e| mistel_core::error::io_error(path, &e))?;
    if meta.len() > 16 * 1024 * 1024 {
        return Err(Error::Value(format!(
            "{} is larger than 16 MiB",
            path.display()
        )));
    }
    let bytes = mistel_core::error::read(path)?;
    Ok(format!(
        "data:{mime};base64,{}",
        mncf::base64::encode(&bytes)
    ))
}

pub fn init_project_from_dump(
    dump_dir: &Path,
    project_dir: &Path,
    name: Option<String>,
    targets: Vec<String>,
    version: Option<String>,
    force: bool,
) -> CoreResult<ProjectInitReport> {
    let opts = ProjectInitOptions {
        name: clean_opt_str(name),
        title_id: None,
        targets: targets
            .into_iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect(),
        version: clean_opt_str(version),
        force,
    };
    init_from_dump(dump_dir, project_dir, &opts)
}

/// Validates and loads an existing Mistel kit project folder into a shared Studio context, without a dump.
pub fn open_studio_project(project_dir: &Path) -> CoreResult<StudioProjectInfo> {
    open_studio_project_with_dump(project_dir, None)
}

/// Validates and loads a kit project and checks the given dump folder against it.
pub fn open_studio_project_with_dump(
    project_dir: &Path,
    dump_dir: Option<&Path>,
) -> CoreResult<StudioProjectInfo> {
    let tree = validate_project_tree(project_dir)?;
    let proj = &tree.project;
    let manifest_path = if project_dir.join("mistel.toml").is_file() {
        project_dir.join("mistel.toml")
    } else {
        project_dir.join("kit.toml")
    };
    let has_display_config = tree.files.contains_key("display/screen.toml");
    let display_config_path = has_display_config.then(|| {
        project_dir
            .join("display/screen.toml")
            .display()
            .to_string()
    });
    let content_recipes: Vec<String> = tree
        .files
        .keys()
        .filter(|rel| rel.starts_with("content/") && rel.ends_with(".toml"))
        .map(|rel| project_dir.join(rel).display().to_string())
        .collect();

    Ok(StudioProjectInfo {
        project_dir: project_dir.display().to_string(),
        manifest_path: manifest_path.display().to_string(),
        source_format: proj.source_format.as_str().to_string(),
        id: proj.id.clone(),
        title_id: proj.title_id.clone(),
        name: proj.name.clone(),
        version: proj.version.clone(),
        engine: proj.game.engine.clone(),
        romfs_marker: proj.game.romfs_marker.clone(),
        builds: proj.builds.keys().cloned().collect(),
        has_display_config,
        display_config_path,
        seeds_dir: project_dir.join("seeds").display().to_string(),
        content_recipes,
        dump: check_dump_link(proj, dump_dir),
    })
}

fn read_checked_cert_bytes(path: &Path) -> CoreResult<Vec<u8>> {
    let meta = std::fs::metadata(path).map_err(|e| mistel_core::error::io_error(path, &e))?;
    if meta.len() > MAX_CERT_FILE {
        return Err(Error::Value(format!(
            "{} exceeds the {} byte maximum kit.cert size",
            path.display(),
            MAX_CERT_FILE
        )));
    }
    mistel_core::error::read(path)
}

/// Exports and signs a kit project archive using a Mistel signing key (plus any active handover key).
pub fn export_signed_project(
    target: &str,
    project_dir: &Path,
    output_path: &Path,
    dry_run: bool,
    keys: &Keys,
    key_id: &str,
    trust: Option<&TrustList>,
) -> CoreResult<UniversalExportReport> {
    export_signed_project_with_cert(
        target,
        project_dir,
        output_path,
        dry_run,
        keys,
        key_id,
        trust,
        None,
    )
}

/// Exports and signs a kit project archive with an optional inline `kit.cert` delegation certificate.
#[allow(clippy::too_many_arguments)]
pub fn export_signed_project_with_cert(
    target: &str,
    project_dir: &Path,
    output_path: &Path,
    dry_run: bool,
    keys: &Keys,
    key_id: &str,
    trust: Option<&TrustList>,
    cert_path: Option<&Path>,
) -> CoreResult<UniversalExportReport> {
    if !target.trim().eq_ignore_ascii_case("peanuts") {
        return Err(Error::Value(
            "signed Kit Studio export currently supports the Peanuts Native (.pnk) target".into(),
        ));
    }
    let clean_kid = key_id.trim();
    if clean_kid.is_empty() {
        return Err(Error::coded(
            "sign.no_key",
            "choose a signing key before exporting a signed .pnk",
        ));
    }
    let cert_bytes = cert_path.map(read_checked_cert_bytes).transpose()?;
    if let Some(ref cb) = cert_bytes {
        let info = inspect_kit_cert_bytes(cb, None, None, None);
        if !info.errors.is_empty() {
            return Err(Error::Value(format!(
                "invalid kit.cert: {}",
                info.errors.join("; ")
            )));
        }
        if let Some(ref cert_kid) = info.delegated_key_id {
            if !cert_kid.eq_ignore_ascii_case(clean_kid) {
                return Err(Error::Value(format!(
                    "kit.cert delegated_key_id ({cert_kid}) does not match selected signing key ({clean_kid})"
                )));
            }
        }
        if !info.scope_title_ids.is_empty() {
            let proj = load_project(project_dir)?;
            if !info
                .scope_title_ids
                .iter()
                .any(|scoped| scoped.eq_ignore_ascii_case(&proj.title_id))
            {
                return Err(Error::Value(format!(
                    "kit.cert does not authorize title_id {:?}",
                    proj.title_id
                )));
            }
        }
    }
    if dry_run {
        // A check never opens the private key: it builds and verifies the kit unsigned and says what signing adds.
        let mut report = export_project("peanuts", project_dir, output_path, true)?;
        let mut adds = vec![
            "kit.sig as the second entry, stored",
            "signers = [...] in kit.toml",
        ];
        let mut cert_preview = serde_json::Value::Null;
        if let Some(ref cb) = cert_bytes {
            adds.push("kit.cert as the third entry, stored");
            let info = inspect_kit_cert_bytes(cb, None, None, None);
            cert_preview = serde_json::to_value(&info).unwrap_or(serde_json::Value::Null);
        }
        report.details["signingPreview"] = serde_json::json!({
            "keyId": clean_kid,
            "adds": adds,
            "keychainOpened": false,
            "certificate": cert_preview,
        });
        return Ok(report);
    }
    let effective_output = if output_path.as_os_str().is_empty() {
        return Err(Error::Value(
            "outputPath is required when dryRun is false".into(),
        ));
    } else {
        output_path.to_path_buf()
    };

    let key_chain = keys.signing_keys(clean_kid).map_err(|e| match e {
        Error::Keychain(m) => Error::coded("sign.key_locked", m),
        other => other,
    })?;
    let raw_seeds: Zeroizing<Vec<[u8; 32]>> =
        Zeroizing::new(key_chain.into_iter().map(|(_, seed)| *seed).collect());
    PeanutsTarget::export_signed_with_cert(
        project_dir,
        &effective_output,
        dry_run,
        &raw_seeds,
        trust,
        cert_bytes.as_deref(),
    )
}

/// Resolves ADB using Mistel's managed platform-tools directory and optional user override path.
pub fn resolve_studio_adb_status(
    chosen: Option<&Path>,
    managed_dir: Option<&Path>,
) -> (Option<PathBuf>, StudioAdbStatus) {
    let chosen_clean = chosen.filter(|p| !p.as_os_str().is_empty());
    match crate::device::find_adb(chosen_clean, managed_dir) {
        Ok(path) => {
            let managed = crate::device::is_managed(&path, managed_dir);
            let status = StudioAdbStatus {
                found: true,
                path: Some(path.display().to_string()),
                managed,
                looked: Vec::new(),
            };
            (Some(path), status)
        }
        Err(looked) => (
            None,
            StudioAdbStatus {
                found: false,
                path: None,
                managed: false,
                looked,
            },
        ),
    }
}

fn lab_registry_with_adb(
    chosen: Option<&Path>,
    managed_dir: Option<&Path>,
) -> (StudioAdbStatus, LabRegistry) {
    let (adb_path, status) = resolve_studio_adb_status(chosen, managed_dir);
    (status, LabRegistry::with_adb_path(adb_path))
}

pub fn discover_lab_with_adb(
    chosen: Option<&Path>,
    managed_dir: Option<&Path>,
) -> StudioLabDiscoveryReport {
    let (adb, reg) = lab_registry_with_adb(chosen, managed_dir);
    let report = reg.discover();
    StudioLabDiscoveryReport {
        adb,
        targets: report.targets,
        diagnostics: report.diagnostics,
    }
}

pub fn validate_lab_target_with_adb(
    chosen: Option<&Path>,
    managed_dir: Option<&Path>,
    target_id: &str,
) -> CoreResult<TargetValidation> {
    let (_adb, reg) = lab_registry_with_adb(chosen, managed_dir);
    reg.validate_push_target(target_id.trim())
}

pub fn push_lab_artifact_with_adb(
    chosen: Option<&Path>,
    managed_dir: Option<&Path>,
    target_id: &str,
    artifact_path: &Path,
    dry_run: bool,
) -> CoreResult<LabPushReport> {
    let (_adb, reg) = lab_registry_with_adb(chosen, managed_dir);
    reg.push_artifact(target_id.trim(), artifact_path, dry_run)
}

pub fn pull_lab_seeds_with_adb(
    chosen: Option<&Path>,
    managed_dir: Option<&Path>,
    target_id: &str,
    title_id: &str,
    out_dir: &Path,
    dry_run: bool,
) -> CoreResult<LabPullReport> {
    let (_adb, reg) = lab_registry_with_adb(chosen, managed_dir);
    reg.pull_seeds(target_id.trim(), title_id.trim(), out_dir, dry_run)
}

pub fn run_lab_smoke_with_adb(
    chosen: Option<&Path>,
    managed_dir: Option<&Path>,
    target_id: &str,
    opts: &SmokeOptions,
) -> CoreResult<SmokeReport> {
    let (_adb, reg) = lab_registry_with_adb(chosen, managed_dir);
    reg.run_smoke(target_id.trim(), opts)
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
    verify_artifact_with_config_and_options(
        path,
        dump,
        trust_path,
        app_config_dir,
        None,
        None,
        None,
    )
}

pub fn verify_artifact_with_config_and_options(
    path: &Path,
    dump: Option<&Path>,
    trust_path: Option<&Path>,
    app_config_dir: Option<&Path>,
    root_key: Option<&str>,
    revoked_path: Option<&Path>,
    at_date: Option<&str>,
) -> CoreResult<UniversalVerifyReport> {
    let trust_list = resolve_trust_list(trust_path, app_config_dir)?;
    let root_keys = root_key
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(parse_root_keys_map)
        .transpose()?;
    let revoked_ids = revoked_path
        .map(|p| parse_revoked_input(p, root_keys.as_ref()))
        .transpose()?;
    let clean_date = at_date.map(str::trim).filter(|s| !s.is_empty());

    if root_keys.is_none() && revoked_ids.is_none() && clean_date.is_none() {
        return TargetRegistry::with_defaults().verify_artifact(path, dump, trust_list.as_ref());
    }
    let opts = VerifyOptions {
        dump_dir: dump,
        trust: trust_list.as_ref(),
        root_keys: root_keys.as_ref(),
        revoked_ids: revoked_ids.as_ref(),
        at_date: clean_date,
    };
    verify_artifact_with_options(path, &opts)
}

pub fn inspect_cert_with_options(
    cert_path: &Path,
    root_key: Option<&str>,
    revoked_path: Option<&Path>,
    at_date: Option<&str>,
) -> CoreResult<CertificateInfo> {
    let root_keys = root_key
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(parse_root_keys_map)
        .transpose()?;
    let revoked_ids = revoked_path
        .map(|p| parse_revoked_input(p, root_keys.as_ref()))
        .transpose()?;
    let clean_date = at_date.map(str::trim).filter(|s| !s.is_empty());
    inspect_kit_cert_file(
        cert_path,
        root_keys.as_ref(),
        revoked_ids.as_ref(),
        clean_date,
    )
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
    root_key: Option<String>,
    revoked: Option<PathBuf>,
    at_date: Option<String>,
) -> CoreResult<UniversalVerifyReport> {
    let dir = config_dir(&app).ok();
    let dump = clean_opt_path(dump);
    let trust = clean_opt_path(trust);
    let root_key = clean_opt_str(root_key);
    let revoked = clean_opt_path(revoked);
    let at_date = clean_opt_str(at_date);
    blocking_core(move || {
        verify_artifact_with_config_and_options(
            &path,
            dump.as_deref(),
            trust.as_deref(),
            dir.as_deref(),
            root_key.as_deref(),
            revoked.as_deref(),
            at_date.as_deref(),
        )
    })
    .await
}

#[tauri::command]
pub async fn studio_inspect_cert(
    cert_path: PathBuf,
    root_key: Option<String>,
    revoked: Option<PathBuf>,
    at_date: Option<String>,
) -> CoreResult<CertificateInfo> {
    let root_key = clean_opt_str(root_key);
    let revoked = clean_opt_path(revoked);
    let at_date = clean_opt_str(at_date);
    blocking_core(move || {
        inspect_cert_with_options(
            &cert_path,
            root_key.as_deref(),
            revoked.as_deref(),
            at_date.as_deref(),
        )
    })
    .await
}

#[tauri::command]
pub async fn studio_compile_profile(
    project_dir: PathBuf,
    output_path: Option<PathBuf>,
) -> CoreResult<CompileProfileReport> {
    let output_path = clean_opt_path(output_path);
    blocking_core(move || compile_runtime_profile(&project_dir, output_path.as_deref())).await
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
pub async fn studio_export_signed(
    app: AppHandle,
    target: String,
    project_dir: PathBuf,
    output_path: PathBuf,
    key_id: String,
    dry_run: bool,
    cert_path: Option<PathBuf>,
) -> CoreResult<UniversalExportReport> {
    let dir = config_dir(&app)?;
    let cert_path = clean_opt_path(cert_path);
    blocking_core(move || {
        let keys = settings::app_keys(&dir);
        let trust = everyone(&keys, &TrustFile::new(&dir)).ok();
        export_signed_project_with_cert(
            &target,
            &project_dir,
            &output_path,
            dry_run,
            &keys,
            &key_id,
            trust.as_ref(),
            cert_path.as_deref(),
        )
    })
    .await
}

#[tauri::command]
pub async fn studio_project_open(
    app: AppHandle,
    project_dir: PathBuf,
) -> CoreResult<StudioProjectInfo> {
    let dir = config_dir(&app)?;
    blocking_core(move || open_project_with_links(&project_dir, &dir)).await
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

#[tauri::command]
pub async fn studio_dump_inspect(dump_dir: PathBuf) -> CoreResult<DumpReport> {
    blocking_core(move || inspect_dump_dir(&dump_dir)).await
}

#[tauri::command]
pub async fn studio_init_project(
    app: AppHandle,
    dump_dir: PathBuf,
    project_dir: PathBuf,
    name: Option<String>,
    targets: Option<Vec<String>>,
    version: Option<String>,
    force: bool,
) -> CoreResult<ProjectInitReport> {
    let targets = targets.unwrap_or_default();
    let dir = config_dir(&app)?;
    blocking_core(move || {
        let report =
            init_project_from_dump(&dump_dir, &project_dir, name, targets, version, force)?;
        // The new project remembers its dump on this computer, outside the project.
        let id = load_project(&report.project_dir)?.id;
        write_dump_link(&dir, &id, Some(&dump_dir))?;
        Ok(report)
    })
    .await
}

#[tauri::command]
pub async fn studio_adb_status(
    app: AppHandle,
    adb: Option<PathBuf>,
) -> CoreResult<StudioAdbStatus> {
    let mdir = crate::managed_dir(&app);
    let adb = clean_opt_path(adb);
    blocking_core(move || Ok(resolve_studio_adb_status(adb.as_deref(), mdir.as_deref()).1)).await
}

#[tauri::command]
pub async fn studio_lab_discover(
    app: AppHandle,
    adb: Option<PathBuf>,
) -> CoreResult<StudioLabDiscoveryReport> {
    let mdir = crate::managed_dir(&app);
    let adb = clean_opt_path(adb);
    blocking_core(move || Ok(discover_lab_with_adb(adb.as_deref(), mdir.as_deref()))).await
}

#[tauri::command]
pub async fn studio_lab_validate_target(
    app: AppHandle,
    adb: Option<PathBuf>,
    target_id: String,
) -> CoreResult<TargetValidation> {
    let mdir = crate::managed_dir(&app);
    let adb = clean_opt_path(adb);
    blocking_core(move || validate_lab_target_with_adb(adb.as_deref(), mdir.as_deref(), &target_id))
        .await
}

#[tauri::command]
pub async fn studio_lab_push(
    app: AppHandle,
    adb: Option<PathBuf>,
    target_id: String,
    artifact_path: PathBuf,
    dry_run: bool,
) -> CoreResult<LabPushReport> {
    let mdir = crate::managed_dir(&app);
    let adb = clean_opt_path(adb);
    blocking_core(move || {
        push_lab_artifact_with_adb(
            adb.as_deref(),
            mdir.as_deref(),
            &target_id,
            &artifact_path,
            dry_run,
        )
    })
    .await
}

#[tauri::command]
pub async fn studio_lab_pull_seeds(
    app: AppHandle,
    adb: Option<PathBuf>,
    target_id: String,
    title_id: String,
    out_dir: PathBuf,
    dry_run: bool,
) -> CoreResult<LabPullReport> {
    let mdir = crate::managed_dir(&app);
    let adb = clean_opt_path(adb);
    blocking_core(move || {
        pull_lab_seeds_with_adb(
            adb.as_deref(),
            mdir.as_deref(),
            &target_id,
            &title_id,
            &out_dir,
            dry_run,
        )
    })
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn studio_lab_smoke(
    app: AppHandle,
    adb: Option<PathBuf>,
    target_id: String,
    title_id: String,
    aspects: Vec<String>,
    seconds: Option<u32>,
    out_dir: Option<PathBuf>,
    dry_run: bool,
) -> CoreResult<SmokeReport> {
    let mdir = crate::managed_dir(&app);
    let adb = clean_opt_path(adb);
    // A live run without a chosen folder keeps its screenshots in its own folder, so runs stay comparable.
    let out_dir = match clean_opt_path(out_dir) {
        Some(d) => Some(d),
        None if !dry_run => Some(smoke_run_dir(&crate::data_dir(&app)?, &title_id)),
        None => None,
    };
    let opts = SmokeOptions {
        title_id,
        aspects,
        seconds: seconds.unwrap_or(0),
        out_dir,
        dry_run,
    };
    blocking_core(move || {
        run_lab_smoke_with_adb(adb.as_deref(), mdir.as_deref(), &target_id, &opts)
    })
    .await
}

/// A new folder for one smoke run: `<data>/smoke/<TITLE>/run-<unix seconds>`.
pub fn smoke_run_dir(data_dir: &Path, title_id: &str) -> PathBuf {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let title: String = title_id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_uppercase();
    data_dir
        .join("smoke")
        .join(title)
        .join(format!("run-{secs}"))
}

#[tauri::command]
pub async fn studio_dump_link_set(
    app: AppHandle,
    project_dir: PathBuf,
    dump_dir: PathBuf,
) -> CoreResult<StudioProjectInfo> {
    let dir = config_dir(&app)?;
    blocking_core(move || link_project_dump(&project_dir, &dump_dir, &dir)).await
}

#[tauri::command]
pub async fn studio_dump_link_clear(
    app: AppHandle,
    project_dir: PathBuf,
) -> CoreResult<StudioProjectInfo> {
    let dir = config_dir(&app)?;
    blocking_core(move || {
        let id = load_project(&project_dir)?.id;
        write_dump_link(&dir, &id, None)?;
        open_studio_project_with_dump(&project_dir, None)
    })
    .await
}

#[tauri::command]
pub async fn studio_read_image(path: PathBuf) -> CoreResult<String> {
    blocking_core(move || read_image_data_url(&path)).await
}

#[tauri::command]
pub async fn studio_compat_add_report(
    project_dir: PathBuf,
    report: DeviceReportDraft,
) -> CoreResult<String> {
    blocking_core(move || append_device_report(&project_dir, &report)).await
}

#[tauri::command]
pub async fn studio_runtime_load(project_dir: PathBuf) -> CoreResult<RuntimeConfigDoc> {
    blocking_core(move || load_runtime_profile(&project_dir)).await
}

#[tauri::command]
pub async fn studio_runtime_save(
    project_dir: PathBuf,
    config: RuntimeConfigDoc,
) -> CoreResult<RuntimeSaveReport> {
    blocking_core(move || save_runtime_profile(&project_dir, &config)).await
}

#[tauri::command]
pub async fn studio_patches_check(
    project_dir: PathBuf,
    dump_dir: Option<PathBuf>,
) -> CoreResult<PatchesCheckReport> {
    blocking_core(move || load_and_check_patches(&project_dir, dump_dir.as_deref())).await
}

#[tauri::command]
pub async fn studio_patches_save(
    project_dir: PathBuf,
    toml_text: String,
    dump_dir: Option<PathBuf>,
) -> CoreResult<PatchesCheckReport> {
    blocking_core(move || save_patches_toml(&project_dir, &toml_text, dump_dir.as_deref())).await
}

#[tauri::command]
pub async fn studio_recomp_env_get(app: AppHandle) -> CoreResult<RecompEnvConfig> {
    let dir = config_dir(&app)?;
    blocking_core(move || load_recomp_env(&dir)).await
}

#[tauri::command]
pub async fn studio_recomp_env_set(
    app: AppHandle,
    env: RecompEnvConfig,
) -> CoreResult<RecompEnvConfig> {
    let dir = config_dir(&app)?;
    blocking_core(move || save_recomp_env(&dir, &env)).await
}

#[tauri::command]
pub async fn studio_recomp_engines(app: AppHandle) -> CoreResult<Vec<EngineDescriptor>> {
    let cfg_dir = config_dir(&app)?;
    let eng_dir = engines_dir(&app)?;
    blocking_core(move || Ok(list_engines(&load_recomp_env(&cfg_dir)?, &eng_dir))).await
}

#[tauri::command]
pub async fn studio_recomp_connect_engine(
    app: AppHandle,
    opts: ConnectEngineOptions,
) -> CoreResult<ConnectEngineReport> {
    let cfg_dir = config_dir(&app)?;
    let eng_dir = engines_dir(&app)?;
    blocking_core(move || recomp_connect_engine(&cfg_dir, &eng_dir, &opts, &SystemRecompRunner))
        .await
}

#[tauri::command]
pub async fn studio_toolchain_status(app: AppHandle) -> Result<toolchain::ToolchainStatus, String> {
    let cfg_dir = config_dir(&app).map_err(|e| e.to_string())?;
    let dat_dir = data_dir(&app).map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || toolchain::inspect_status(&cfg_dir, &dat_dir))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn studio_toolchain_install(
    app: AppHandle,
    control: tauri::State<'_, std::sync::Arc<toolchain::ToolchainInstallControl>>,
    engine_id: Option<String>,
) -> Result<toolchain::ToolchainInstallResult, String> {
    use tauri::Emitter;
    let (_guard, cancel) = control.begin()?;
    let cfg_dir = config_dir(&app).map_err(|e| e.to_string())?;
    let dat_dir = data_dir(&app).map_err(|e| e.to_string())?;
    let emit_app = app.clone();
    let cb: std::sync::Arc<dyn Fn(toolchain::ToolchainProgress) + Send + Sync> =
        std::sync::Arc::new(move |progress| {
            let _ = emit_app.emit("toolchain-progress", progress);
        });
    toolchain::install_toolchain(cfg_dir, dat_dir, engine_id, cancel, cb).await
}

#[tauri::command]
pub fn studio_toolchain_cancel(
    control: tauri::State<'_, std::sync::Arc<toolchain::ToolchainInstallControl>>,
) -> bool {
    control.request_cancel()
}

#[tauri::command]
pub async fn studio_recomp_doctor(app: AppHandle) -> CoreResult<RecompDoctorReport> {
    let dir = config_dir(&app)?;
    blocking_core(move || Ok(recomp_doctor(&load_recomp_env(&dir)?))).await
}

#[tauri::command]
pub async fn studio_recomp_build_importer(
    app: AppHandle,
    opts: RecompBuildImporterOptions,
) -> CoreResult<RecompBuildImporterReport> {
    let dir = config_dir(&app)?;
    blocking_core(move || {
        recomp_build_importer(&load_recomp_env(&dir)?, &opts, &SystemRecompRunner)
    })
    .await
}

#[tauri::command]
pub async fn studio_recomp_probe(
    app: AppHandle,
    inputs: Vec<PathBuf>,
) -> CoreResult<RecompProbeReport> {
    let dir = config_dir(&app)?;
    blocking_core(move || recomp_probe(&load_recomp_env(&dir)?, &inputs, &SystemRecompRunner)).await
}

#[tauri::command]
pub async fn studio_recomp_ingest(
    app: AppHandle,
    opts: RecompIngestOptions,
) -> CoreResult<RecompIngestReport> {
    let dir = config_dir(&app)?;
    blocking_core(move || recomp_ingest(&load_recomp_env(&dir)?, &opts, &SystemRecompRunner)).await
}

#[tauri::command]
pub async fn studio_recomp_survey(
    app: AppHandle,
    opts: RecompSurveyOptions,
) -> CoreResult<RecompSurveyReport> {
    let dir = config_dir(&app)?;
    blocking_core(move || recomp_survey(&load_recomp_env(&dir)?, &opts, &SystemRecompRunner)).await
}

#[tauri::command]
pub async fn studio_recomp_pack(
    app: AppHandle,
    opts: RecompPackOptions,
) -> CoreResult<RecompPackReport> {
    let dir = config_dir(&app)?;
    blocking_core(move || recomp_pack(&load_recomp_env(&dir)?, &opts, &SystemRecompRunner)).await
}

#[tauri::command]
pub async fn studio_recomp_port_update(
    app: AppHandle,
    opts: RecompPortUpdateOptions,
) -> CoreResult<RecompPortUpdateReport> {
    let dir = config_dir(&app)?;
    blocking_core(move || recomp_port_update(&load_recomp_env(&dir)?, &opts, &SystemRecompRunner))
        .await
}

#[tauri::command]
pub async fn studio_recomp_diagnose(
    app: AppHandle,
    opts: RecompDiagnoseOptions,
) -> CoreResult<RecompDiagnoseReport> {
    let dir = config_dir(&app)?;
    blocking_core(move || recomp_diagnose(&load_recomp_env(&dir)?, &opts, &SystemRecompRunner))
        .await
}

#[tauri::command]
pub async fn studio_recomp_next(
    app: AppHandle,
    project_dir: Option<PathBuf>,
    work_dir: Option<PathBuf>,
) -> CoreResult<RecompGuideReport> {
    let dir = config_dir(&app)?;
    blocking_core(move || {
        Ok(recomp_next(
            &load_recomp_env(&dir)?,
            project_dir.as_deref(),
            work_dir.as_deref(),
        ))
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

    #[test]
    fn inspect_dump_and_init_project_roundtrip() {
        let root = temp_dir("init-roundtrip");
        let dump_dir = root.join("dump").join("0100000000ABC000");
        let mut nso = vec![0u8; 0x120];
        nso[0..4].copy_from_slice(b"NSO0");
        nso[0x10..0x14].copy_from_slice(&0x100u32.to_le_bytes());
        nso[0x18..0x1C].copy_from_slice(&0x10u32.to_le_bytes());
        nso[0x20..0x24].copy_from_slice(&0x110u32.to_le_bytes());
        nso[0x24..0x28].copy_from_slice(&0x1000u32.to_le_bytes());
        nso[0x28..0x2C].copy_from_slice(&0x10u32.to_le_bytes());
        nso[0x30..0x34].copy_from_slice(&0x120u32.to_le_bytes());
        nso[0x34..0x38].copy_from_slice(&0x2000u32.to_le_bytes());
        nso[0x40..0x50].copy_from_slice(&[
            0xA1, 0xB2, 0xC3, 0xD4, 0xE5, 0xF6, 0x07, 0x18, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE,
            0xFF, 0x00,
        ]);
        write_file(&dump_dir.join("exefs/main"), &nso);
        write_file(
            &dump_dir.join("romfs/Example/Content/Paks/Demo-Switch.pak"),
            b"SYNTHETIC",
        );

        let inspected = inspect_dump_dir(&dump_dir).unwrap();
        assert_eq!(inspected.title_id.as_deref(), Some("0100000000ABC000"));
        assert_eq!(
            inspected.main_build_id_16.as_deref(),
            Some("A1B2C3D4E5F6071899AABBCCDDEEFF00")
        );

        let project_dir = root.join("proj");
        let init = init_project_from_dump(
            &dump_dir,
            &project_dir,
            Some("Studio Smoke Demo".to_string()),
            vec!["peanuts".to_string(), "mnmf".to_string()],
            Some("1.0.2".to_string()),
            false,
        )
        .unwrap();
        assert!(init.ok);
        assert_eq!(init.title_id, "0100000000ABC000");
        assert_eq!(init.builds, vec!["1.0.2".to_string()]);
        assert!(project_dir.join("mistel.toml").is_file());

        let out_pnk = root.join("demo.pnk");
        let exp = export_project("peanuts", &project_dir, &out_pnk, false).unwrap();
        assert!(exp.ok && exp.written);

        // The dump link lives in the config folder, never in the project, and is checked on open.
        let config = root.join("config");
        assert_eq!(
            open_project_with_links(&project_dir, &config)
                .unwrap()
                .dump
                .state,
            DumpLinkState::Unlinked
        );
        let linked = link_project_dump(&project_dir, &dump_dir, &config).unwrap();
        assert_eq!(linked.dump.state, DumpLinkState::Linked);
        assert_eq!(linked.dump.matched_version.as_deref(), Some("1.0.2"));
        let manifest = std::fs::read_to_string(project_dir.join("mistel.toml")).unwrap();
        assert!(!manifest.contains(&root.display().to_string()));
        assert!(!manifest.contains("dump_dir") && !manifest.contains("[dump"));
        let reopened = open_project_with_links(&project_dir, &config).unwrap();
        assert_eq!(reopened.dump.state, DumpLinkState::Linked);

        // The dump moves: the project still opens and says so.
        let moved = root.join("moved").join("0100000000ABC000");
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::rename(&dump_dir, &moved).unwrap();
        let gone = open_project_with_links(&project_dir, &config).unwrap();
        assert_eq!(gone.dump.state, DumpLinkState::Missing);
        assert_eq!(gone.dump.problem.as_ref().unwrap().code, "dump.missing");

        // A folder without exefs/ or romfs/ is refused with its code and nothing is stored.
        let empty = root.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let err = link_project_dump(&project_dir, &empty, &config).unwrap_err();
        assert_eq!(err.code(), Some("dump.no_exefs"));
        assert_eq!(
            open_project_with_links(&project_dir, &config)
                .unwrap()
                .dump
                .state,
            DumpLinkState::Missing
        );
        let relinked = link_project_dump(&project_dir, &moved, &config).unwrap();
        assert_eq!(relinked.dump.state, DumpLinkState::Linked);

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn signing_check_never_opens_the_key_and_images_read_as_data_urls() {
        let root = temp_dir("sign-check");
        let project = root.join("proj");
        create_universal_project(&project);
        // An empty in-memory keychain: a real signing attempt fails, a check must not even ask.
        let keys = Keys::new(
            &root.join("keys"),
            Box::new(mistel_core::keystore::MemoryStore::default()),
        );
        let check = export_signed_project(
            "peanuts",
            &project,
            Path::new(""),
            true,
            &keys,
            "0011223344556677",
            None,
        )
        .unwrap();
        assert!(!check.signed && !check.written);
        assert_eq!(
            check.details["signingPreview"]["keychainOpened"],
            serde_json::json!(false)
        );
        let none =
            export_signed_project("peanuts", &project, Path::new(""), true, &keys, " ", None)
                .unwrap_err();
        assert_eq!(none.code(), Some("sign.no_key"));

        let png = root.join("shot.png");
        write_file(&png, b"\x89PNG\r\n\x1a\nsynthetic");
        assert!(read_image_data_url(&png)
            .unwrap()
            .starts_with("data:image/png;base64,"));
        assert!(read_image_data_url(&root.join("notes.txt")).is_err());

        let run = smoke_run_dir(Path::new("data"), "0100000000abc000");
        assert!(run.starts_with(Path::new("data").join("smoke").join("0100000000ABC000")));

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn studio_project_open_loads_shared_context_and_signed_export_verifies_creator() {
        let root = temp_dir("open-and-sign");
        let project = root.join("proj");
        create_universal_project(&project);

        let info = open_studio_project(&project).unwrap();
        assert_eq!(info.title_id, "0100000000ABC000");
        assert_eq!(info.builds, vec!["1.0.0".to_string()]);
        assert!(info.has_display_config);
        assert_eq!(info.content_recipes.len(), 1);

        let key_dir = root.join("keys");
        let keys = Keys::new(
            &key_dir,
            Box::new(mistel_core::keystore::MemoryStore::default()),
        );
        let key_info = keys.create("Studio Tester").unwrap();
        let trust = everyone(&keys, &TrustFile::new(&key_dir)).unwrap();

        let signed_out = root.join("signed.pnk");
        let exp = export_signed_project(
            "peanuts",
            &project,
            &signed_out,
            false,
            &keys,
            &key_info.key_id,
            Some(&trust),
        )
        .unwrap();
        assert!(exp.ok && exp.written && exp.signed);
        assert_eq!(exp.verify_report.trust_tier, "trusted_creator");
        assert_eq!(
            exp.verify_report.details["signature"]["status"],
            serde_json::json!("verified")
        );

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn studio_adb_resolution_prefers_managed_and_reports_looked() {
        let root = temp_dir("adb-status");
        let managed = root.join("platform-tools");
        let exe = managed.join(crate::device::install::adb_exe_name(std::env::consts::OS));
        write_file(&exe, b"synthetic-adb");

        let (resolved, status) = resolve_studio_adb_status(None, Some(&managed));
        assert!(status.found);
        assert!(status.managed);
        assert_eq!(resolved.as_deref(), Some(exe.as_path()));
        assert_eq!(status.path.as_deref(), Some(exe.to_string_lossy().as_ref()));

        // Missing managed & explicit missing override falls back or reports looked paths cleanly.
        let explicit = root.join("does-not-exist/adb");
        let (_r2, status_missing) =
            resolve_studio_adb_status(Some(&explicit), Some(&root.join("empty-managed")));
        if !status_missing.found {
            assert!(!status_missing.looked.is_empty());
        }

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn studio_lab_validation_refuses_release_package() {
        let err1 = validate_lab_target_with_adb(
            None,
            None,
            "android-adb:SERIAL123:dev.nxnative.android.peanuts",
        )
        .unwrap_err();
        let msg1 = err1.to_string().to_lowercase();
        assert!(msg1.contains("dev.nxnative.android.peanuts"));
        assert!(msg1.contains("release build"));

        let err2 =
            validate_lab_target_with_adb(None, None, "dev.nxnative.android.peanuts").unwrap_err();
        let msg2 = err2.to_string().to_lowercase();
        assert!(msg2.contains("dev.nxnative.android.peanuts"));
        assert!(msg2.contains("release build"));

        // Non-release test build is NOT blocked by the release guard; without a connected serial it
        // reports unavailability rather than a release refusal.
        if let Err(err3) = validate_lab_target_with_adb(
            None,
            None,
            "android-adb:SERIAL123:dev.nxnative.android.test.peanuts",
        ) {
            let msg3 = err3.to_string().to_lowercase();
            assert!(
                !msg3.contains("release build"),
                "unexpected release block: {msg3}"
            );
        }
    }

    #[test]
    fn studio_cert_delegation_verify_and_compile_profile_work_end_to_end() {
        let root = temp_dir("cert-and-compile");
        let project = root.join("proj");
        create_universal_project(&project);

        // Save runtime.toml and compile profile.bin preview + file output.
        let rt_doc = RuntimeConfigDoc {
            present: true,
            engine_family: "ue4".to_string(),
            engine_preset: Some("ue4_v1".to_string()),
            mem_mode: Some("standard".to_string()),
            spin_budget_us: Some(30),
            engine_baseline: Some(12),
            ..RuntimeConfigDoc::default()
        };
        save_runtime_profile(&project, &rt_doc).unwrap();
        let bin_path = root.join("profile.bin");
        let compiled = compile_runtime_profile(&project, Some(&bin_path)).unwrap();
        assert!(compiled.ok && compiled.written);
        assert_eq!(compiled.format_version, 1);
        assert!(bin_path.is_file());

        // Create delegated key + cert signed by offline root key.
        let key_dir = root.join("keys");
        let keys = Keys::new(
            &key_dir,
            Box::new(mistel_core::keystore::MemoryStore::default()),
        );
        let key_info = keys.create("Studio Delegate").unwrap();
        let pub_text = keys.export_public(&key_info.key_id).unwrap();
        let pub_path = root.join("delegate.pub");
        write_file(&pub_path, pub_text.as_bytes());
        let delegate_pk =
            mistel_core::kit_cert::parse_pubkey_input(pub_path.to_str().unwrap()).unwrap();

        let root_seed = [0x77u8; 32];
        let root_pk = mncf::signature::public_key(&root_seed);
        let root_pk_hex: String = root_pk.iter().map(|b| format!("{b:02x}")).collect();
        let cert_bytes = mistel_core::kit_cert::issue_kit_cert(
            &root_seed,
            delegate_pk,
            mistel_core::kit_cert::DelegationRole::OfficialCatalog,
            vec!["0100000000ABC000".to_string()],
            Some("2026-01-01"),
            Some("2026-12-31"),
        )
        .unwrap();
        let cert_path = root.join("kit.cert");
        write_file(&cert_path, &cert_bytes);

        let inspected =
            inspect_cert_with_options(&cert_path, Some(&root_pk_hex), None, Some("2026-06-15"))
                .unwrap();
        assert_eq!(inspected.root_trusted, Some(true));
        assert_eq!(inspected.date_valid, Some(true));

        // Dry-run signed export with cert_path updates signingPreview without opening keychain.
        let dry = export_signed_project_with_cert(
            "peanuts",
            &project,
            Path::new(""),
            true,
            &keys,
            &key_info.key_id,
            None,
            Some(&cert_path),
        )
        .unwrap();
        assert!(!dry.written && !dry.signed);
        assert_eq!(dry.details["signingPreview"]["keychainOpened"], false);
        assert_eq!(
            dry.details["signingPreview"]["certificate"]["delegatedKeyId"],
            key_info.key_id
        );

        // Real signed export with cert_path and root-key verification.
        let out_pnk = root.join("delegated.pnk");
        let exp = export_signed_project_with_cert(
            "peanuts",
            &project,
            &out_pnk,
            false,
            &keys,
            &key_info.key_id,
            None,
            Some(&cert_path),
        )
        .unwrap();
        assert!(exp.ok && exp.written && exp.signed);

        let verified = verify_artifact_with_config_and_options(
            &out_pnk,
            None,
            None,
            None,
            Some(&root_pk_hex),
            None,
            Some("2026-06-15"),
        )
        .unwrap();
        assert!(verified.ok, "errors: {:?}", verified.errors);
        assert_eq!(verified.trust_tier, "official");
        assert_eq!(
            verified.details["signature"]["delegationRole"],
            "official_catalog"
        );

        std::fs::remove_dir_all(&root).unwrap();
    }
}
