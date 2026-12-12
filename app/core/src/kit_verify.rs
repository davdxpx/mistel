//! Read-only `.pnk` v1 (Peanuts Native Kit) archive verifier.
//!
//! Aligns with the `pnk/1` container and manifest draft specification (`01-pnk-format.md`):
//! - Offset-0 uncompressed `kit.toml` (`method == 0`)
//! - Strict path validation and size limits (64 MiB archive, 256 MiB unpacked, 16 MiB manifest/TSV)
//! - Zero-game-data guardrail (refuses console binaries, RomFS dumps, keys, `.nup`)
//! - Per-module canonical SHA-256 verification against `[modules]`
//! - `kit.sig` and `compat.toml` inspection, plus optional local dump compatibility match
//!
//! Once the MIT-licensed `pnk` format crate lands from `ag-pnk-format`, container and manifest parsing
//! here can delegate directly to `pnk` while keeping `mistel-core`'s dump comparison and report types.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use mncf::signature::{self, sha256_hex, TrustList};
use mncf::value::Value;
use mncf::zip::{Archive, Entry};
use serde::{Deserialize, Serialize};

use crate::dump::inspect_dump;
use crate::error::{read, Error, Result};

/// Maximum compressed `.pnk` archive size (64 MiB).
pub const MAX_PNK_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum total unpacked bytes across all `.pnk` entries (256 MiB).
pub const MAX_PNK_UNPACKED_BYTES: usize = 256 * 1024 * 1024;
/// Maximum size of a single manifest or TSV file (16 MiB).
pub const MAX_PNK_MANIFEST_BYTES: usize = 16 * 1024 * 1024;
/// Maximum ZIP entry count in a `.pnk` archive.
pub const MAX_PNK_ENTRIES: usize = 4096;
/// Maximum ZIP entry path byte length.
pub const MAX_PNK_PATH_BYTES: usize = 512;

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
    pub authors: Vec<String>,
    pub license: Option<String>,
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AbiInfo {
    pub present: bool,
    pub core_api: Option<i64>,
    pub min_app: Option<String>,
    pub profile_schema: Option<i64>,
    pub shader_chain: Option<i64>,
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
    /// `unsigned`, `present`, `verified`, `unknown-key`, `invalid`, or `revoked`.
    pub status: String,
    pub signers: Vec<String>,
    pub key_ids: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompatSummary {
    pub present: bool,
    pub format: Option<String>,
    pub status: Option<String>,
    pub confidence: Option<String>,
    pub tested_versions: Vec<String>,
    pub recommended_version: Option<String>,
    pub summary: Option<String>,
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
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KitVerifyReport {
    pub ok: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub container: ContainerReport,
    pub identity: KitIdentity,
    pub abi: AbiInfo,
    pub game: GameInfo,
    pub capabilities_present: bool,
    pub capabilities: BTreeMap<String, bool>,
    pub builds: Vec<BuildEntry>,
    pub modules: Vec<ModuleCheck>,
    pub signature: SignatureCheck,
    pub compat: CompatSummary,
    pub dump_match: Option<DumpMatchReport>,
}

/// Validates a `.pnk` ZIP entry path per `pnk/1` container rules.
pub fn valid_pnk_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PNK_PATH_BYTES
        && !path.starts_with('/')
        && !path.contains('\\')
        && path.split('/').all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

/// Rejects game binaries, RomFS dumps, keys, and `.nup` files inside `.pnk` archives.
pub fn is_forbidden_pnk_entry(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let file_name = lower.rsplit('/').next().unwrap_or(&lower);
    if matches!(file_name, "prod.keys" | "title.keys" | "dev.keys" | "main.npdm") {
        return true;
    }
    const BAD_EXTS: [&str; 14] = [
        ".nsp",
        ".nsz",
        ".xci",
        ".xcz",
        ".nca",
        ".ncz",
        ".nso",
        ".nro",
        ".nup",
        ".keys",
        ".key",
        ".pem",
        ".p12",
        ".minisign",
    ];
    BAD_EXTS.iter().any(|ext| lower.ends_with(ext))
}

/// Computes the canonical SHA-256 digest of a module's `(path, bytes)` entries.
///
/// Aligns with `pnk/1` canonical sorted file list hashing: entries are sorted lexicographically by
/// archive path and each contributes `"<path>\0<file_sha256_hex>\n"` to the module digest input.
pub fn compute_module_sha256<'a, I>(entries: I) -> String
where
    I: IntoIterator<Item = (&'a str, &'a [u8])>,
{
    let mut items: Vec<(&str, &[u8])> = entries.into_iter().collect();
    items.sort_by(|a, b| a.0.cmp(b.0));
    let mut canonical = Vec::new();
    for (path, data) in items {
        canonical.extend_from_slice(path.as_bytes());
        canonical.push(0);
        canonical.extend_from_slice(sha256_hex(data).as_bytes());
        canonical.push(b'\n');
    }
    sha256_hex(&canonical)
}

fn decode_utf8_lf(data: &[u8], name: &str) -> std::result::Result<String, String> {
    if data.starts_with(b"\xEF\xBB\xBF") {
        return Err(format!("{name} starts with a UTF-8 byte order mark"));
    }
    let text = std::str::from_utf8(data).map_err(|_| format!("{name} is not valid UTF-8"))?;
    if text.contains('\r') {
        return Err(format!("{name} uses CR line endings; LF only is required"));
    }
    Ok(text.to_string())
}

fn str_list(val: Option<&Value>) -> Vec<String> {
    val.and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn read_pnk_entry(archive: &Archive, entry: &Entry, budget: &mut usize) -> std::result::Result<Vec<u8>, String> {
    if entry.flags & 1 != 0 {
        return Err(format!("{}: encrypted entries are forbidden", entry.name));
    }
    if entry.method == 93 {
        return Err(format!("{}: zstd compression (method 93) is not supported yet in this verifier", entry.name));
    }
    if !entry.readable() {
        return Err(format!("{}: unsupported compression method {}", entry.name, entry.method));
    }
    let is_manifest_or_tsv = entry.name.ends_with(".toml") || entry.name.ends_with(".tsv");
    let per_file_limit = if is_manifest_or_tsv { MAX_PNK_MANIFEST_BYTES } else { MAX_PNK_UNPACKED_BYTES };
    if entry.size > per_file_limit as u64 {
        return Err(format!("{}: unpacked size exceeds {} bytes limit", entry.name, per_file_limit));
    }
    let data = archive.read(entry, per_file_limit + 1).map_err(|e| format!("{}: {}", entry.name, e.0))?;
    if data.len() > per_file_limit {
        return Err(format!("{}: unpacked size exceeds {} bytes limit", entry.name, per_file_limit));
    }
    *budget = budget.saturating_add(data.len());
    if *budget > MAX_PNK_UNPACKED_BYTES {
        return Err(format!("archive unpacked total exceeds {MAX_PNK_UNPACKED_BYTES} bytes"));
    }
    Ok(data)
}

fn module_bucket(path: &str) -> Option<&str> {
    if path == "compat.toml" {
        return Some("compat");
    }
    let (top, _) = path.split_once('/')?;
    match top {
        "profile" | "shaders" | "seeds" | "display" | "presets" | "ux" | "content" | "mods" | "readers" => Some(top),
        _ => None,
    }
}

fn build_id_matches(declared: &str, dump_short: Option<&str>, dump_16: Option<&str>, dump_32: Option<&str>) -> bool {
    let decl = declared.trim();
    if decl.is_empty() {
        return false;
    }
    for candidate in [dump_short, dump_16, dump_32].into_iter().flatten() {
        if decl.eq_ignore_ascii_case(candidate) {
            return true;
        }
        if candidate.len() >= 16
            && decl.len() >= 16
            && (candidate.to_ascii_uppercase().starts_with(&decl.to_ascii_uppercase())
                || decl.to_ascii_uppercase().starts_with(&candidate.to_ascii_uppercase()))
        {
            return true;
        }
    }
    false
}

/// Verifies a `.pnk` file on disk, optionally checking compatibility against a local dump folder.
pub fn verify_kit_file(path: &Path, dump_dir: Option<&Path>, trust: Option<&TrustList>) -> Result<KitVerifyReport> {
    let meta = std::fs::metadata(path).map_err(|e| crate::error::io_error(path, &e))?;
    if meta.len() > MAX_PNK_ARCHIVE_BYTES {
        return Err(Error::Value(format!(
            "{} exceeds the {} byte maximum .pnk archive size",
            path.display(),
            MAX_PNK_ARCHIVE_BYTES
        )));
    }
    let bytes = read(path)?;
    verify_kit_bytes(&bytes, dump_dir, trust)
}

/// Verifies `.pnk` bytes in memory, optionally checking compatibility against a local dump folder.
pub fn verify_kit_bytes(data: &[u8], dump_dir: Option<&Path>, trust: Option<&TrustList>) -> Result<KitVerifyReport> {
    let mut report = KitVerifyReport::default();
    report.container.archive_bytes = data.len();

    if (data.len() as u64) > MAX_PNK_ARCHIVE_BYTES {
        report.errors.push(format!("archive size {} exceeds {MAX_PNK_ARCHIVE_BYTES} bytes", data.len()));
        return Ok(report);
    }

    let archive = match Archive::open(data) {
        Ok(a) => a,
        Err(e) => {
            report.errors.push(format!("invalid ZIP archive: {}", e.0));
            return Ok(report);
        }
    };

    let files: Vec<&Entry> = archive.entries.iter().filter(|e| !e.name.ends_with('/')).collect();
    report.container.entry_count = files.len();
    if files.len() > MAX_PNK_ENTRIES {
        report.errors.push(format!("archive has {} entries (max {MAX_PNK_ENTRIES})", files.len()));
        return Ok(report);
    }

    let mut seen = HashSet::new();
    let mut budget = 0usize;
    let mut contents: BTreeMap<String, Vec<u8>> = BTreeMap::new();

    for (idx, entry) in files.iter().enumerate() {
        if !valid_pnk_path(&entry.name) {
            report.errors.push(format!("invalid archive path {:?}", entry.name));
            continue;
        }
        if !seen.insert(entry.name.as_str()) {
            report.errors.push(format!("duplicate archive entry {:?}", entry.name));
            continue;
        }
        if is_forbidden_pnk_entry(&entry.name) {
            report.errors.push(format!("forbidden game file or key in archive: {:?}", entry.name));
            continue;
        }
        if idx == 0 && entry.name == "kit.toml" {
            report.container.kit_toml_offset_zero = entry.header_offset() == 0;
            report.container.kit_toml_stored = entry.method == 0;
        }
        match read_pnk_entry(&archive, entry, &mut budget) {
            Ok(bytes) => {
                contents.insert(entry.name.clone(), bytes);
            }
            Err(e) => report.errors.push(e),
        }
    }
    report.container.total_unpacked_bytes = budget;

    if let Some(first) = files.first() {
        if first.name != "kit.toml" {
            report.errors.push(format!("kit.toml must be the first ZIP entry (found {:?} first)", first.name));
        } else {
            if first.header_offset() != 0 {
                report.errors.push(format!(
                    "kit.toml local header must be at offset 0 (found offset {})",
                    first.header_offset()
                ));
            }
            if first.method != 0 {
                report
                    .errors
                    .push(format!("kit.toml must be stored uncompressed (method 0, found method {})", first.method));
            }
        }
    } else {
        report.errors.push("archive contains no files".to_string());
        return Ok(report);
    }

    // Inspect kit.sig placement & signature status.
    if let Some((sig_idx, sig_entry)) = files.iter().enumerate().find(|(_, e)| e.name == "kit.sig") {
        report.container.has_signature = true;
        report.container.signature_stored = sig_entry.method == 0;
        report.signature.present = true;
        report.signature.second_entry = sig_idx == 1;
        report.signature.stored_uncompressed = sig_entry.method == 0;
        if sig_idx != 1 {
            report.warnings.push("kit.sig should be the second ZIP entry".to_string());
        }
        if sig_entry.method != 0 {
            report.errors.push(format!("kit.sig must be stored uncompressed (method 0, found {})", sig_entry.method));
        }
        if let (Some(kit_bytes), Some(sig_bytes)) = (contents.get("kit.toml"), contents.get("kit.sig")) {
            let trimmed = String::from_utf8_lossy(sig_bytes);
            if trimmed.contains("# mncf-signature:") {
                let mut combined = kit_bytes.clone();
                if !combined.ends_with(b"\n") {
                    combined.push(b'\n');
                }
                combined.extend_from_slice(sig_bytes);
                let sig_res = signature::check(&combined, trust, &[]);
                report.signature.status = sig_res.result;
                report.signature.signers = sig_res.signers;
                report.signature.key_ids = sig_res.key_ids;
                if report.signature.status == "invalid" || report.signature.status == "revoked" {
                    report.errors.push(format!("kit.sig verification failed ({})", report.signature.status));
                }
            } else {
                report.signature.status = if sig_bytes.is_empty() {
                    report.errors.push("kit.sig is empty".to_string());
                    "invalid".to_string()
                } else {
                    "present".to_string()
                };
            }
        }
    } else {
        report.signature.status = "unsigned".to_string();
    }

    // Parse kit.toml.
    let Some(kit_bytes) = contents.get("kit.toml") else {
        if !report.errors.iter().any(|e| e.contains("kit.toml")) {
            report.errors.push("missing kit.toml".to_string());
        }
        return Ok(report);
    };

    let kit_table = match decode_utf8_lf(kit_bytes, "kit.toml")
        .and_then(|s| mncf::toml::parse(&s).map_err(|e| format!("kit.toml TOML parse error: {}", e.0)))
    {
        Ok(t) => t,
        Err(e) => {
            report.errors.push(e);
            return Ok(report);
        }
    };

    if kit_table.first_key() != Some("format") {
        report.errors.push("kit.toml must have `format` as its first key".to_string());
    }
    report.identity.format = kit_table.get("format").and_then(Value::as_str).map(str::to_string);
    if report.identity.format.as_deref() != Some("pnk/1") {
        report.errors.push(format!("kit.toml format must be \"pnk/1\" (found {:?})", report.identity.format));
    }

    report.identity.id = kit_table.get("id").and_then(Value::as_str).map(str::to_string);
    report.identity.title_id = kit_table.get("title_id").and_then(Value::as_str).map(str::to_uppercase);
    report.identity.name = kit_table.get("name").and_then(Value::as_str).map(str::to_string);
    report.identity.version = kit_table.get("version").and_then(Value::as_str).map(str::to_string);
    report.identity.authors = str_list(kit_table.get("authors"));
    report.identity.license = kit_table.get("license").and_then(Value::as_str).map(str::to_string);
    report.identity.summary = kit_table.get("summary").and_then(Value::as_str).map(str::to_string);

    if report.identity.title_id.is_none() {
        report.errors.push("kit.toml is missing `title_id`".to_string());
    }
    if report.identity.name.is_none() {
        report.errors.push("kit.toml is missing `name`".to_string());
    }

    // [abi]
    if let Some(abi) = kit_table.get("abi").and_then(Value::as_table) {
        report.abi.present = true;
        report.abi.core_api = abi.get("core_api").and_then(Value::as_int).and_then(|v| i64::try_from(v).ok());
        report.abi.min_app = abi.get("min_app").and_then(Value::as_str).map(str::to_string);
        report.abi.profile_schema =
            abi.get("profile_schema").and_then(Value::as_int).and_then(|v| i64::try_from(v).ok());
        report.abi.shader_chain = abi.get("shader_chain").and_then(Value::as_int).and_then(|v| i64::try_from(v).ok());
        if report.abi.core_api.is_none() {
            report.errors.push("[abi] is missing integer `core_api`".to_string());
        }
    } else {
        report.errors.push("kit.toml is missing required [abi] table".to_string());
    }

    // [game]
    if let Some(game) = kit_table.get("game").and_then(Value::as_table) {
        report.game.present = true;
        report.game.program_id = game.get("program_id").and_then(Value::as_str).map(str::to_uppercase);
        report.game.engine = game.get("engine").and_then(Value::as_str).map(str::to_string);
        report.game.category = game.get("category").and_then(Value::as_str).map(str::to_string);
        report.game.romfs_marker = game.get("romfs_marker").and_then(Value::as_str).map(str::to_string);
    } else {
        report.errors.push("kit.toml is missing required [game] table".to_string());
    }

    // [capabilities]
    if let Some(caps) = kit_table.get("capabilities").and_then(Value::as_table) {
        report.capabilities_present = true;
        for (k, v) in caps.iter() {
            if let Some(b) = v.as_bool() {
                report.capabilities.insert(k.to_string(), b);
            } else {
                report.errors.push(format!("[capabilities].{k} must be a boolean"));
            }
        }
    } else {
        report.errors.push("kit.toml is missing required [capabilities] table".to_string());
    }

    // Check capability consistency against profile/patches.toml when present.
    if let Some(patches_bytes) = contents.get("profile/patches.toml") {
        if let Ok(patches_text) = decode_utf8_lf(patches_bytes, "profile/patches.toml") {
            if let Ok(patches_doc) = mncf::toml::parse(&patches_text) {
                let raw_allowed = report.capabilities.get("raw_code_cuts").copied().unwrap_or(false);
                let has_raw_cuts = patches_doc.get("raw_cut").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
                if has_raw_cuts && !raw_allowed {
                    report.errors.push(
                        "profile/patches.toml contains [[raw_cut]] but capabilities.raw_code_cuts is false".to_string(),
                    );
                }
            }
        }
    }

    // [builds]
    if let Some(builds) = kit_table.get("builds").and_then(Value::as_table) {
        for (ver, val) in builds.iter() {
            let Some(bt) = val.as_table() else {
                report.errors.push(format!("[builds.{ver:?}] must be a table"));
                continue;
            };
            report.builds.push(BuildEntry {
                version: ver.to_string(),
                main: bt.get("main").and_then(Value::as_str).map(str::to_string),
                sdk: bt.get("sdk").and_then(Value::as_str).map(str::to_string),
                status: bt.get("status").and_then(Value::as_str).map(str::to_string),
                shaders: bt.get("shaders").and_then(Value::as_str).map(str::to_string),
            });
        }
    }

    // Group archive contents by module and compute SHA-256 digests.
    let mut by_module: BTreeMap<String, Vec<(&str, &[u8])>> = BTreeMap::new();
    for (path, bytes) in &contents {
        if let Some(bucket) = module_bucket(path) {
            by_module.entry(bucket.to_string()).or_default().push((path.as_str(), bytes.as_slice()));
        }
    }

    let mut checked_modules = HashSet::new();
    if let Some(modules) = kit_table.get("modules").and_then(Value::as_table) {
        for (mod_name, val) in modules.iter() {
            checked_modules.insert(mod_name.to_string());
            let Some(mt) = val.as_table() else {
                report.errors.push(format!("[modules].{mod_name} must be a table"));
                continue;
            };
            let declared = mt.get("sha256").and_then(Value::as_str).map(str::to_string);
            let impact = mt.get("impact").and_then(Value::as_str).map(str::to_string);
            let entries = by_module.get(mod_name);
            let file_count = entries.map_or(0, Vec::len);
            let computed = entries.map(|list| compute_module_sha256(list.iter().copied()));
            let status = match (&declared, &computed) {
                (Some(d), Some(c)) if d.eq_ignore_ascii_case(c) => "ok".to_string(),
                (Some(_), Some(_)) => {
                    report.errors.push(format!("module {mod_name:?} SHA-256 mismatch"));
                    "mismatch".to_string()
                }
                (Some(_), None) => {
                    report.errors.push(format!("module {mod_name:?} declared in [modules] has no files in archive"));
                    "missing".to_string()
                }
                (None, _) => {
                    report.errors.push(format!("[modules].{mod_name} is missing sha256"));
                    "missing".to_string()
                }
            };
            report.modules.push(ModuleCheck {
                name: mod_name.to_string(),
                declared_sha256: declared,
                computed_sha256: computed,
                impact,
                file_count,
                status,
            });
        }
    } else {
        report.errors.push("kit.toml is missing required [modules] table".to_string());
    }

    for (mod_name, entries) in &by_module {
        if !checked_modules.contains(mod_name) {
            let computed = compute_module_sha256(entries.iter().copied());
            report.warnings.push(format!("module {mod_name:?} has files in archive but no [modules] entry"));
            report.modules.push(ModuleCheck {
                name: mod_name.clone(),
                declared_sha256: None,
                computed_sha256: Some(computed),
                impact: None,
                file_count: entries.len(),
                status: "undeclared".to_string(),
            });
        }
    }

    // Inspect compat.toml if present.
    if let Some(compat_bytes) = contents.get("compat.toml") {
        report.container.has_compat = true;
        report.compat.present = true;
        match decode_utf8_lf(compat_bytes, "compat.toml")
            .and_then(|s| mncf::toml::parse(&s).map_err(|e| format!("compat.toml TOML parse error: {}", e.0)))
        {
            Ok(doc) => {
                report.compat.format = doc.get("format").and_then(Value::as_str).map(str::to_string);
                if report.compat.format.as_deref() != Some("pnk-compat/1") {
                    report
                        .warnings
                        .push(format!("compat.toml format is {:?}, expected \"pnk-compat/1\"", report.compat.format));
                }
                if let Some(overall) = doc.get("overall").and_then(Value::as_table) {
                    report.compat.status = overall.get("status").and_then(Value::as_str).map(str::to_string);
                    report.compat.confidence = overall.get("confidence").and_then(Value::as_str).map(str::to_string);
                    report.compat.tested_versions = str_list(overall.get("tested_versions"));
                    report.compat.recommended_version =
                        overall.get("recommended_version").and_then(Value::as_str).map(str::to_string);
                    report.compat.summary = overall.get("summary").and_then(Value::as_str).map(str::to_string);
                }
            }
            Err(e) => report.errors.push(e),
        }
    }

    // Optional dump comparison.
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
        let matched_build_version = report
            .builds
            .iter()
            .find(|b| {
                b.main.as_deref().is_some_and(|m| {
                    build_id_matches(
                        m,
                        dump.main_build_id_short.as_deref(),
                        dump.main_build_id_16.as_deref(),
                        dump.main_build_id_32.as_deref(),
                    )
                })
            })
            .map(|b| b.version.clone());
        if matched_build_version.is_none() && !report.builds.is_empty() {
            report.warnings.push("dump main build ID does not match any entry in [builds]".to_string());
        }
        let romfs_marker_found = report.game.romfs_marker.as_deref().map(|marker| {
            let p = dump_path.join("romfs").join(marker);
            p.exists()
        });
        if romfs_marker_found == Some(false) {
            report.warnings.push(format!(
                "expected romfs marker {:?} was not found in dump",
                report.game.romfs_marker.as_deref().unwrap_or("")
            ));
        }

        report.dump_match = Some(DumpMatchReport {
            dump_path: dump_path.display().to_string(),
            dump_title_id: dump.title_id,
            title_id_matches,
            dump_main_build_id: dump.main_build_id_16.or(dump.main_build_id_short),
            matched_build_version,
            romfs_marker_found,
        });
    }

    report.ok = report.errors.is_empty();
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mncf::zip::write_stored;

    fn sample_pnk(tamper_profile: bool) -> Vec<u8> {
        let profile_game = b"title\t0100000000ABC000\nengine\tue4\n";
        let profile_patches = b"format = \"patch-ops/1\"\n";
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
             profile_schema = 7\n\
             shader_chain = 1\n\n\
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

        write_stored(&[
            ("kit.toml", kit_toml.as_bytes()),
            ("compat.toml", compat_toml),
            ("profile/game.tsv", actual_game),
            ("profile/patches.toml", profile_patches),
        ])
    }

    #[test]
    fn verifies_valid_pnk_and_detects_tampering() {
        let valid = sample_pnk(false);
        let report = verify_kit_bytes(&valid, None, None).unwrap();
        assert!(report.ok, "errors: {:?}", report.errors);
        assert!(report.container.kit_toml_offset_zero);
        assert!(report.container.kit_toml_stored);
        assert_eq!(report.identity.title_id.as_deref(), Some("0100000000ABC000"));
        assert_eq!(report.abi.core_api, Some(2));
        assert_eq!(report.game.engine.as_deref(), Some("ue4"));
        assert_eq!(report.capabilities.get("typed_patches"), Some(&true));
        assert_eq!(report.capabilities.get("raw_code_cuts"), Some(&false));
        assert_eq!(report.compat.status.as_deref(), Some("playable"));
        assert!(report.modules.iter().all(|m| m.status == "ok"));

        let tampered = sample_pnk(true);
        let bad = verify_kit_bytes(&tampered, None, None).unwrap();
        assert!(!bad.ok);
        assert!(bad.errors.iter().any(|e| e.contains("SHA-256 mismatch")));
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

        let with_keys = write_stored(&[
            ("kit.toml", b"format = \"pnk/1\"\ntitle_id = \"0100000000ABC000\"\nname = \"X\"\n"),
            ("profile/prod.keys", b"secret"),
        ]);
        let r2 = verify_kit_bytes(&with_keys, None, None).unwrap();
        assert!(!r2.ok);
        assert!(r2.errors.iter().any(|e| e.contains("forbidden")));
    }
}
