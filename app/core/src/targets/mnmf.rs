//! Mistel Native Mod Format (`.mnmf`, `mnmf/1`) target adapter.
//!
//! Packs a universal `MistelProject`'s `content/` recipes, optional `compat.toml`, and metadata
//! into a runtime-agnostic `mnmf/1` ZIP archive (uncompressed `mod.toml` at offset 0, `files.tsv`
//! second with per-entry SHA-256 + `expect` descriptors, followed by `content/` entries), and
//! verifies untrusted `.mnmf` archives without requiring Peanuts-specific `profile/` or `shaders/`.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use mncf::signature::{sha256_hex, TrustList};
use mncf::value::{Table, Value};
use mncf::zip::{Archive, Entry};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::content_patch::{recipe_layers, PatchLayer};
use crate::dump::inspect_dump;
use crate::error::{io_error, write_atomic, Error, Result};
use crate::project::{
    ensure_output_outside_project, is_forbidden_entry, is_hex, is_valid_rel_path, validate_project_tree,
    write_deterministic_zip, MAX_ARCHIVE_BYTES, MAX_ENTRIES, MAX_MANIFEST_BYTES, MAX_UNPACKED_BYTES,
};
use crate::targets::{
    ArtifactIdentity, TargetExporter, TargetInfo, TargetVerifier, UniversalExportReport, UniversalVerifyReport,
};

/// Mistel Native Mod Format `.mnmf` target adapter.
pub struct MnmfTarget;

impl MnmfTarget {
    pub fn target_info() -> TargetInfo {
        TargetInfo {
            id: "mnmf".to_string(),
            name: "Mistel Native Mod Format".to_string(),
            extension: "mnmf".to_string(),
            domain: "mod".to_string(),
            description: "Runtime-agnostic mod and content recipe archive (mnmf/1)".to_string(),
            can_export: true,
            can_verify: true,
        }
    }
}

/// One row declared in `files.tsv`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MnmfFileRecord {
    pub path: String,
    pub sha256: String,
    pub expect: String,
    pub status: String,
}

fn is_manifest_or_tsv(path: &str) -> bool {
    path.ends_with(".toml") || path.ends_with(".tsv")
}

fn detect_expect_label(rel_path: &str, bytes: &[u8]) -> Result<String> {
    if rel_path.ends_with(".toml") {
        let text = mncf::decode(bytes)?;
        let doc = mncf::parse_toml(&text)?;
        if let Some(fmt) = doc.get("format").and_then(Value::as_str) {
            return Ok(fmt.to_string());
        }
        return Ok("toml".to_string());
    }
    if rel_path.ends_with(".json") {
        return Ok("json".to_string());
    }
    if rel_path.ends_with(".ini") {
        return Ok("ini".to_string());
    }
    Ok("data".to_string())
}

/// Whether a content recipe goes into the `.mnmf`: mod-layer recipes do, kit recipes (kit_content, display, or no
/// layer at all) are the build kit's and stay out. A recipe that mixes both is refused, so it never lands half here.
fn content_recipe_belongs_to_mod(rel: &str, bytes: &[u8]) -> Result<bool> {
    let layers = recipe_layers(rel, bytes)?;
    let has_mod = layers.contains(&PatchLayer::Mod);
    if has_mod && layers.len() > 1 {
        return Err(Error::coded(
            "mod.kit_layer",
            format!("{rel}: mixes mod and kit layers; a .mnmf carries mod recipes only"),
        ));
    }
    Ok(has_mod)
}

/// Builds and self-verifies an unsigned `.mnmf` (`mnmf/1`) archive in memory from a project directory.
pub fn build_mnmf_bytes(project_dir: &Path) -> Result<(Vec<u8>, UniversalVerifyReport, usize, String)> {
    let tree = validate_project_tree(project_dir)?;
    let project_format = tree.project.source_format.as_str().to_string();
    let mod_toml = tree.project.to_mnmf_mod_toml();

    let mut payload_files: Vec<(&str, &[u8], String)> = Vec::new();
    for (rel, data) in &tree.files {
        if rel == "compat.toml" {
            let expect = detect_expect_label(rel, data)?;
            payload_files.push((rel.as_str(), data.as_slice(), expect));
        } else if rel.starts_with("content/") {
            if rel.ends_with(".toml") && !content_recipe_belongs_to_mod(rel, data)? {
                continue;
            }
            let expect = detect_expect_label(rel, data)?;
            payload_files.push((rel.as_str(), data.as_slice(), expect));
        }
    }
    payload_files.sort_by(|(a, _, _), (b, _, _)| a.as_bytes().cmp(b.as_bytes()));

    let mut files_tsv = String::from("path\tsha256\texpect\n");
    for (rel, data, expect) in &payload_files {
        let digest = sha256_hex(data);
        files_tsv.push_str(&format!("{rel}\t{digest}\t{expect}\n"));
    }
    if files_tsv.len() > MAX_MANIFEST_BYTES {
        return Err(Error::Value(format!(
            "generated files.tsv ({} bytes) exceeds limit of {MAX_MANIFEST_BYTES} bytes",
            files_tsv.len()
        )));
    }

    let mut ordered: Vec<(&str, &[u8], bool)> = Vec::with_capacity(payload_files.len() + 2);
    ordered.push(("mod.toml", &mod_toml, false));
    ordered.push(("files.tsv", files_tsv.as_bytes(), false));
    for (rel, data, _) in &payload_files {
        ordered.push((rel, data, true));
    }

    let entry_count = ordered.len();
    let archive_bytes = write_deterministic_zip(&ordered, MAX_ARCHIVE_BYTES)?;
    let verify_report = verify_mnmf_bytes(&archive_bytes, None, None)?;
    if !verify_report.ok {
        return Err(Error::Value(format!(
            "exported .mnmf failed self-verification: {}",
            verify_report.errors.join("; ")
        )));
    }
    Ok((archive_bytes, verify_report, entry_count, project_format))
}

fn read_checked_mnmf_entry(archive: &Archive<'_>, entry: &Entry, total_unpacked: &mut usize) -> Result<Vec<u8>> {
    if !entry.readable() {
        return Err(Error::Value(format!("{}: unsupported compression method or encrypted entry", entry.name)));
    }
    if entry.method == 0 && entry.compressed_size != entry.size {
        return Err(Error::Value(format!("{}: stored entry size mismatch", entry.name)));
    }
    let single_limit = if is_manifest_or_tsv(&entry.name) { MAX_MANIFEST_BYTES } else { MAX_UNPACKED_BYTES };
    if entry.size > single_limit as u64 {
        return Err(Error::Value(format!("{}: exceeds unpacked limit of {} bytes", entry.name, single_limit)));
    }
    let bytes = archive.read(entry, single_limit + 1).map_err(|e| Error::Value(format!("{}: {}", entry.name, e.0)))?;
    if bytes.len() > single_limit {
        return Err(Error::Value(format!("{}: exceeds unpacked limit of {} bytes", entry.name, single_limit)));
    }
    if bytes.len() as u64 != entry.size {
        return Err(Error::Value(format!("{}: unpacked size differs from central directory", entry.name)));
    }
    *total_unpacked =
        total_unpacked.checked_add(bytes.len()).ok_or_else(|| Error::Value("unpacked size overflow".into()))?;
    if *total_unpacked > MAX_UNPACKED_BYTES {
        return Err(Error::Value(format!("archive unpacked size exceeds {} bytes", MAX_UNPACKED_BYTES)));
    }
    Ok(bytes)
}

fn open_mnmf_container(data: &[u8]) -> Result<(BTreeMap<String, Vec<u8>>, bool)> {
    if data.len() > MAX_ARCHIVE_BYTES {
        return Err(Error::Value(format!("archive exceeds {MAX_ARCHIVE_BYTES} bytes")));
    }
    if !data.starts_with(b"PK\x03\x04") {
        return Err(Error::Value("archive must begin with local file header for mod.toml at offset 0".into()));
    }
    let archive = Archive::open(data).map_err(|e| Error::Value(e.0))?;
    if archive.entries.len() < 2 {
        return Err(Error::Value("mnmf archive must contain at least mod.toml and files.tsv".into()));
    }

    let first = &archive.entries[0];
    if first.name != "mod.toml" {
        return Err(Error::Value("mod.toml must be the first ZIP entry".into()));
    }
    if first.header_offset() != 0 {
        return Err(Error::Value("mod.toml local header must start at offset 0".into()));
    }
    if first.method != 0 || (first.flags & 1) != 0 {
        return Err(Error::Value("mod.toml must be stored uncompressed (method 0) and unencrypted".into()));
    }

    let second = &archive.entries[1];
    if second.name != "files.tsv" {
        return Err(Error::Value("files.tsv must be the second ZIP entry".into()));
    }
    if (second.flags & 1) != 0 {
        return Err(Error::Value("files.tsv must be unencrypted".into()));
    }

    let mut entries = BTreeMap::new();
    let mut seen_dirs = HashSet::new();
    let mut total_unpacked = 0usize;
    let mut file_count = 0usize;

    for e in &archive.entries {
        if e.name.ends_with('/') {
            if !is_valid_rel_path(&e.name, true) {
                return Err(Error::Value(format!("invalid directory path {:?}", e.name)));
            }
            if !seen_dirs.insert(e.name.clone()) {
                return Err(Error::Value(format!("duplicate directory entry {:?}", e.name)));
            }
            continue;
        }
        if !is_valid_rel_path(&e.name, false) {
            return Err(Error::Value(format!("invalid entry path {:?}", e.name)));
        }
        file_count += 1;
        if file_count > MAX_ENTRIES {
            return Err(Error::Value(format!("archive exceeds {MAX_ENTRIES} entries")));
        }
        if entries.contains_key(&e.name) {
            return Err(Error::Value(format!("duplicate entry {:?}", e.name)));
        }
        let bytes = read_checked_mnmf_entry(&archive, e, &mut total_unpacked)?;
        entries.insert(e.name.clone(), bytes);
    }

    Ok((entries, second.method == 0))
}

fn req_str_field<'a>(doc: &'a Table, key: &str, scope: &str) -> Result<&'a str> {
    match doc.get(key).and_then(Value::as_str) {
        Some(s) if !s.is_empty() => Ok(s),
        _ => Err(Error::Value(format!("{scope}.{key} must be a non-empty string"))),
    }
}

fn opt_str_field<'a>(doc: &'a Table, key: &str, scope: &str) -> Result<Option<&'a str>> {
    match doc.get(key) {
        None => Ok(None),
        Some(Value::Str(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(Error::Value(format!("{scope}.{key} must be a string"))),
    }
}

fn opt_str_list_field(doc: &Table, key: &str, scope: &str) -> Result<Vec<String>> {
    match doc.get(key) {
        None => Ok(Vec::new()),
        Some(v) => v.str_list().ok_or_else(|| Error::Value(format!("{scope}.{key} must be an array of strings"))),
    }
}

fn verify_files_tsv(entries: &BTreeMap<String, Vec<u8>>, errors: &mut Vec<String>) -> Vec<MnmfFileRecord> {
    let mut records = Vec::new();
    let Some(tsv_bytes) = entries.get("files.tsv") else {
        errors.push("files.tsv is missing".to_string());
        return records;
    };
    let tsv_text = match mncf::decode(tsv_bytes) {
        Ok(t) => t,
        Err(e) => {
            errors.push(format!("files.tsv: {e}"));
            return records;
        }
    };
    let trimmed = tsv_text.strip_suffix('\n').unwrap_or(&tsv_text);
    let mut lines = trimmed.split('\n');
    let Some(header) = lines.next() else {
        errors.push("files.tsv is empty (expected header `path\\tsha256\\texpect`)".to_string());
        return records;
    };
    if header != "path\tsha256\texpect" {
        errors.push(format!("files.tsv: invalid header {header:?} (expected \"path\\tsha256\\texpect\")"));
        return records;
    }

    let mut declared_paths = HashSet::new();
    for (idx, line) in lines.enumerate() {
        let line_no = idx + 2;
        if line.is_empty() {
            errors.push(format!("files.tsv:{line_no}: empty row is not allowed"));
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 3 {
            errors.push(format!("files.tsv:{line_no}: expected 3 tab-separated columns, got {}", cols.len()));
            continue;
        }
        let path = cols[0];
        let sha = cols[1];
        let expect = cols[2];

        if !is_valid_rel_path(path, false) || path == "mod.toml" || path == "files.tsv" {
            errors.push(format!("files.tsv:{line_no}: invalid entry path {path:?}"));
            continue;
        }
        if !declared_paths.insert(path.to_string()) {
            errors.push(format!("files.tsv:{line_no}: duplicate path {path:?}"));
            continue;
        }
        if !is_hex(sha, 64, 64, true) {
            errors.push(format!("files.tsv:{line_no}: sha256 for {path:?} must be 64 lower-case hex digits"));
            records.push(MnmfFileRecord {
                path: path.to_string(),
                sha256: sha.to_string(),
                expect: expect.to_string(),
                status: "invalid_digest".to_string(),
            });
            continue;
        }
        if expect.is_empty() {
            errors.push(format!("files.tsv:{line_no}: expect column for {path:?} must be non-empty"));
        }

        let Some(actual_bytes) = entries.get(path) else {
            errors.push(format!("files.tsv:{line_no}: entry {path:?} is missing from archive"));
            records.push(MnmfFileRecord {
                path: path.to_string(),
                sha256: sha.to_string(),
                expect: expect.to_string(),
                status: "missing".to_string(),
            });
            continue;
        };

        let computed = sha256_hex(actual_bytes);
        if computed != sha {
            errors.push(format!("digest: {path:?} SHA-256 mismatch (expected {sha}, got {computed})"));
            records.push(MnmfFileRecord {
                path: path.to_string(),
                sha256: sha.to_string(),
                expect: expect.to_string(),
                status: "mismatch".to_string(),
            });
            continue;
        }

        if expect == "mistel-content-patch/1" || expect == "toml" {
            match mncf::decode(actual_bytes).and_then(|t| mncf::parse_toml(&t)) {
                Ok(doc) => {
                    if expect == "mistel-content-patch/1"
                        && (doc.first_key() != Some("format")
                            || doc.get("format").and_then(Value::as_str) != Some("mistel-content-patch/1"))
                    {
                        errors.push(format!("{path}: expected format = \"mistel-content-patch/1\""));
                    }
                }
                Err(e) => errors.push(format!("{path}: {e}")),
            }
        }

        records.push(MnmfFileRecord {
            path: path.to_string(),
            sha256: sha.to_string(),
            expect: expect.to_string(),
            status: "ok".to_string(),
        });
    }

    for archive_path in entries.keys() {
        if archive_path == "mod.toml" || archive_path == "files.tsv" {
            continue;
        }
        if !declared_paths.contains(archive_path) {
            errors.push(format!("archive contains undeclared file {archive_path:?} missing from files.tsv"));
        }
    }

    records
}

/// Verifies an untrusted `.mnmf` (`mnmf/1`) archive in memory.
pub fn verify_mnmf_bytes(
    data: &[u8],
    dump_dir: Option<&Path>,
    _trust: Option<&TrustList>,
) -> Result<UniversalVerifyReport> {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    let (entries, files_tsv_stored) = match open_mnmf_container(data) {
        Ok(res) => res,
        Err(e) => {
            return Ok(UniversalVerifyReport {
                ok: false,
                artifact_kind: "mnmf".to_string(),
                target_id: "mnmf".to_string(),
                identity: ArtifactIdentity::default(),
                trust_tier: "local_unsigned".to_string(),
                capabilities: BTreeMap::new(),
                details: json!({ "archiveBytes": data.len() }),
                warnings,
                errors: vec![e.to_string()],
            });
        }
    };

    for path in entries.keys() {
        if is_forbidden_entry(path) {
            errors.push(format!("forbidden game file or key in archive: {path:?}"));
        }
    }

    let mut identity = ArtifactIdentity::default();
    let mut capabilities = BTreeMap::new();
    let mut game_json = serde_json::Value::Null;
    let mut builds_json = Vec::new();
    let mut kinds = Vec::new();
    let mut expected_tid: Option<String> = None;
    let mut build_main_ids: Vec<(String, String)> = Vec::new();

    if let Some(mod_bytes) = entries.get("mod.toml") {
        match mncf::decode(mod_bytes).and_then(|t| mncf::parse_toml(&t)) {
            Ok(doc) => {
                if doc.first_key() != Some("format") || doc.get("format").and_then(Value::as_str) != Some("mnmf/1") {
                    errors.push("mod.toml: `format = \"mnmf/1\"` must be the first key".to_string());
                }
                let id = req_str_field(&doc, "id", "mod").map_err(|e| errors.push(e.to_string())).ok();
                let name = req_str_field(&doc, "name", "mod").map_err(|e| errors.push(e.to_string())).ok();
                let version = req_str_field(&doc, "version", "mod").map_err(|e| errors.push(e.to_string())).ok();
                let title_id = match opt_str_field(&doc, "title_id", "mod") {
                    Ok(Some(tid)) => {
                        if !is_hex(tid, 16, 16, false) {
                            errors.push("mod.title_id must be 16 hexadecimal digits".to_string());
                        }
                        Some(tid.to_uppercase())
                    }
                    Ok(None) => None,
                    Err(e) => {
                        errors.push(e.to_string());
                        None
                    }
                };
                kinds = opt_str_list_field(&doc, "kinds", "mod")
                    .map_err(|e| errors.push(e.to_string()))
                    .unwrap_or_default();

                identity = ArtifactIdentity {
                    format: Some("mnmf/1".to_string()),
                    id: id.map(str::to_string),
                    title_id: title_id.clone(),
                    name: name.map(str::to_string),
                    version: version.map(str::to_string),
                    authors: opt_str_list_field(&doc, "authors", "mod").unwrap_or_default(),
                    license: opt_str_field(&doc, "license", "mod").ok().flatten().map(str::to_string),
                    source: opt_str_field(&doc, "source", "mod").ok().flatten().map(str::to_string),
                    summary: opt_str_field(&doc, "summary", "mod").ok().flatten().map(str::to_string),
                };

                match doc.get("game").and_then(Value::as_table) {
                    Some(game_tbl) => {
                        let platform =
                            req_str_field(game_tbl, "platform", "game").map_err(|e| errors.push(e.to_string())).ok();
                        let program_id =
                            req_str_field(game_tbl, "program_id", "game").map_err(|e| errors.push(e.to_string())).ok();
                        if let Some(pid) = program_id {
                            if !is_hex(pid, 16, 16, false) {
                                errors.push("game.program_id must be 16 hexadecimal digits".to_string());
                            } else if let Some(ref tid) = title_id {
                                if !pid.eq_ignore_ascii_case(tid) {
                                    errors.push("game.program_id must match mod.title_id".to_string());
                                }
                            }
                            expected_tid = Some(pid.to_uppercase());
                            if identity.title_id.is_none() {
                                identity.title_id = expected_tid.clone();
                            }
                        }
                        let engine = opt_str_field(game_tbl, "engine", "game").ok().flatten();
                        let category = opt_str_field(game_tbl, "category", "game").ok().flatten();
                        let romfs_marker = opt_str_field(game_tbl, "romfs_marker", "game").ok().flatten();
                        game_json = json!({
                            "platform": platform,
                            "programId": program_id.map(str::to_uppercase),
                            "engine": engine,
                            "category": category,
                            "romfsMarker": romfs_marker,
                        });
                    }
                    None => errors.push("mod.toml: [game] table is required".to_string()),
                }

                if let Some(builds_val) = doc.get("builds") {
                    match builds_val.as_table() {
                        Some(builds_tbl) => {
                            for (ver, val) in builds_tbl.iter() {
                                if ver.is_empty() {
                                    errors.push("mod.toml: build version key cannot be empty".to_string());
                                    continue;
                                }
                                let Some(bt) = val.as_table() else {
                                    errors.push(format!("mod.toml: builds.{ver:?} must be a table"));
                                    continue;
                                };
                                let main = req_str_field(bt, "main", &format!("builds.{ver}"))
                                    .map_err(|e| errors.push(e.to_string()))
                                    .ok();
                                if let Some(m) = main {
                                    if !is_hex(m, 1, 64, false) {
                                        errors.push(format!("builds.{ver}.main must be 1..64 hex digits"));
                                    } else {
                                        build_main_ids.push((ver.to_string(), m.to_string()));
                                    }
                                }
                                let status = opt_str_field(bt, "status", &format!("builds.{ver}"))
                                    .ok()
                                    .flatten()
                                    .unwrap_or("supported");
                                if !matches!(status, "verified" | "supported" | "experimental" | "untested") {
                                    errors.push(format!("builds.{ver}.status: unknown status {status:?}"));
                                }
                                let sdk = opt_str_field(bt, "sdk", &format!("builds.{ver}")).ok().flatten();
                                if let Some(s) = sdk {
                                    if !is_hex(s, 1, 64, false) {
                                        errors.push(format!("builds.{ver}.sdk must be 1..64 hex digits"));
                                    }
                                }
                                builds_json.push(json!({
                                    "version": ver,
                                    "main": main,
                                    "sdk": sdk,
                                    "status": status,
                                }));
                            }
                        }
                        None => errors.push("mod.toml: [builds] must be a table".to_string()),
                    }
                }

                if let Some(cap_tbl) = doc.get("capabilities").and_then(Value::as_table) {
                    for (k, v) in cap_tbl.iter() {
                        if let Some(b) = v.as_bool() {
                            capabilities.insert(k.to_string(), b);
                        }
                    }
                }
            }
            Err(e) => errors.push(format!("mod.toml: {e}")),
        }
    }

    let files = verify_files_tsv(&entries, &mut errors);

    let mut dump_match = serde_json::Value::Null;
    if let Some(dump_path) = dump_dir {
        let dump = inspect_dump(dump_path)?;
        let title_id_matches = match (expected_tid.as_deref(), dump.title_id.as_deref()) {
            (Some(a), Some(b)) => {
                let m = a.eq_ignore_ascii_case(b);
                if !m {
                    errors.push(format!("dump title ID {b} does not match mod title ID {a}"));
                }
                Some(m)
            }
            _ => None,
        };
        let dump_bid = dump.main_build_id_16.clone().or(dump.main_build_id_32.clone());
        let matched_build_version = dump_bid.as_deref().and_then(|bid| {
            build_main_ids
                .iter()
                .find(|(_, m)| {
                    m.eq_ignore_ascii_case(bid) || bid.to_ascii_lowercase().starts_with(&m.to_ascii_lowercase())
                })
                .map(|(ver, _)| ver.clone())
        });
        if matched_build_version.is_none() && !build_main_ids.is_empty() {
            warnings.push("dump main build ID does not match any entry in [builds]".to_string());
        }
        dump_match = json!({
            "dumpPath": dump_path.display().to_string(),
            "dumpTitleId": dump.title_id,
            "titleIdMatches": title_id_matches,
            "dumpMainBuildId": dump_bid,
            "matchedBuildVersion": matched_build_version,
        });
    }

    let total_unpacked: usize = entries.values().map(Vec::len).sum();
    Ok(UniversalVerifyReport {
        ok: errors.is_empty(),
        artifact_kind: "mnmf".to_string(),
        target_id: "mnmf".to_string(),
        identity,
        trust_tier: "local_unsigned".to_string(),
        capabilities,
        details: json!({
            "container": {
                "archiveBytes": data.len(),
                "entryCount": entries.len(),
                "totalUnpackedBytes": total_unpacked,
                "modTomlOffsetZero": true,
                "modTomlStored": true,
                "filesTsvStored": files_tsv_stored,
            },
            "kinds": kinds,
            "game": game_json,
            "builds": builds_json,
            "files": files,
            "dumpMatch": dump_match,
        }),
        warnings,
        errors,
    })
}

impl TargetExporter for MnmfTarget {
    fn info(&self) -> TargetInfo {
        Self::target_info()
    }

    fn export(&self, project_dir: &Path, output_path: &Path, dry_run: bool) -> Result<UniversalExportReport> {
        if !dry_run {
            ensure_output_outside_project(project_dir, output_path)?;
        }
        let (bytes, verify_report, entry_count, project_format) = build_mnmf_bytes(project_dir)?;
        let archive_bytes = bytes.len();

        if !dry_run {
            if let Some(parent) = output_path.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
                }
            }
            write_atomic(output_path, &bytes)?;
        }

        let details = json!({
            "files": verify_report.details.get("files").cloned().unwrap_or(json!([])),
            "kinds": verify_report.details.get("kinds").cloned().unwrap_or(json!([])),
        });

        Ok(UniversalExportReport {
            ok: true,
            target_id: "mnmf".to_string(),
            extension: "mnmf".to_string(),
            project_format,
            project_dir: project_dir.display().to_string(),
            output_path: output_path.display().to_string(),
            dry_run,
            written: !dry_run,
            signed: false,
            archive_bytes,
            entry_count,
            verify_report,
            details,
        })
    }
}

impl TargetVerifier for MnmfTarget {
    fn info(&self) -> TargetInfo {
        Self::target_info()
    }

    fn can_verify_bytes(&self, path: &Path, _bytes: &[u8]) -> bool {
        path.extension().and_then(|e| e.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("mnmf"))
    }

    fn verify_bytes(
        &self,
        bytes: &[u8],
        dump_dir: Option<&Path>,
        trust: Option<&TrustList>,
    ) -> Result<UniversalVerifyReport> {
        verify_mnmf_bytes(bytes, dump_dir, trust)
    }
}
