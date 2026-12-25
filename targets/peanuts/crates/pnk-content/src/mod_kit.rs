// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx

//! Parser and validator for `mod.toml` (`pnk-mod/1`) and `.port/port.tsv` update/rollback manifests.
//!
//! Mod kits are strictly data-only (`romfs_only = true`). Code files, ExeFS overlays, Skyline
//! plugins, and path traversal segments are rejected unconditionally.

use pnk_format::{validate_zero_game_data, PnkError, MAX_PATH_BYTES};
use toml::Value;

use crate::toml_util::{is_hex, opt_bool, opt_str, opt_str_list, parse_strict_toml, req_str};

/// Co-op / Peanuts Local compatibility class declared in `mod.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CoopCompat {
    CosmeticOnly,
    AffectsGameplay,
    #[default]
    RequiresSameMod,
}

impl CoopCompat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CosmeticOnly => "cosmetic_only",
            Self::AffectsGameplay => "affects_gameplay",
            Self::RequiresSameMod => "requires_same_mod",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "cosmetic_only" => Some(Self::CosmeticOnly),
            "affects_gameplay" => Some(Self::AffectsGameplay),
            "requires_same_mod" => Some(Self::RequiresSameMod),
            _ => None,
        }
    }
}

/// Parsed `mod.toml` (`format = "pnk-mod/1"`) manifest for data-only mod kits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub title_id: String,
    pub port_level: u32,
    pub romfs_only: bool,
    pub target_build_ids: Vec<String>,
    pub coop_compat: CoopCompat,
    pub recipes: Vec<String>,
    pub changelog: Option<String>,
}

/// One materialized file row inside `.port/port.tsv`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortEntry {
    pub romfs_path: String,
    pub source_archive: String,
    pub sha256: String,
}

/// Parsed `.port/port.tsv` state tracking installed mod-port version, recipe hash, and rollback metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortManifest {
    pub port_id: String,
    pub version: String,
    pub port_level: u32,
    pub recipe_sha256: String,
    pub previous_version: Option<String>,
    pub entries: Vec<PortEntry>,
}

const FORBIDDEN_CODE_PREFIXES: [&str; 3] = ["exefs/", "exefs_patches/", "skyline/"];
const FORBIDDEN_CODE_EXTS: [&str; 5] = [".nro", ".nso", ".ips", ".ips32", ".pchtxt"];

/// Validates that a relative mod path stays strictly under `romfs/` and names no code or traversal segment.
pub fn validate_romfs_only_path(path: &str, scope: &str) -> Result<(), PnkError> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_PATH_BYTES {
        return Err(PnkError::new("path", format!("{scope}: empty or oversized path {path:?}")));
    }
    if trimmed.contains('\\') || trimmed.starts_with('/') || trimmed.chars().any(|c| c.is_control()) {
        return Err(PnkError::new("policy:romfs_only", format!("{scope}: disallowed path {path:?}")));
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("exefs:") || lower.starts_with("sdcard:") {
        return Err(PnkError::new(
            "policy:romfs_only",
            format!("{scope}: non-romfs target scheme forbidden in {path:?}"),
        ));
    }
    let without_scheme = if let Some(rest) = trimmed.strip_prefix("romfs:").or_else(|| trimmed.strip_prefix("ROMFS:")) {
        rest
    } else {
        trimmed
    };
    let lower_body = without_scheme.to_ascii_lowercase();
    for seg in without_scheme.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.ends_with('.') {
            return Err(PnkError::new("policy:romfs_only", format!("{scope}: unsafe segment in {path:?}")));
        }
    }
    if lower_body == "exefs"
        || lower_body == "exefs_patches"
        || lower_body == "skyline"
        || FORBIDDEN_CODE_PREFIXES.iter().any(|p| lower_body.starts_with(p))
        || without_scheme
            .split('/')
            .any(|seg| matches!(seg.to_ascii_lowercase().as_str(), "exefs" | "exefs_patches" | "skyline"))
    {
        return Err(PnkError::new(
            "policy:romfs_only",
            format!("{scope}: code directory forbidden in romfs-only mod path {path:?}"),
        ));
    }
    if FORBIDDEN_CODE_EXTS.iter().any(|ext| lower_body.ends_with(ext)) {
        return Err(PnkError::new(
            "policy:romfs_only",
            format!("{scope}: code file extension forbidden in romfs-only mod path {path:?}"),
        ));
    }
    validate_zero_game_data(without_scheme)?;
    Ok(())
}

fn is_valid_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Parses and validates `mod.toml` (`format = "pnk-mod/1"`).
pub fn parse_mod_manifest(bytes: &[u8]) -> Result<ModManifest, PnkError> {
    let doc = parse_strict_toml(bytes, "pnk-mod/1", "mod.toml")?;
    let id = req_str(&doc, "id", "mod")?;
    if !is_valid_slug(id) {
        return Err(PnkError::new("schema:mod.id", format!("invalid mod id {id:?} (expected [a-z][a-z0-9_-]*)")));
    }
    let name = req_str(&doc, "name", "mod")?.to_string();
    let version = req_str(&doc, "version", "mod")?.to_string();
    let title_id = req_str(&doc, "title_id", "mod")?;
    if !is_hex(title_id, 16, 16, false) {
        return Err(PnkError::new(
            "schema:mod.title_id",
            format!("mod.title_id must be 16 hex digits, got {title_id:?}"),
        ));
    }
    let port_level_raw = match doc.get("port_level") {
        Some(Value::Integer(n)) if *n >= 1 && *n <= u32::MAX as i64 => *n as u32,
        _ => {
            return Err(PnkError::new("schema:mod.port_level", "mod.port_level must be a positive integer (>= 1)"));
        }
    };
    let romfs_only = opt_bool(&doc, "romfs_only", true, "mod")?;
    if !romfs_only {
        return Err(PnkError::new(
            "policy:romfs_only",
            "pnk-mod/1 requires romfs_only = true; executable code mods are not permitted",
        ));
    }
    let target_build_ids = opt_str_list(&doc, "target_build_ids", "mod")?;
    for (idx, bid) in target_build_ids.iter().enumerate() {
        if !is_hex(bid, 16, 64, false) {
            return Err(PnkError::new(
                "schema:mod.target_build_ids",
                format!("mod.target_build_ids[{idx}] must be 16..=64 hex digits, got {bid:?}"),
            ));
        }
    }
    let coop_compat = match opt_str(&doc, "coop_compat", "mod")? {
        None => CoopCompat::RequiresSameMod,
        Some(raw) => CoopCompat::parse(raw).ok_or_else(|| {
            PnkError::new(
                "schema:mod.coop_compat",
                format!("unknown coop_compat {raw:?} (expected cosmetic_only, affects_gameplay, or requires_same_mod)"),
            )
        })?,
    };
    let recipes = opt_str_list(&doc, "recipes", "mod")?;
    for (idx, rel) in recipes.iter().enumerate() {
        validate_romfs_only_path(rel, &format!("mod.recipes[{idx}]"))?;
    }
    let changelog = opt_str(&doc, "changelog", "mod")?.map(str::to_string);

    Ok(ModManifest {
        id: id.to_string(),
        name,
        version,
        title_id: title_id.to_ascii_uppercase(),
        port_level: port_level_raw,
        romfs_only,
        target_build_ids,
        coop_compat,
        recipes,
        changelog,
    })
}

/// Parses and validates a `.port/port.tsv` update/rollback state file.
pub fn parse_port_tsv(bytes: &[u8]) -> Result<PortManifest, PnkError> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(PnkError::new("encoding", ".port/port.tsv: UTF-8 BOM is forbidden"));
    }
    if bytes.contains(&b'\r') {
        return Err(PnkError::new("encoding", ".port/port.tsv: CR line endings are forbidden"));
    }
    let text = std::str::from_utf8(bytes).map_err(|e| PnkError::new("encoding", format!(".port/port.tsv: {e}")))?;

    let mut port_id: Option<String> = None;
    let mut version: Option<String> = None;
    let mut port_level: Option<u32> = None;
    let mut recipe_sha256: Option<String> = None;
    let mut previous_version: Option<String> = None;
    let mut entries = Vec::new();

    for (line_no, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        match cols.first().copied() {
            Some("port") if cols.len() == 2 => port_id = Some(cols[1].trim().to_string()),
            Some("version") if cols.len() == 2 => version = Some(cols[1].trim().to_string()),
            Some("port_level") if cols.len() == 2 => {
                let n: u32 = cols[1].trim().parse().ok().filter(|&v| v >= 1).ok_or_else(|| {
                    PnkError::new("schema:port.port_level", format!("line {}: invalid port_level", line_no + 1))
                })?;
                port_level = Some(n);
            }
            Some("recipe_sha256") if cols.len() == 2 => {
                let sha = cols[1].trim();
                if !is_hex(sha, 64, 64, true) {
                    return Err(PnkError::new(
                        "schema:port.recipe_sha256",
                        format!("line {}: recipe_sha256 must be 64 lowercase hex digits", line_no + 1),
                    ));
                }
                recipe_sha256 = Some(sha.to_string());
            }
            Some("previous_version") if cols.len() == 2 => {
                let prev = cols[1].trim();
                previous_version = if prev.is_empty() { None } else { Some(prev.to_string()) };
            }
            Some("file") if cols.len() == 4 => {
                let romfs_path = cols[1].trim();
                let source_archive = cols[2].trim();
                let sha = cols[3].trim();
                validate_romfs_only_path(romfs_path, &format!(".port/port.tsv:{}", line_no + 1))?;
                if source_archive.is_empty() {
                    return Err(PnkError::new(
                        "schema:port.file",
                        format!("line {}: source_archive must not be empty", line_no + 1),
                    ));
                }
                validate_zero_game_data(source_archive)?;
                if !is_hex(sha, 64, 64, true) {
                    return Err(PnkError::new(
                        "schema:port.file",
                        format!("line {}: file sha256 must be 64 lowercase hex digits", line_no + 1),
                    ));
                }
                entries.push(PortEntry {
                    romfs_path: romfs_path.to_string(),
                    source_archive: source_archive.to_string(),
                    sha256: sha.to_string(),
                });
            }
            _ => {
                return Err(PnkError::new(
                    "schema:port",
                    format!("line {}: unrecognized .port/port.tsv record {line:?}", line_no + 1),
                ));
            }
        }
    }

    Ok(PortManifest {
        port_id: port_id
            .filter(|s| !s.is_empty())
            .ok_or_else(|| PnkError::new("schema:port.port", "missing port field"))?,
        version: version
            .filter(|s| !s.is_empty())
            .ok_or_else(|| PnkError::new("schema:port.version", "missing version field"))?,
        port_level: port_level.ok_or_else(|| PnkError::new("schema:port.port_level", "missing port_level field"))?,
        recipe_sha256: recipe_sha256
            .ok_or_else(|| PnkError::new("schema:port.recipe_sha256", "missing recipe_sha256 field"))?,
        previous_version,
        entries,
    })
}

/// Formats a validated `PortManifest` into canonical LF-only `.port/port.tsv` text.
pub fn format_port_tsv(manifest: &PortManifest) -> Result<String, PnkError> {
    if manifest.port_level < 1 {
        return Err(PnkError::new("schema:port.port_level", "port_level must be >= 1"));
    }
    if !is_hex(&manifest.recipe_sha256, 64, 64, true) {
        return Err(PnkError::new("schema:port.recipe_sha256", "recipe_sha256 must be 64 lowercase hex digits"));
    }
    let mut out = String::new();
    out.push_str(&format!("port\t{}\n", manifest.port_id.trim()));
    out.push_str(&format!("version\t{}\n", manifest.version.trim()));
    out.push_str(&format!("port_level\t{}\n", manifest.port_level));
    out.push_str(&format!("recipe_sha256\t{}\n", manifest.recipe_sha256));
    if let Some(ref prev) = manifest.previous_version.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format!("previous_version\t{prev}\n"));
    }
    for entry in &manifest.entries {
        validate_romfs_only_path(&entry.romfs_path, "port.file")?;
        validate_zero_game_data(&entry.source_archive)?;
        if !is_hex(&entry.sha256, 64, 64, true) {
            return Err(PnkError::new("schema:port.file", "file sha256 must be 64 lowercase hex digits"));
        }
        out.push_str(&format!("file\t{}\t{}\t{}\n", entry.romfs_path, entry.source_archive, entry.sha256));
    }
    Ok(out)
}
