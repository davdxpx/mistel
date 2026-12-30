//! Read-only `.pnk` v1 (Peanuts Native Kit) archive verifier and granular update differ.
//!
//! Delegates container parsing, manifest validation, capability enforcement, `patch-ops/1`,
//! `compat.toml`, canonical per-module SHA-256 verification, 3-tier trust evaluation,
//! multi-version build resolution, and granular update impact calculation to the GPL-3.0-only
//! `pnk-crates` (`pnk`) crate, while adding Mistel's zero-game-data guardrail and local dump comparison.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use mncf::base64;
use mncf::signature::TrustList;
use pnk::container::{module_for_path, MAX_PATH_BYTES};
use pnk::extra::{parse_anchors_with_capabilities, parse_content_recipe, parse_screen_config};
use pnk::{
    canonical_module_digest, evaluate_capabilities, is_valid_entry_path, open_container, parse_compat_report,
    parse_kit_manifest, parse_patches_with_capabilities, parse_runtime_config, resolve_build_in,
    verify_kit_signature_with_cert, BuildMatchKind, BuildStatus, Capabilities, CapabilityDecision, CapabilityGate,
    ChangeKind, CompatConfidence, CompatStatus, GameEngine, ShaderResolutionMode, TrustPolicy, TrustTier, TypedPatchOp,
};
use serde::{Deserialize, Serialize};

use crate::dump::inspect_dump;
use crate::error::{io_error, read, Error, Result};
use crate::kit_cert::{inspect_kit_cert_bytes, CertificateInfo};
use crate::trust::{parse_keys, read_key_file};

/// Maximum compressed `.pnk` archive size (64 MiB).
pub const MAX_PNK_ARCHIVE_BYTES: u64 = pnk::MAX_ARCHIVE_BYTES as u64;
/// Maximum total unpacked bytes across all `.pnk` entries (256 MiB).
pub const MAX_PNK_UNPACKED_BYTES: usize = pnk::MAX_UNPACKED_BYTES;
/// Maximum size of a single manifest or TSV file (16 MiB).
pub const MAX_PNK_MANIFEST_BYTES: usize = pnk::MAX_MANIFEST_BYTES;
/// Maximum ZIP entry count in a `.pnk` archive.
pub const MAX_PNK_ENTRIES: usize = pnk::MAX_ENTRIES;
/// Maximum ZIP entry path byte length.
pub const MAX_PNK_PATH_BYTES: usize = MAX_PATH_BYTES;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerReport {
    pub archive_bytes: usize,
    pub entry_count: usize,
    pub total_unpacked_bytes: usize,
    pub kit_toml_offset_zero: bool,
    pub kit_toml_stored: bool,
    pub has_signature: bool,
    pub signature_stored: bool,
    pub has_compat: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KitIdentity {
    pub format: Option<String>,
    pub id: Option<String>,
    pub title_id: Option<String>,
    pub name: Option<String>,
    pub version: Option<String>,
    pub released: Option<String>,
    pub authors: Vec<String>,
    pub license: Option<String>,
    pub source: Option<String>,
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AbiHoldInfo {
    pub gate: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AbiInfo {
    pub present: bool,
    pub core_api: Option<i64>,
    pub min_app: Option<String>,
    pub profile_schema: Option<i64>,
    pub shader_chain: Option<i64>,
    pub engine_baseline: Option<u32>,
    pub engine_holds: Vec<AbiHoldInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameInfo {
    pub present: bool,
    pub program_id: Option<String>,
    pub engine: Option<String>,
    pub category: Option<String>,
    pub romfs_marker: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildEntry {
    pub version: String,
    pub main: Option<String>,
    pub sdk: Option<String>,
    pub status: Option<String>,
    pub shaders: Option<String>,
    pub seeds: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleCheck {
    pub name: String,
    pub declared_sha256: Option<String>,
    pub computed_sha256: Option<String>,
    pub impact: Option<String>,
    pub file_count: usize,
    /// `ok`, `mismatch`, `missing`, or `undeclared`.
    pub status: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignatureCheck {
    pub present: bool,
    pub second_entry: bool,
    pub stored_uncompressed: bool,
    /// `unsigned`, `verified`, `unknown-key`, `invalid`, or `revoked`.
    pub status: String,
    pub signers: Vec<String>,
    pub key_ids: Vec<String>,
    #[serde(default)]
    pub delegated_by_root: Option<String>,
    #[serde(default)]
    pub delegation_role: Option<String>,
    #[serde(default)]
    pub certificate: Option<CertificateInfo>,
}

/// Optional inputs controlling `.pnk` verification (dump match, creator trust list, root keys, revocations, date).
#[derive(Debug, Clone, Default)]
pub struct VerifyOptions<'a> {
    pub dump_dir: Option<&'a Path>,
    pub trust: Option<&'a TrustList>,
    pub root_keys: Option<&'a HashMap<String, [u8; 32]>>,
    pub revoked_ids: Option<&'a HashSet<String>>,
    pub at_date: Option<&'a str>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompatSummary {
    pub present: bool,
    pub format: Option<String>,
    pub status: Option<String>,
    pub confidence: Option<String>,
    pub tested_versions: Vec<String>,
    pub recommended_version: Option<String>,
    pub summary: Option<String>,
    pub features: BTreeMap<String, String>,
    pub device_report_count: usize,
    pub known_issue_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_c_avg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_c_peak: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_w_avg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_frame_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_frame_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_peak_mb: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_drift_mb_per_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_passes_avg: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchSummary {
    pub present: bool,
    pub typed_op_count: usize,
    pub raw_cut_count: usize,
    pub op_kinds: BTreeMap<String, usize>,
    pub anchor_count: usize,
    pub content_recipe_count: usize,
    pub content_patch_count: usize,
    pub has_screen_config: bool,
    pub has_runtime_config: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_engine_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_arch: Option<u8>,
    #[serde(default)]
    pub driver_override_backends: Vec<String>,
    #[serde(default)]
    pub legacy_env_count: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DumpMatchReport {
    pub dump_path: String,
    pub dump_title_id: Option<String>,
    pub title_id_matches: Option<bool>,
    pub dump_main_build_id: Option<String>,
    pub matched_build_version: Option<String>,
    pub romfs_marker_found: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch_check: Option<crate::profile_edit::PatchesCheckReport>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildResolutionReport {
    pub version: Option<String>,
    pub build_id: String,
    pub status: String,
    /// `exact`, `prefix`, or `unlisted_fallback`.
    pub match_kind: String,
    pub shader_mode: String,
    pub shader_files: Vec<String>,
    pub seeds_index: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShaderArtifactsSummary {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shader_edits: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shader_edits_optional: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shader_first: Vec<String>,
}

/// Validates Switch-2 / NVN2 shader artifacts (`shader_edits.bin`, `shader_edits_optional.bin`,
/// and `shader_first.tsv`) under `shaders/`. Returns `Ok(Some(kind))` for recognized special
/// artifacts, `Ok(None)` for other shader files, or `Err` when invalid.
pub(crate) fn validate_shader_artifact(
    rel_path: &str,
    bytes: &[u8],
) -> std::result::Result<Option<&'static str>, String> {
    if !rel_path.starts_with("shaders/") {
        return Ok(None);
    }
    let file_name = rel_path.rsplit('/').next().unwrap_or(rel_path);
    match file_name {
        "shader_edits.bin" | "shader_edits_optional.bin" => {
            if bytes.is_empty() {
                return Err(format!("{rel_path}: shader edits binary must not be empty"));
            }
            if bytes.len() > pnk::MAX_TABLE_BYTES {
                return Err(format!(
                    "{rel_path}: size {} bytes exceeds limit of {} bytes",
                    bytes.len(),
                    pnk::MAX_TABLE_BYTES
                ));
            }
            Ok(Some(if file_name == "shader_edits.bin" { "shader_edits" } else { "shader_edits_optional" }))
        }
        "shader_first.tsv" => {
            if bytes.len() > pnk::MAX_TABLE_BYTES {
                return Err(format!(
                    "{rel_path}: size {} bytes exceeds limit of {} bytes",
                    bytes.len(),
                    pnk::MAX_TABLE_BYTES
                ));
            }
            if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
                return Err(format!("{rel_path}: UTF-8 BOM is forbidden"));
            }
            if bytes.contains(&b'\r') {
                return Err(format!("{rel_path}: CR (0x0D) line endings are forbidden"));
            }
            let text = std::str::from_utf8(bytes).map_err(|e| format!("{rel_path}: invalid UTF-8: {e}"))?;
            let mut saw_header = false;
            for (idx, line) in text.lines().enumerate() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                let first_col = trimmed.split('\t').next().unwrap_or("").trim();
                if !saw_header && matches!(first_col, "hash" | "key" | "shader") {
                    saw_header = true;
                    continue;
                }
                saw_header = true;
                let ok_hex = (8..=64).contains(&first_col.len()) && first_col.bytes().all(|b| b.is_ascii_hexdigit());
                if !ok_hex {
                    return Err(format!(
                        "{rel_path}:{}: invalid shader key {first_col:?} (expected 8..=64 hex digits)",
                        idx + 1
                    ));
                }
            }
            Ok(Some("shader_first"))
        }
        _ => Ok(None),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KitVerifyReport {
    pub ok: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    /// `official`, `trusted_creator`, or `local_unsigned`.
    pub trust_tier: String,
    pub container: ContainerReport,
    pub identity: KitIdentity,
    pub abi: AbiInfo,
    pub game: GameInfo,
    pub capabilities_present: bool,
    pub capabilities: BTreeMap<String, bool>,
    pub capability_gates: BTreeMap<String, String>,
    pub builds: Vec<BuildEntry>,
    pub modules: Vec<ModuleCheck>,
    pub signature: SignatureCheck,
    pub compat: CompatSummary,
    pub patches: PatchSummary,
    #[serde(default)]
    pub shader_artifacts: ShaderArtifactsSummary,
    pub dump_match: Option<DumpMatchReport>,
    pub build_resolution: Option<BuildResolutionReport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown_words: Vec<String>,
}

/// One changed module reported by [`diff_kits`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KitDiffChange {
    pub module: String,
    /// `added`, `removed`, or `modified`.
    pub kind: String,
    /// `meta`, `play`, `content`, `shaders`, or `code`.
    pub impact: String,
    pub old_sha256: Option<String>,
    pub new_sha256: Option<String>,
}

/// Granular update impact report between two `.pnk` archives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KitDiffReport {
    pub old_id: String,
    pub new_id: String,
    pub old_title_id: String,
    pub new_title_id: String,
    pub same_game: bool,
    pub old_version: String,
    pub new_version: String,
    pub version_changed: bool,
    pub metadata_changed: bool,
    /// `none`, `meta`, `play`, `content`, `shaders`, or `code`.
    pub impact: String,
    pub changes: Vec<KitDiffChange>,
    pub added_modules: Vec<String>,
    pub removed_modules: Vec<String>,
    pub modified_modules: Vec<String>,
}

/// Validates a `.pnk` ZIP entry path per `pnk/1` container rules.
pub fn valid_pnk_path(path: &str) -> bool {
    is_valid_entry_path(path, false)
}

/// Rejects game binaries, RomFS dumps, keys, and `.nup` files inside `.pnk` archives and kit projects.
pub fn is_forbidden_pnk_entry(path: &str) -> bool {
    crate::project::is_forbidden_entry(path)
}

/// Computes the canonical SHA-256 digest of a module's `(path, bytes)` entries via `pnk::canonical_module_digest`.
pub fn compute_module_sha256<'a, I>(entries: I) -> String
where
    I: IntoIterator<Item = (&'a str, &'a [u8])>,
{
    let mut items: Vec<(&str, &[u8])> = entries.into_iter().collect();
    items.sort_by(|(a, _), (b, _)| a.as_bytes().cmp(b.as_bytes()));
    canonical_module_digest(&items)
}

/// Reads an `mncf-keys/1` trust list file (such as Mistel's `trusted.toml`) or `.pub` key file into a [`TrustList`].
pub fn load_trust_list_file(path: &Path) -> Result<TrustList> {
    let text = read_key_file(path)?;
    if let Ok(list) = pnk::read_trust_list(&text) {
        return Ok(list);
    }
    let trusted = parse_keys(&text, None)?;
    let mut list = TrustList::new();
    for k in &trusted.keys {
        let decoded = base64::decode_canonical(&k.public)
            .and_then(|v| <[u8; 32]>::try_from(v).ok())
            .ok_or_else(|| Error::Key("a public key is 32 bytes in base64".into()))?;
        list.trust(&k.name, decoded);
    }
    for r in &trusted.revoked {
        list.revoke(r);
    }
    Ok(list)
}

/// Builds a [`TrustPolicy`] from an optional official Ed25519 public key and an optional creator [`TrustList`].
pub fn trust_policy_with_official_key(
    official_pubkey: Option<&[u8; 32]>,
    official_name: &str,
    trusted: Option<&TrustList>,
) -> TrustPolicy {
    let mut official = TrustList::new();
    if let Some(key) = official_pubkey {
        official.trust(official_name, *key);
    }
    TrustPolicy::new(official, trusted.cloned().unwrap_or_default())
}

fn trust_tier_str(tier: TrustTier) -> &'static str {
    match tier {
        TrustTier::Official => "official",
        TrustTier::TrustedCreator => "trusted_creator",
        TrustTier::LocalUnsigned => "local_unsigned",
        _ => "local_unsigned",
    }
}

fn capability_gate_str(gate: CapabilityGate) -> &'static str {
    match gate {
        CapabilityGate::AutoAllowed => "auto_allowed",
        CapabilityGate::NoticeRequired => "notice_required",
        CapabilityGate::OptInOffByDefault => "opt_in_off_by_default",
        CapabilityGate::NotRequested => "not_requested",
        _ => "not_requested",
    }
}

fn engine_str(engine: GameEngine) -> &'static str {
    match engine {
        GameEngine::Nintendo => "nintendo",
        GameEngine::Ue4 => "ue4",
        GameEngine::Ue5 => "ue5",
        GameEngine::Unity => "unity",
        GameEngine::Custom => "custom",
        GameEngine::Unknown => "unknown",
        _ => "unknown",
    }
}

fn build_status_str(status: BuildStatus) -> &'static str {
    match status {
        BuildStatus::Verified => "verified",
        BuildStatus::Supported => "supported",
        BuildStatus::Experimental => "experimental",
        BuildStatus::Untested => "untested",
        BuildStatus::Broken => "broken",
        _ => "untested",
    }
}

fn shader_mode_str(mode: &ShaderResolutionMode) -> String {
    match mode {
        ShaderResolutionMode::Base => "base".to_string(),
        ShaderResolutionMode::BasePlus(dir) => format!("base+{dir}"),
        ShaderResolutionMode::Standalone(dir) => format!("standalone:{dir}"),
        _ => "base".to_string(),
    }
}

fn match_kind_str(kind: BuildMatchKind) -> &'static str {
    match kind {
        BuildMatchKind::Exact => "exact",
        BuildMatchKind::Prefix => "prefix",
        BuildMatchKind::UnlistedFallback => "unlisted_fallback",
        _ => "unlisted_fallback",
    }
}

fn compat_status_str(status: CompatStatus) -> &'static str {
    match status {
        CompatStatus::Perfect => "perfect",
        CompatStatus::Playable => "playable",
        CompatStatus::Ingame => "ingame",
        CompatStatus::Menus => "menus",
        CompatStatus::Boots => "boots",
        CompatStatus::Broken => "broken",
        _ => "broken",
    }
}

fn compat_confidence_str(conf: CompatConfidence) -> &'static str {
    match conf {
        CompatConfidence::DeviceVerified => "device-verified",
        CompatConfidence::CommunityTested => "community-tested",
        CompatConfidence::Experimental => "experimental",
        _ => "experimental",
    }
}

fn typed_op_kind(op: &TypedPatchOp) -> &'static str {
    match op {
        TypedPatchOp::Nop { .. } => "nop",
        TypedPatchOp::RetConst { .. } => "ret_const",
        TypedPatchOp::MovImm { .. } => "mov_imm",
        TypedPatchOp::FmovConst { .. } => "fmov_const",
        TypedPatchOp::BranchSkip { .. } => "branch_skip",
        TypedPatchOp::FpsInterval { .. } => "fps_interval",
        TypedPatchOp::FpsStep { .. } => "fps_step",
        TypedPatchOp::AspectFloat { .. } => "aspect_float",
        TypedPatchOp::DrsBound { .. } => "drs_bound",
        TypedPatchOp::ObsAnchor { .. } => "obs_anchor",
        TypedPatchOp::EngineRule { .. } => "engine_rule",
        TypedPatchOp::FrameStep { .. } => "frame_step",
        TypedPatchOp::CodeWord { .. } => "code_word",
        TypedPatchOp::ObsAction { .. } => "obs_action",
        _ => "unknown",
    }
}

fn change_kind_str(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Added => "added",
        ChangeKind::Removed => "removed",
        ChangeKind::Modified => "modified",
        _ => "modified",
    }
}

fn capabilities_map(caps: &Capabilities) -> BTreeMap<String, bool> {
    let mut map = BTreeMap::new();
    map.insert("anchors".to_string(), caps.anchors);
    map.insert("content_recipes".to_string(), caps.content_recipes);
    map.insert("custom_readers".to_string(), caps.custom_readers);
    map.insert("native_screen_fill".to_string(), caps.native_screen_fill);
    map.insert("raw_code_cuts".to_string(), caps.raw_code_cuts);
    map.insert("runtime_tuning".to_string(), caps.runtime_tuning);
    map.insert("typed_patches".to_string(), caps.typed_patches);
    map
}

fn capability_gates_map(decision: &CapabilityDecision) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    map.insert("anchors".to_string(), capability_gate_str(decision.anchors).to_string());
    map.insert("content_recipes".to_string(), capability_gate_str(decision.content_recipes).to_string());
    map.insert("custom_readers".to_string(), capability_gate_str(decision.custom_readers).to_string());
    map.insert("native_screen_fill".to_string(), capability_gate_str(decision.native_screen_fill).to_string());
    map.insert("raw_code_cuts".to_string(), capability_gate_str(decision.raw_code_cuts).to_string());
    map.insert("runtime_tuning".to_string(), capability_gate_str(decision.runtime_tuning).to_string());
    map.insert("typed_patches".to_string(), capability_gate_str(decision.typed_patches).to_string());
    map
}

fn read_checked_pnk_file(path: &Path) -> Result<Vec<u8>> {
    let meta = std::fs::metadata(path).map_err(|e| io_error(path, &e))?;
    if meta.len() > MAX_PNK_ARCHIVE_BYTES {
        return Err(Error::Value(format!(
            "{} exceeds the {} byte maximum .pnk archive size",
            path.display(),
            MAX_PNK_ARCHIVE_BYTES
        )));
    }
    read(path)
}

/// Builds a [`TrustPolicy`] from [`VerifyOptions`].
pub fn build_trust_policy(opts: &VerifyOptions<'_>) -> TrustPolicy {
    let mut policy = TrustPolicy::new(TrustList::new(), opts.trust.cloned().unwrap_or_default());
    if let Some(rk) = opts.root_keys {
        policy.root_keys = rk.clone();
    }
    if let Some(rev) = opts.revoked_ids {
        policy.revoked_key_ids = rev.clone();
    }
    if let Some(date) = opts.at_date.map(str::trim).filter(|s| !s.is_empty()) {
        policy.now_utc_date = Some(date.to_string());
    }
    policy
}

/// Verifies a `.pnk` file on disk using an optional creator [`TrustList`] and optional local dump folder.
pub fn verify_kit_file(path: &Path, dump_dir: Option<&Path>, trust: Option<&TrustList>) -> Result<KitVerifyReport> {
    let policy = TrustPolicy::new(TrustList::new(), trust.cloned().unwrap_or_default());
    verify_kit_file_with_policy(path, dump_dir, &policy)
}

/// Verifies a `.pnk` file on disk using [`VerifyOptions`] (including delegation roots, revocations, and date).
pub fn verify_kit_file_with_options(path: &Path, opts: &VerifyOptions<'_>) -> Result<KitVerifyReport> {
    let policy = build_trust_policy(opts);
    verify_kit_file_with_policy(path, opts.dump_dir, &policy)
}

/// Verifies a `.pnk` file on disk using a full 3-tier [`TrustPolicy`] and optional local dump folder.
pub fn verify_kit_file_with_policy(
    path: &Path,
    dump_dir: Option<&Path>,
    policy: &TrustPolicy,
) -> Result<KitVerifyReport> {
    let bytes = read_checked_pnk_file(path)?;
    verify_kit_bytes_with_policy(&bytes, dump_dir, policy)
}

/// Verifies `.pnk` bytes in memory using an optional creator [`TrustList`] and optional local dump folder.
pub fn verify_kit_bytes(data: &[u8], dump_dir: Option<&Path>, trust: Option<&TrustList>) -> Result<KitVerifyReport> {
    let policy = TrustPolicy::new(TrustList::new(), trust.cloned().unwrap_or_default());
    verify_kit_bytes_with_policy(data, dump_dir, &policy)
}

/// Verifies `.pnk` bytes in memory using [`VerifyOptions`] (including delegation roots, revocations, and date).
pub fn verify_kit_bytes_with_options(data: &[u8], opts: &VerifyOptions<'_>) -> Result<KitVerifyReport> {
    let policy = build_trust_policy(opts);
    verify_kit_bytes_with_policy(data, opts.dump_dir, &policy)
}

/// Verifies `.pnk` bytes in memory using a full 3-tier [`TrustPolicy`] and optional local dump folder.
pub fn verify_kit_bytes_with_policy(
    data: &[u8],
    dump_dir: Option<&Path>,
    policy: &TrustPolicy,
) -> Result<KitVerifyReport> {
    let mut report = KitVerifyReport {
        trust_tier: trust_tier_str(TrustTier::LocalUnsigned).to_string(),
        ..KitVerifyReport::default()
    };
    report.container.archive_bytes = data.len();

    let container = match open_container(data) {
        Ok(c) => c,
        Err(e) => {
            report.errors.push(e.to_string());
            return Ok(report);
        }
    };

    // Container opened cleanly through `pnk::open_container`, which already enforces offset-0 stored `kit.toml`,
    // optional second stored `kit.sig`, size budgets, path rules, CRC-32, and duplicate checks.
    report.container.entry_count = container.entries.len();
    report.container.total_unpacked_bytes = container.entries.values().map(Vec::len).sum();
    report.container.kit_toml_offset_zero = true;
    report.container.kit_toml_stored = true;
    report.container.has_signature = container.kit_sig().is_some();
    report.container.signature_stored = container.kit_sig().is_some();
    report.container.has_compat = container.compat_toml().is_some();

    if container.kit_sig().is_some() {
        report.signature.present = true;
        report.signature.second_entry = true;
        report.signature.stored_uncompressed = true;
    }

    // Zero-game-data guardrail across every entry in the archive.
    for path in container.entries.keys() {
        if is_forbidden_pnk_entry(path) {
            report.errors.push(format!("forbidden game file or key in archive: {path:?}"));
        }
    }

    // Parse and validate `kit.toml` through `pnk::parse_kit_manifest`.
    let manifest = match parse_kit_manifest(container.kit_toml()) {
        Ok(m) => m,
        Err(e) => {
            report.errors.push(e.to_string());
            return Ok(report);
        }
    };

    report.identity = KitIdentity {
        format: Some("pnk/1".to_string()),
        id: Some(manifest.id.clone()),
        title_id: Some(manifest.title_id.to_uppercase()),
        name: Some(manifest.name.clone()),
        version: Some(manifest.version.clone()),
        released: manifest.released.clone(),
        authors: manifest.authors.clone(),
        license: manifest.license.clone(),
        source: manifest.source.clone(),
        summary: manifest.summary.clone(),
    };
    report.abi = AbiInfo {
        present: true,
        core_api: Some(i64::from(manifest.abi.core_api)),
        min_app: Some(manifest.abi.min_app.clone()),
        profile_schema: Some(i64::from(manifest.abi.profile_schema)),
        shader_chain: Some(i64::from(manifest.abi.shader_chain)),
        engine_baseline: (manifest.abi.engine_baseline > 0).then_some(manifest.abi.engine_baseline),
        engine_holds: manifest
            .abi
            .engine_holds
            .iter()
            .map(|h| AbiHoldInfo { gate: h.gate.clone(), reason: h.reason.clone() })
            .collect(),
        needs: manifest.abi.needs.clone(),
    };
    report.unknown_words = pnk::unknown_words(container.kit_toml(), container.compat_toml());
    if !report.unknown_words.is_empty() {
        report.warnings.push(format!("kit contains words newer than this reader: {}", report.unknown_words.join(", ")));
    }
    report.game = GameInfo {
        present: true,
        program_id: Some(manifest.game.program_id.to_uppercase()),
        engine: Some(engine_str(manifest.game.engine).to_string()),
        category: manifest.game.category.clone(),
        romfs_marker: manifest.game.romfs_marker.clone(),
    };
    report.capabilities_present = true;
    report.capabilities = capabilities_map(&manifest.capabilities);
    report.builds = manifest
        .builds
        .values()
        .map(|b| BuildEntry {
            version: b.version.clone(),
            main: Some(b.main.clone()),
            sdk: b.sdk.clone(),
            status: Some(build_status_str(b.status).to_string()),
            shaders: Some(shader_mode_str(&b.shaders)),
            seeds: b.seeds.clone(),
        })
        .collect();

    // 3-tier trust, `kit.cert`, and `kit.sig` verification through `pnk::verify_kit_signature_with_cert`.
    if let Some(cert_bytes) = container.kit_cert() {
        let mut effective_revoked = policy.revoked_key_ids.clone();
        effective_revoked.extend(policy.official.revoked.iter().cloned());
        effective_revoked.extend(policy.trusted.revoked.iter().cloned());
        let root_keys_opt = (!policy.root_keys.is_empty()).then_some(&policy.root_keys);
        let revoked_opt = (!effective_revoked.is_empty()).then_some(&effective_revoked);
        report.signature.certificate =
            Some(inspect_kit_cert_bytes(cert_bytes, root_keys_opt, revoked_opt, policy.now_utc_date.as_deref()));
    }

    let tier = match verify_kit_signature_with_cert(
        container.kit_toml(),
        container.kit_sig(),
        container.kit_cert(),
        &manifest.title_id,
        &manifest.signers,
        policy,
    ) {
        Ok(ver) => {
            report.trust_tier = trust_tier_str(ver.tier).to_string();
            report.signature.status = ver.signature.result;
            report.signature.signers = ver.signature.signers;
            report.signature.key_ids = ver.signature.key_ids;
            report.signature.delegated_by_root = ver.delegated_by_root;
            report.signature.delegation_role = ver.delegation_role;
            ver.tier
        }
        Err(e) => {
            report.signature.status = if e.code == "revoked" { "revoked".to_string() } else { "invalid".to_string() };
            report.errors.push(e.to_string());
            TrustTier::LocalUnsigned
        }
    };
    let cap_decision = evaluate_capabilities(tier, &manifest.capabilities);
    report.capability_gates = capability_gates_map(&cap_decision);

    // Module file counts and canonical SHA-256 verification via `pnk`.
    let mut module_file_counts: BTreeMap<String, usize> = BTreeMap::new();
    for path in container.entries.keys() {
        if path == "kit.toml" || path == "kit.sig" || path == "kit.cert" {
            continue;
        }
        match module_for_path(path) {
            Some(module) => {
                *module_file_counts.entry(module.to_string()).or_insert(0) += 1;
            }
            None => {
                report.errors.push(format!("path: {path:?} does not belong to a recognized .pnk module"));
            }
        }
    }

    let computed_digests = match container.module_digests() {
        Ok(d) => d,
        Err(e) => {
            if !report.errors.iter().any(|existing| existing == &e.to_string()) {
                report.errors.push(e.to_string());
            }
            BTreeMap::new()
        }
    };

    let mut checked_modules = HashSet::new();
    for (mod_name, declared) in &manifest.modules {
        checked_modules.insert(mod_name.clone());
        let file_count = module_file_counts.get(mod_name).copied().unwrap_or(0);
        let computed = computed_digests.get(mod_name).cloned();
        let status = match &computed {
            Some(c) if c == &declared.sha256 => "ok".to_string(),
            Some(c) => {
                report.errors.push(format!(
                    "digest: module {mod_name:?} SHA-256 mismatch (expected {}, got {c})",
                    declared.sha256
                ));
                "mismatch".to_string()
            }
            None => {
                report.errors.push(format!(
                    "digest: module {mod_name:?} is declared in [modules] but has no files in the archive"
                ));
                "missing".to_string()
            }
        };
        report.modules.push(ModuleCheck {
            name: mod_name.clone(),
            declared_sha256: Some(declared.sha256.clone()),
            computed_sha256: computed,
            impact: Some(declared.impact.as_str().to_string()),
            file_count,
            status,
        });
    }
    for (mod_name, computed) in &computed_digests {
        if !checked_modules.contains(mod_name) {
            let file_count = module_file_counts.get(mod_name).copied().unwrap_or(0);
            report.errors.push(format!(
                "digest: archive contains files for module {mod_name:?} which is missing from [modules]"
            ));
            report.modules.push(ModuleCheck {
                name: mod_name.clone(),
                declared_sha256: None,
                computed_sha256: Some(computed.clone()),
                impact: None,
                file_count,
                status: "undeclared".to_string(),
            });
        }
    }

    // Module-level capability enforcement matching `pnk::load`.
    if !manifest.capabilities.content_recipes && container.entries.keys().any(|k| k.starts_with("content/")) {
        report.errors.push("capability: archive contains content/ but capabilities.content_recipes is false".into());
    }
    if !manifest.capabilities.native_screen_fill && container.entries.keys().any(|k| k.starts_with("display/")) {
        report.errors.push("capability: archive contains display/ but capabilities.native_screen_fill is false".into());
    }
    if !manifest.capabilities.custom_readers && container.entries.keys().any(|k| k.starts_with("readers/")) {
        report.errors.push("capability: archive contains readers/ but capabilities.custom_readers is false".into());
    }

    // Validate `compat.toml` via `pnk::parse_compat_report`.
    if let Some(compat_bytes) = container.compat_toml() {
        report.compat.present = true;
        match parse_compat_report(compat_bytes) {
            Ok(compat) => {
                report.compat.format = Some("pnk-compat/1".to_string());
                report.compat.status = Some(compat_status_str(compat.overall.status).to_string());
                report.compat.confidence = Some(compat_confidence_str(compat.overall.confidence).to_string());
                report.compat.tested_versions = compat.overall.tested_versions;
                report.compat.recommended_version = compat.overall.recommended_version;
                report.compat.summary = compat.overall.summary;
                report.compat.device_report_count = compat.device_reports.len();
                report.compat.known_issue_count = compat.known_issues.len();
                if let Some(first) = compat.device_reports.first() {
                    report.compat.temp_c_avg = first.temp_c_avg;
                    report.compat.temp_c_peak = first.temp_c_peak;
                    report.compat.power_w_avg = first.power_w_avg;
                    report.compat.cpu_frame_ms = first.cpu_frame_ms;
                    report.compat.gpu_frame_ms = first.gpu_frame_ms;
                    report.compat.ram_peak_mb = first.ram_peak_mb;
                    report.compat.ram_drift_mb_per_min = first.ram_drift_mb_per_min;
                    report.compat.render_passes_avg = first.render_passes_avg;
                }
                let mut features = BTreeMap::new();
                if let Some(v) = compat.features.native_screen_fill {
                    features.insert("native_screen_fill".to_string(), v);
                }
                if let Some(v) = compat.features.fps_60 {
                    features.insert("fps_60".to_string(), v);
                }
                if let Some(v) = compat.features.audio {
                    features.insert("audio".to_string(), v);
                }
                if let Some(v) = compat.features.saves {
                    features.insert("saves".to_string(), v);
                }
                if let Some(v) = compat.features.dual_screen_companion {
                    features.insert("dual_screen_companion".to_string(), v);
                }
                if let Some(v) = compat.features.online_local {
                    features.insert("online_local".to_string(), v);
                }
                report.compat.features = features;
            }
            Err(e) => report.errors.push(e.to_string()),
        }
    }

    // Validate `profile/runtime.toml` (`pnk-runtime/1`) via `pnk::parse_runtime_config`.
    if let Some(runtime_bytes) = container.get("profile/runtime.toml") {
        match parse_runtime_config(runtime_bytes) {
            Ok(rc) => {
                report.patches.has_runtime_config = true;
                report.patches.runtime_engine_family = Some(rc.engine_family);
                report.patches.runtime_preset = rc.engine_preset;
                report.patches.driver_override_backends = rc.driver_overrides.keys().cloned().collect();
                report.patches.legacy_env_count = rc.legacy_env.len();
                match pnk::parse_runtime_toml(runtime_bytes) {
                    Ok(rt) => {
                        report.patches.runtime_arch = Some(rt.metadata.arch);
                        if rt.metadata.arch == 32 && !manifest.abi.needs.iter().any(|n| n == "arch.arm32") {
                            report.warnings.push(
                                "profile/runtime.toml sets metadata.arch = 32 but kit.toml [abi].needs does not list \"arch.arm32\""
                                    .to_string(),
                            );
                        }
                    }
                    Err(e) => report.errors.push(e.to_string()),
                }
            }
            Err(e) => report.errors.push(e.to_string()),
        }
    }

    // Validate `profile/patches.toml` (`patch-ops/1`) via `pnk::parse_patches_with_capabilities`.
    if let Some(patches_bytes) = container.get("profile/patches.toml") {
        report.patches.present = true;
        match parse_patches_with_capabilities(patches_bytes, &manifest.capabilities) {
            Ok(pm) => {
                report.patches.typed_op_count = pm.ops.len();
                report.patches.raw_cut_count = pm.raw_cuts.len();
                for op in &pm.ops {
                    *report.patches.op_kinds.entry(typed_op_kind(&op.op).to_string()).or_insert(0) += 1;
                }
            }
            Err(e) => report.errors.push(e.to_string()),
        }
    }

    // Validate `profile/anchors.toml` (`pnk-anchors/1`).
    if let Some(anchors_bytes) = container.get("profile/anchors.toml") {
        match parse_anchors_with_capabilities(anchors_bytes, &manifest.capabilities) {
            Ok(am) => report.patches.anchor_count = am.anchors.len(),
            Err(e) => report.errors.push(e.to_string()),
        }
    }

    // Validate `display/screen.toml` (`pnk-display/1`).
    if let Some(screen_bytes) = container.get("display/screen.toml") {
        match parse_screen_config(screen_bytes) {
            Ok(_) => report.patches.has_screen_config = true,
            Err(e) => report.errors.push(e.to_string()),
        }
    }

    // Validate `shaders/` artifacts (`shader_edits.bin`, `shader_edits_optional.bin`, `shader_first.tsv`).
    for (path, bytes) in &container.entries {
        if path.starts_with("shaders/") {
            match validate_shader_artifact(path, bytes) {
                Ok(Some("shader_edits")) => report.shader_artifacts.shader_edits.push(path.clone()),
                Ok(Some("shader_edits_optional")) => report.shader_artifacts.shader_edits_optional.push(path.clone()),
                Ok(Some("shader_first")) => report.shader_artifacts.shader_first.push(path.clone()),
                Ok(_) => {}
                Err(msg) => report.errors.push(format!("shader: {msg}")),
            }
        }
    }

    // Validate `content/*.toml` (`mistel-content-patch/1`).
    for (path, bytes) in &container.entries {
        if path.starts_with("content/") && path.ends_with(".toml") {
            match parse_content_recipe(path, bytes) {
                Ok(recipe) => {
                    report.patches.content_recipe_count += 1;
                    report.patches.content_patch_count += recipe.patches.len();
                }
                Err(e) => report.errors.push(e.to_string()),
            }
        }
    }

    // End-to-end confirmation through `pnk::load` so Mistel never accepts an archive `pnk` rejects.
    if report.errors.is_empty() {
        if let Err(e) = pnk::load(data, policy) {
            report.errors.push(e.to_string());
        }
    }

    // Optional local dump comparison and multi-version build resolution via `pnk::resolve_build_in`.
    if let Some(dump_path) = dump_dir {
        let dump = inspect_dump(dump_path)?;
        let expected_tid = report.identity.title_id.as_deref().or(report.game.program_id.as_deref());
        let title_id_matches = match (expected_tid, dump.title_id.as_deref()) {
            (Some(a), Some(b)) => {
                let m = a.eq_ignore_ascii_case(b);
                if !m {
                    report.errors.push(format!("dump title ID {b} does not match kit title ID {a}"));
                }
                Some(m)
            }
            _ => None,
        };

        let dump_build_id =
            dump.main_build_id_16.clone().or_else(|| dump.main_build_id_32.clone()).or(dump.main_build_id_short);

        let mut matched_build_version = None;
        if let Some(ref bid) = dump_build_id {
            let resolved = resolve_build_in(&manifest, &container.entries, bid);
            matched_build_version = resolved.version.clone();
            if resolved.match_kind == BuildMatchKind::UnlistedFallback && !manifest.builds.is_empty() {
                report.warnings.push("dump main build ID does not match any entry in [builds]".to_string());
            }
            let shader_files = resolved.shader_plan.all_files().into_iter().map(str::to_string).collect();
            report.build_resolution = Some(BuildResolutionReport {
                version: resolved.version,
                build_id: resolved.build_id,
                status: build_status_str(resolved.status).to_string(),
                match_kind: match_kind_str(resolved.match_kind).to_string(),
                shader_mode: shader_mode_str(&resolved.shader_mode),
                shader_files,
                seeds_index: resolved.seeds_index,
            });
        } else if !manifest.builds.is_empty() {
            report.warnings.push("dump has no readable main NSO build ID to match against [builds]".to_string());
        }

        let romfs_marker_found =
            report.game.romfs_marker.as_deref().map(|marker| dump_path.join("romfs").join(marker).exists());
        if romfs_marker_found == Some(false) {
            report.warnings.push(format!(
                "expected romfs marker {:?} was not found in dump",
                report.game.romfs_marker.as_deref().unwrap_or("")
            ));
        }

        let patch_check = container.get("profile/patches.toml").map(|patches_bytes| {
            let proj_builds: BTreeMap<String, crate::project::ProjectBuild> = manifest
                .builds
                .iter()
                .map(|(k, b)| {
                    (
                        k.clone(),
                        crate::project::ProjectBuild {
                            version: b.version.clone(),
                            main: b.main.clone(),
                            sdk: b.sdk.clone(),
                            status: build_status_str(b.status).to_string(),
                            shaders: Some(shader_mode_str(&b.shaders)),
                            seeds: b.seeds.clone(),
                        },
                    )
                })
                .collect();
            let rep =
                crate::profile_edit::check_patches_bytes_against_dump(patches_bytes, &proj_builds, Some(dump_path));
            if rep.failed_count > 0 {
                report.warnings.push(format!(
                    "profile/patches.toml: {} check issue(s) against dump ({} conflict(s))",
                    rep.failed_count, rep.conflict_count
                ));
            }
            rep
        });

        report.dump_match = Some(DumpMatchReport {
            dump_path: dump_path.display().to_string(),
            dump_title_id: dump.title_id,
            title_id_matches,
            dump_main_build_id: dump_build_id,
            matched_build_version,
            romfs_marker_found,
            patch_check,
        });
    }

    report.ok = report.errors.is_empty();
    Ok(report)
}

/// Computes the granular update impact and module delta between two `.pnk` archives on disk.
pub fn diff_kits(old_path: &Path, new_path: &Path) -> Result<KitDiffReport> {
    let old_bytes = read_checked_pnk_file(old_path)?;
    let new_bytes = read_checked_pnk_file(new_path)?;
    diff_kit_bytes(&old_bytes, &new_bytes)
}

/// Computes the granular update impact and module delta between two `.pnk` archives in memory.
pub fn diff_kit_bytes(old_data: &[u8], new_data: &[u8]) -> Result<KitDiffReport> {
    let policy = TrustPolicy::default();
    let old_kit = pnk::load(old_data, &policy)?;
    let new_kit = pnk::load(new_data, &policy)?;

    for (label, kit) in [("old", &old_kit), ("new", &new_kit)] {
        for path in kit.container.entries.keys() {
            if is_forbidden_pnk_entry(path) {
                return Err(Error::Value(format!("{label} archive contains forbidden game file or key: {path:?}")));
            }
        }
    }

    let diff = pnk::diff_kits(&old_kit.manifest, &new_kit.manifest);
    let impact = pnk::diff_impact(&old_kit.manifest, &new_kit.manifest);
    debug_assert_eq!(diff.impact, impact);

    let mut changes = Vec::with_capacity(diff.changes.len());
    let mut added_modules = Vec::new();
    let mut removed_modules = Vec::new();
    let mut modified_modules = Vec::new();

    for ch in &diff.changes {
        match ch.kind {
            ChangeKind::Added => added_modules.push(ch.module.clone()),
            ChangeKind::Removed => removed_modules.push(ch.module.clone()),
            ChangeKind::Modified => modified_modules.push(ch.module.clone()),
            _ => modified_modules.push(ch.module.clone()),
        }
        changes.push(KitDiffChange {
            module: ch.module.clone(),
            kind: change_kind_str(ch.kind).to_string(),
            impact: ch.impact.as_str().to_string(),
            old_sha256: old_kit.manifest.modules.get(&ch.module).map(|m| m.sha256.clone()),
            new_sha256: new_kit.manifest.modules.get(&ch.module).map(|m| m.sha256.clone()),
        });
    }

    Ok(KitDiffReport {
        old_id: old_kit.manifest.id.clone(),
        new_id: new_kit.manifest.id.clone(),
        old_title_id: old_kit.manifest.title_id.to_uppercase(),
        new_title_id: new_kit.manifest.title_id.to_uppercase(),
        same_game: old_kit.manifest.title_id.eq_ignore_ascii_case(&new_kit.manifest.title_id),
        old_version: old_kit.manifest.version.clone(),
        new_version: new_kit.manifest.version.clone(),
        version_changed: old_kit.manifest.version != new_kit.manifest.version,
        metadata_changed: diff.metadata_changed,
        impact: impact.as_str().to_string(),
        changes,
        added_modules,
        removed_modules,
        modified_modules,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mncf::signature::public_key;
    use mncf::zip::write_stored;
    use pnk::sign_kit_toml;

    fn sample_pnk(tamper_profile: bool, seed: Option<&[u8; 32]>) -> Vec<u8> {
        let profile_game = b"title\t0100000000ABC000\nengine\tue4\n";
        let profile_patches = b"format = \"patch-ops/1\"\n\n[[op]]\nid = \"nop-test\"\nop = \"nop\"\nsite = 0x100\nexpect = \"1F 20 03 D5\"\ncount = 1\n";
        let compat_toml = b"format = \"pnk-compat/1\"\n\n[overall]\nstatus = \"playable\"\nconfidence = \"device-verified\"\ntested_versions = [\"1.0.2\"]\nrecommended_version = \"1.0.2\"\nsummary = \"Runs cleanly in test.\"\n";

        let profile_sha = compute_module_sha256([
            ("profile/game.tsv", profile_game.as_slice()),
            ("profile/patches.toml", profile_patches.as_slice()),
        ]);
        let compat_sha = compute_module_sha256([("compat.toml", compat_toml.as_slice())]);

        let kit_toml = format!(
            "format = \"pnk/1\"\n\
             id = \"peanuts/0100000000abc000\"\n\
             title_id = \"0100000000ABC000\"\n\
             name = \"Example Quest\"\n\
             version = \"1.0.0\"\n\
             authors = [\"tester\"]\n\
             license = \"MIT\"\n\n\
             [abi]\n\
             core_api = 2\n\
             min_app = \"0.3.0\"\n\
             profile_schema = 8\n\
             shader_chain = 2\n\n\
             [game]\n\
             program_id = \"0100000000ABC000\"\n\
             engine = \"ue4\"\n\
             category = \"action\"\n\n\
             [builds.\"1.0.2\"]\n\
             main = \"A1B2C3D4E5F6071899AABBCCDDEEFF00\"\n\
             status = \"verified\"\n\n\
             [capabilities]\n\
             runtime_tuning = true\n\
             typed_patches = true\n\
             raw_code_cuts = false\n\n\
             [modules]\n\
             profile = {{ sha256 = \"{profile_sha}\", impact = \"code\" }}\n\
             compat = {{ sha256 = \"{compat_sha}\", impact = \"meta\" }}\n"
        );

        let actual_game: &[u8] =
            if tamper_profile { b"title\t0100000000ABC000\nengine\ttampered\n" } else { profile_game };

        let sig_bytes = seed.map(|s| sign_kit_toml(s, kit_toml.as_bytes()));
        let mut entries: Vec<(&str, &[u8])> = vec![("kit.toml", kit_toml.as_bytes())];
        if let Some(ref sig) = sig_bytes {
            entries.push(("kit.sig", sig.as_slice()));
        }
        entries.push(("compat.toml", compat_toml));
        entries.push(("profile/game.tsv", actual_game));
        entries.push(("profile/patches.toml", profile_patches));
        write_stored(&entries)
    }

    #[test]
    fn verifies_valid_pnk_and_detects_tampering() {
        let valid = sample_pnk(false, None);
        let report = verify_kit_bytes(&valid, None, None).unwrap();
        assert!(report.ok, "errors: {:?}", report.errors);
        assert_eq!(report.trust_tier, "local_unsigned");
        assert!(report.container.kit_toml_offset_zero);
        assert!(report.container.kit_toml_stored);
        assert_eq!(report.identity.title_id.as_deref(), Some("0100000000ABC000"));
        assert_eq!(report.abi.core_api, Some(2));
        assert_eq!(report.game.engine.as_deref(), Some("ue4"));
        assert_eq!(report.capabilities.get("typed_patches"), Some(&true));
        assert_eq!(report.capabilities.get("raw_code_cuts"), Some(&false));
        assert_eq!(report.capability_gates.get("typed_patches").map(String::as_str), Some("notice_required"));
        assert_eq!(report.compat.status.as_deref(), Some("playable"));
        assert_eq!(report.patches.typed_op_count, 1);
        assert_eq!(report.patches.raw_cut_count, 0);
        assert_eq!(report.patches.op_kinds.get("nop"), Some(&1));
        assert!(report.modules.iter().all(|m| m.status == "ok"));

        let tampered = sample_pnk(true, None);
        let bad = verify_kit_bytes(&tampered, None, None).unwrap();
        assert!(!bad.ok);
        assert!(bad.errors.iter().any(|e| e.contains("SHA-256 mismatch")));
    }

    #[test]
    fn evaluates_three_tier_trust_policy() {
        let seed = [0x42u8; 32];
        let pubkey = public_key(&seed);
        let signed = sample_pnk(false, Some(&seed));

        // Official tier
        let official_policy = trust_policy_with_official_key(Some(&pubkey), "Peanuts Official", None);
        let r_official = verify_kit_bytes_with_policy(&signed, None, &official_policy).unwrap();
        assert!(r_official.ok, "errors: {:?}", r_official.errors);
        assert_eq!(r_official.trust_tier, "official");
        assert_eq!(r_official.signature.status, "verified");
        assert_eq!(r_official.signature.signers, vec!["Peanuts Official"]);
        assert_eq!(r_official.capability_gates.get("typed_patches").map(String::as_str), Some("auto_allowed"));

        // Trusted creator tier
        let mut trusted = TrustList::new();
        trusted.trust("Community Author", pubkey);
        let r_trusted = verify_kit_bytes(&signed, None, Some(&trusted)).unwrap();
        assert!(r_trusted.ok);
        assert_eq!(r_trusted.trust_tier, "trusted_creator");
        assert_eq!(r_trusted.signature.status, "verified");
        assert_eq!(r_trusted.signature.signers, vec!["Community Author"]);

        // Unknown signer -> local_unsigned
        let r_unknown = verify_kit_bytes(&signed, None, None).unwrap();
        assert!(r_unknown.ok);
        assert_eq!(r_unknown.trust_tier, "local_unsigned");
        assert_eq!(r_unknown.signature.status, "unknown-key");
    }

    #[test]
    fn rejects_non_offset_zero_and_forbidden_files() {
        let bad_order = write_stored(&[
            ("compat.toml", b"format = \"pnk-compat/1\"\n"),
            ("kit.toml", b"format = \"pnk/1\"\ntitle_id = \"0100000000ABC000\"\nname = \"X\"\n"),
        ]);
        let r = verify_kit_bytes(&bad_order, None, None).unwrap();
        assert!(!r.ok);
        assert!(r.errors.iter().any(|e| e.contains("first ZIP entry")));

        let profile_sha = compute_module_sha256([("profile/prod.keys", b"secret".as_slice())]);
        let kit = format!(
            "format = \"pnk/1\"\nid = \"peanuts/0100000000abc000\"\ntitle_id = \"0100000000ABC000\"\n\
             name = \"X\"\nversion = \"1.0.0\"\n[abi]\ncore_api = 2\nmin_app = \"0.3.0\"\n\
             profile_schema = 8\nshader_chain = 2\n[game]\nprogram_id = \"0100000000ABC000\"\nengine = \"ue4\"\n\
             [capabilities]\nruntime_tuning = true\n[modules]\nprofile = {{ sha256 = \"{profile_sha}\", impact = \"code\" }}\n"
        );
        let with_keys = write_stored(&[("kit.toml", kit.as_bytes()), ("profile/prod.keys", b"secret")]);
        let r2 = verify_kit_bytes(&with_keys, None, None).unwrap();
        assert!(!r2.ok);
        assert!(r2.errors.iter().any(|e| e.contains("forbidden")));
    }

    #[test]
    fn abi_baseline_runtime_and_compat_telemetry_are_reported() {
        let runtime_toml = br#"format = "pnk-runtime/1"

[engine]
family = "ue4"
preset = "ue4_lean_v1"

[memory]
mem_mode = "standard"

[policies.gpu]
tex_residency = "balanced"

[driver_overrides.turnip]
pso_prewarm = true

[legacy_env]
DM_OLD_FLAG = "1"
"#;
        let patches_toml = b"format = \"patch-ops/1\"\n\n[[op]]\nid = \"fps\"\nop = \"nop\"\nsite = 0x1000\ncount = 1\nexpect = \"000080D2\"\n";
        let compat_toml = br#"format = "pnk-compat/1"

[overall]
status = "playable"
confidence = "device-verified"

[[device_reports]]
device = "AYN Thor"
game_version = "1.0.2"
status = "playable"
fps_avg = 59.6
temp_c_avg = 44.5
temp_c_peak = 46.8
power_w_avg = 5.4
cpu_frame_ms = 6.2
gpu_frame_ms = 10.4
ram_peak_mb = 1820.0
ram_drift_mb_per_min = 0.05
render_passes_avg = 14.0
"#;
        let compat_sha = compute_module_sha256([("compat.toml", compat_toml.as_slice())]);
        let profile_sha = compute_module_sha256([
            ("profile/patches.toml", patches_toml.as_slice()),
            ("profile/runtime.toml", runtime_toml.as_slice()),
        ]);
        let profile_code_sha = compute_module_sha256([("profile/patches.toml", patches_toml.as_slice())]);
        let kit_toml = format!(
            "format = \"pnk/1\"\nid = \"peanuts/0100000000abc000\"\ntitle_id = \"0100000000ABC000\"\n\
             name = \"Example\"\nversion = \"1.0.2\"\n\
             [abi]\ncore_api = 2\nmin_app = \"0.3.0\"\nprofile_schema = 8\nshader_chain = 2\nengine_baseline = 4\n\
             engine_holds = [{{ gate = \"audio_pacing\", reason = \"Wait for host tick stabilization\" }}]\n\
             [game]\nprogram_id = \"0100000000ABC000\"\nengine = \"ue4\"\n\
             [capabilities]\nruntime_tuning = true\ntyped_patches = true\n\
             [modules]\ncompat = {{ sha256 = \"{compat_sha}\", impact = \"meta\" }}\n\
             profile = {{ sha256 = \"{profile_sha}\", code_sha256 = \"{profile_code_sha}\", impact = \"play\" }}\n"
        );
        let bytes = write_stored(&[
            ("kit.toml", kit_toml.as_bytes()),
            ("compat.toml", compat_toml.as_slice()),
            ("profile/runtime.toml", runtime_toml.as_slice()),
            ("profile/patches.toml", patches_toml.as_slice()),
        ]);
        let report = verify_kit_bytes(&bytes, None, None).unwrap();
        assert!(report.ok, "errors: {:?}", report.errors);
        assert_eq!(report.abi.engine_baseline, Some(4));
        assert_eq!(report.abi.engine_holds.len(), 1);
        assert_eq!(report.abi.engine_holds[0].gate, "audio_pacing");
        assert!(report.patches.has_runtime_config);
        assert_eq!(report.patches.runtime_engine_family.as_deref(), Some("ue4"));
        assert_eq!(report.patches.runtime_preset.as_deref(), Some("ue4_lean_v1"));
        assert_eq!(report.patches.driver_override_backends, vec!["turnip".to_string()]);
        assert_eq!(report.patches.legacy_env_count, 1);
        assert_eq!(report.compat.temp_c_avg, Some(44.5));
        assert_eq!(report.compat.temp_c_peak, Some(46.8));
        assert_eq!(report.compat.power_w_avg, Some(5.4));
        assert_eq!(report.compat.cpu_frame_ms, Some(6.2));
        assert_eq!(report.compat.gpu_frame_ms, Some(10.4));
        assert_eq!(report.compat.ram_peak_mb, Some(1820.0));
        assert_eq!(report.compat.ram_drift_mb_per_min, Some(0.05));
        assert_eq!(report.compat.render_passes_avg, Some(14.0));
    }

    #[test]
    fn verifies_delegated_kit_cert_with_root_keys_dates_scope_and_revocation() {
        let root_seed = [0x15u8; 32];
        let root_vk = public_key(&root_seed);
        let root_kid = mncf::signature::key_id(&root_vk);

        let sub_seed = [0x25u8; 32];
        let sub_vk = public_key(&sub_seed);
        let sub_kid = mncf::signature::key_id(&sub_vk);

        let cert_bytes = crate::kit_cert::issue_kit_cert(
            &root_seed,
            sub_vk,
            crate::kit_cert::DelegationRole::OfficialCatalog,
            vec!["0100000000ABC000".to_string()],
            Some("2026-01-01"),
            Some("2026-12-31"),
        )
        .unwrap();

        let profile_game = b"title\t0100000000ABC000\nengine\tue4\n";
        let profile_sha = compute_module_sha256([("profile/game.tsv", profile_game.as_slice())]);
        let kit_toml = format!(
            "format = \"pnk/1\"\nid = \"peanuts/0100000000abc000\"\ntitle_id = \"0100000000ABC000\"\n\
             name = \"Delegated Kit\"\nversion = \"1.0.0\"\n[abi]\ncore_api = 2\nmin_app = \"0.3.0\"\n\
             profile_schema = 8\nshader_chain = 2\n[game]\nprogram_id = \"0100000000ABC000\"\nengine = \"ue4\"\n\
             [capabilities]\ntyped_patches = true\n[modules]\nprofile = {{ sha256 = \"{profile_sha}\", impact = \"code\" }}\n"
        );
        let sig_bytes = sign_kit_toml(&sub_seed, kit_toml.as_bytes());
        let pnk_bytes = pnk::build_pnk_zip_with_cert(
            kit_toml.as_bytes(),
            Some(&sig_bytes),
            Some(&cert_bytes),
            &[("profile/game.tsv", profile_game.as_slice(), false)],
        )
        .unwrap();

        // Trusted root key at valid date promotes to Official tier.
        let root_map = std::collections::HashMap::from([(root_kid.clone(), root_vk)]);
        let ok_rep = verify_kit_bytes_with_options(
            &pnk_bytes,
            &VerifyOptions { root_keys: Some(&root_map), at_date: Some("2026-06-15"), ..VerifyOptions::default() },
        )
        .unwrap();
        assert!(ok_rep.ok, "errors: {:?}", ok_rep.errors);
        assert_eq!(ok_rep.trust_tier, "official");
        assert_eq!(ok_rep.signature.status, "verified");
        assert_eq!(ok_rep.signature.delegated_by_root.as_deref(), Some(root_kid.as_str()));
        assert_eq!(ok_rep.signature.delegation_role.as_deref(), Some("official_catalog"));
        let cert_rep = ok_rep.signature.certificate.as_ref().unwrap();
        assert_eq!(cert_rep.root_trusted, Some(true));
        assert_eq!(cert_rep.date_valid, Some(true));
        assert_eq!(cert_rep.delegated_key_id.as_deref(), Some(sub_kid.as_str()));

        // Without root key -> stays local_unsigned with certificate metadata populated.
        let unverified = verify_kit_bytes(&pnk_bytes, None, None).unwrap();
        assert!(unverified.ok);
        assert_eq!(unverified.trust_tier, "local_unsigned");
        assert_eq!(unverified.signature.certificate.as_ref().unwrap().root_trusted, None);

        // Expired date fails verification.
        let expired = verify_kit_bytes_with_options(
            &pnk_bytes,
            &VerifyOptions { root_keys: Some(&root_map), at_date: Some("2027-01-01"), ..VerifyOptions::default() },
        )
        .unwrap();
        assert!(!expired.ok);
        assert_eq!(expired.signature.status, "invalid");

        // Revoked delegated key fails with status = "revoked".
        let revoked = HashSet::from([sub_kid]);
        let rev_rep = verify_kit_bytes_with_options(
            &pnk_bytes,
            &VerifyOptions {
                root_keys: Some(&root_map),
                revoked_ids: Some(&revoked),
                at_date: Some("2026-06-15"),
                ..VerifyOptions::default()
            },
        )
        .unwrap();
        assert!(!rev_rep.ok);
        assert_eq!(rev_rep.signature.status, "revoked");
    }

    #[test]
    fn validates_shader_edits_and_shader_first_artifacts() {
        let profile_game = b"title\t0100000000ABC000\nengine\tcustom\n";
        let edits = b"\x01\x02\x03\x04";
        let edits_opt = b"\x05\x06\x07\x08";
        let first_ok = b"# startup shaders\nhash\n0123456789abcdef\n";
        let profile_sha = compute_module_sha256([("profile/game.tsv", profile_game.as_slice())]);
        let shaders_sha = compute_module_sha256([
            ("shaders/base/shader_edits.bin", edits.as_slice()),
            ("shaders/base/shader_edits_optional.bin", edits_opt.as_slice()),
            ("shaders/base/shader_first.tsv", first_ok.as_slice()),
        ]);
        let kit_toml = format!(
            "format = \"pnk/1\"\nid = \"peanuts/0100000000abc000\"\ntitle_id = \"0100000000ABC000\"\n\
             name = \"Shader Artifacts\"\nversion = \"1.0.0\"\n[abi]\ncore_api = 2\nmin_app = \"0.3.0\"\n\
             profile_schema = 8\nshader_chain = 2\nneeds = [\"nvn2.mesh\", \"nvn2.dlss\", \"kit.code_word\"]\n\
             [game]\nprogram_id = \"0100000000ABC000\"\nengine = \"custom\"\n\
             [capabilities]\nruntime_tuning = true\n\
             [modules]\nprofile = {{ sha256 = \"{profile_sha}\", impact = \"code\" }}\n\
             shaders = {{ sha256 = \"{shaders_sha}\", impact = \"shaders\" }}\n"
        );
        let good = write_stored(&[
            ("kit.toml", kit_toml.as_bytes()),
            ("profile/game.tsv", profile_game),
            ("shaders/base/shader_edits.bin", edits),
            ("shaders/base/shader_edits_optional.bin", edits_opt),
            ("shaders/base/shader_first.tsv", first_ok),
        ]);
        let rep = verify_kit_bytes(&good, None, None).unwrap();
        assert!(rep.ok, "errors: {:?}", rep.errors);
        assert_eq!(rep.abi.needs, vec!["nvn2.mesh", "nvn2.dlss", "kit.code_word"]);
        assert_eq!(rep.shader_artifacts.shader_edits, vec!["shaders/base/shader_edits.bin"]);
        assert_eq!(rep.shader_artifacts.shader_edits_optional, vec!["shaders/base/shader_edits_optional.bin"]);
        assert_eq!(rep.shader_artifacts.shader_first, vec!["shaders/base/shader_first.tsv"]);

        assert!(validate_shader_artifact("shaders/base/shader_edits.bin", b"").is_err());
        assert!(validate_shader_artifact("shaders/base/shader_first.tsv", b"not-hex\n").is_err());
    }

    #[test]
    fn verifies_runtime_arch_and_warns_without_arm32_need() {
        let make_kit = |needs: &str, arch: u16| {
            let rt = format!("format = \"pnk-runtime/1\"\n[engine]\nfamily = \"custom\"\n[metadata]\narch = {arch}\n");
            let profile_sha = compute_module_sha256([("profile/runtime.toml", rt.as_bytes())]);
            let kit_toml = format!(
                "format = \"pnk/1\"\nid = \"peanuts/0100000000abc000\"\ntitle_id = \"0100000000ABC000\"\n\
                 name = \"Arch Test\"\nversion = \"1.0.0\"\n[abi]\ncore_api = 2\nmin_app = \"0.3.0\"\n\
                 profile_schema = 8\nshader_chain = 2\nneeds = [{needs}]\n\
                 [game]\nprogram_id = \"0100000000ABC000\"\nengine = \"custom\"\n\
                 [capabilities]\nruntime_tuning = true\n\
                 [modules]\nprofile = {{ sha256 = \"{profile_sha}\", impact = \"code\" }}\n"
            );
            write_stored(&[("kit.toml", kit_toml.as_bytes()), ("profile/runtime.toml", rt.as_bytes())])
        };

        let warn_rep = verify_kit_bytes(&make_kit("", 32), None, None).unwrap();
        assert!(warn_rep.ok, "errors: {:?}", warn_rep.errors);
        assert_eq!(warn_rep.patches.runtime_arch, Some(32));
        assert!(warn_rep.warnings.iter().any(|w| w.contains("arch.arm32")), "{:?}", warn_rep.warnings);

        let ok_rep = verify_kit_bytes(&make_kit("\"arch.arm32\"", 32), None, None).unwrap();
        assert!(ok_rep.ok, "errors: {:?}", ok_rep.errors);
        assert_eq!(ok_rep.patches.runtime_arch, Some(32));
        assert!(!ok_rep.warnings.iter().any(|w| w.contains("arch.arm32")), "{:?}", ok_rep.warnings);

        let bad_rep = verify_kit_bytes(&make_kit("\"arch.arm32\"", 128), None, None).unwrap();
        assert!(!bad_rep.ok);
    }
}
