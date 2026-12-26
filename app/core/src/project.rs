//! Universal, runtime-agnostic Mistel project model (`mistel.toml`, `mistel-project/1`)
//! with backwards-compatible loading for legacy `kit.toml` (`pnk/1`) folders and centralized
//! zero-game-data and path-safety enforcement.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mncf::value::{Table, Value};
use mncf::write::{key, string};
use serde::{Deserialize, Serialize};

use crate::error::{io_error, read, write_atomic, Error, Result};

/// Maximum compressed archive size across Mistel targets (64 MiB).
pub const MAX_ARCHIVE_BYTES: usize = 64 * 1024 * 1024;
/// Maximum total unpacked bytes across all entries in a project or archive (256 MiB).
pub const MAX_UNPACKED_BYTES: usize = 256 * 1024 * 1024;
/// Maximum unpacked bytes for a single manifest, TOML, signature, or TSV entry (16 MiB).
pub const MAX_MANIFEST_BYTES: usize = 16 * 1024 * 1024;
/// Maximum file entries in a project or archive.
pub const MAX_ENTRIES: usize = 4096;
/// Maximum UTF-8 byte length of any relative entry path.
pub const MAX_PATH_BYTES: usize = 512;

/// `[abi].profile_schema` the Peanuts app 0.3 and pnk-crates write for new kits. The app parses it as a positive
/// integer and compares nothing against it yet.
pub const PROFILE_SCHEMA: u32 = 8;
/// `[abi].shader_chain` the Peanuts app 0.3 and pnk-crates write for new kits; parsed, not compared, like `PROFILE_SCHEMA`.
pub const SHADER_CHAIN: u32 = 2;
/// `[abi].engine_baseline` for new projects: the app's current behavior epoch `PN_EPOCH_CURRENT`. The app 0.3
/// accepts baselines in its window `PN_EPOCH_FLOOR = 0 ..= PN_EPOCH_CURRENT = 4`.
pub const ENGINE_BASELINE: u32 = 4;

/// Canonical module directories recognized inside a Mistel project folder.
pub const MODULE_DIRS: [&str; 10] =
    ["profile", "shaders", "seeds", "display", "presets", "ux", "content", "compat", "mods", "readers"];

/// Catalog repository-only root files allowed inside a kit directory (never packed into `.pnk` or `.mnmf`).
pub const REPO_ONLY_FILES: [&str; 2] = ["README.md", "NOTES.tsv"];

/// Catalog repository-only top-level directories allowed inside a kit directory (never packed into `.pnk` or `.mnmf`).
pub const REPO_ONLY_DIRS: [&str; 1] = ["extra"];

/// Source manifest format found on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectSourceFormat {
    MistelProject1,
    LegacyPnk1,
}

impl ProjectSourceFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MistelProject1 => "mistel-project/1",
            Self::LegacyPnk1 => "pnk/1",
        }
    }
}

/// Game metadata under `[game]` in `mistel.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectGame {
    pub platform: String,
    pub program_id: String,
    pub engine: String,
    pub category: Option<String>,
    pub romfs_marker: Option<String>,
}

/// Per-version build entry under `[builds."<ver>"]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBuild {
    pub version: String,
    pub main: String,
    pub sdk: Option<String>,
    pub status: String,
    pub shaders: Option<String>,
    pub seeds: Option<String>,
}

/// Upfront capability flags under `[capabilities]`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCapabilities {
    pub runtime_tuning: bool,
    pub typed_patches: bool,
    pub raw_code_cuts: bool,
    pub content_recipes: bool,
    pub native_screen_fill: bool,
    pub custom_readers: bool,
    pub anchors: bool,
}

/// Explicit hold on a Core behavior epoch gate under `[targets.peanuts]` / `[abi]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineHoldSpec {
    pub gate: String,
    pub reason: String,
}

/// Optional Peanuts Native adapter settings under `[targets.peanuts]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeanutsTargetConfig {
    pub core_api: Option<u32>,
    pub min_app: Option<String>,
    pub profile_schema: Option<u32>,
    pub shader_chain: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_baseline: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub engine_holds: Vec<EngineHoldSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
}

/// Optional `.mnmf` mod adapter settings under `[targets.mnmf]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MnmfTargetConfig {
    pub kinds: Vec<String>,
    pub part_id: Option<String>,
    pub part_name: Option<String>,
}

/// Runtime-agnostic Mistel project metadata parsed from `mistel.toml` or legacy `kit.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MistelProject {
    pub source_format: ProjectSourceFormat,
    pub id: String,
    pub title_id: String,
    pub name: String,
    pub version: String,
    pub released: Option<String>,
    pub authors: Vec<String>,
    pub license: Option<String>,
    pub source: Option<String>,
    pub summary: Option<String>,
    pub game: ProjectGame,
    pub builds: BTreeMap<String, ProjectBuild>,
    pub capabilities: ProjectCapabilities,
    pub peanuts: Option<PeanutsTargetConfig>,
    pub mnmf: Option<MnmfTargetConfig>,
    #[serde(skip)]
    pub raw_kit_toml: Option<Vec<u8>>,
}

/// Validated project tree containing parsed metadata and module/compat file contents.
#[derive(Debug, Clone)]
pub struct ProjectTree {
    pub project: MistelProject,
    pub files: BTreeMap<String, Vec<u8>>,
}

/// Options for scaffolding a new universal Mistel project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInitOptions {
    pub name: Option<String>,
    #[serde(default)]
    pub title_id: Option<String>,
    #[serde(default)]
    pub targets: Vec<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub force: bool,
}

/// Report returned after scaffolding and validating a new Mistel project directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInitReport {
    pub ok: bool,
    pub project_dir: PathBuf,
    pub manifest_path: PathBuf,
    pub title_id: String,
    pub builds: Vec<String>,
    pub targets: Vec<String>,
    pub created_files: Vec<String>,
    pub warnings: Vec<String>,
}

/// Validates a relative archive/project entry path (forbids traversal, backslashes, leading slashes, control chars).
pub fn is_valid_rel_path(path: &str, allow_dir_slash: bool) -> bool {
    if path.is_empty() || path.len() > MAX_PATH_BYTES {
        return false;
    }
    if path.contains('\\') || path.starts_with('/') {
        return false;
    }
    if path.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return false;
    }
    let trimmed = if allow_dir_slash { path.strip_suffix('/').unwrap_or(path) } else { path };
    if trimmed.is_empty() {
        return false;
    }
    trimmed.split('/').all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

/// Rejects game binaries, RomFS dumps, keys, and `.nup` files across all Mistel projects and targets.
pub fn is_forbidden_entry(path: &str) -> bool {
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

/// Checks whether `s` consists of `min_len..=max_len` ASCII hexadecimal digits.
pub fn is_hex(s: &str, min_len: usize, max_len: usize, lower_only: bool) -> bool {
    (min_len..=max_len).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || (!lower_only && (b'A'..=b'F').contains(&b)))
}

fn is_manifest_or_tsv(rel_path: &str) -> bool {
    rel_path.ends_with(".toml") || rel_path.ends_with(".tsv")
}

fn req_str<'a>(t: &'a Table, key_name: &str, scope: &str) -> Result<&'a str> {
    match t.get(key_name).and_then(Value::as_str) {
        Some(s) if !s.is_empty() => Ok(s),
        _ => Err(Error::Value(format!("{scope}.{key_name} must be a non-empty string"))),
    }
}

fn opt_str<'a>(t: &'a Table, key_name: &str, scope: &str) -> Result<Option<&'a str>> {
    match t.get(key_name) {
        None => Ok(None),
        Some(Value::Str(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(Error::Value(format!("{scope}.{key_name} must be a string"))),
    }
}

fn opt_table<'a>(t: &'a Table, key_name: &str, scope: &str) -> Result<Option<&'a Table>> {
    match t.get(key_name) {
        None => Ok(None),
        Some(Value::Table(sub)) => Ok(Some(sub)),
        Some(_) => Err(Error::Value(format!("{scope}.{key_name} must be a table"))),
    }
}

fn req_table<'a>(t: &'a Table, key_name: &str, scope: &str) -> Result<&'a Table> {
    opt_table(t, key_name, scope)?.ok_or_else(|| Error::Value(format!("{scope}.{key_name} must be a table")))
}

fn opt_bool(t: &Table, key_name: &str, default: bool, scope: &str) -> Result<bool> {
    match t.get(key_name) {
        None => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(Error::Value(format!("{scope}.{key_name} must be a boolean"))),
    }
}

fn opt_pos_u32(t: &Table, key_name: &str, scope: &str) -> Result<Option<u32>> {
    match t.get(key_name) {
        None => Ok(None),
        Some(v) => match v.as_int() {
            Some(n) if (1..=u32::MAX as i128).contains(&n) => Ok(Some(n as u32)),
            _ => Err(Error::Value(format!("{scope}.{key_name} must be a positive 32-bit integer"))),
        },
    }
}

fn opt_str_list(t: &Table, key_name: &str, scope: &str) -> Result<Vec<String>> {
    match t.get(key_name) {
        None => Ok(Vec::new()),
        Some(v) => v.str_list().ok_or_else(|| Error::Value(format!("{scope}.{key_name} must be an array of strings"))),
    }
}

fn parse_builds(doc: &Table, default_status: Option<&str>) -> Result<BTreeMap<String, ProjectBuild>> {
    let mut builds = BTreeMap::new();
    let Some(tbl) = opt_table(doc, "builds", "project")? else {
        return Ok(builds);
    };
    for (ver, val) in tbl.iter() {
        if ver.is_empty() {
            return Err(Error::Value("builds: build version key cannot be empty".into()));
        }
        let b = val.as_table().ok_or_else(|| Error::Value(format!("builds.{ver:?} must be a table")))?;
        let scope = format!("builds.{ver}");
        let main = req_str(b, "main", &scope)?;
        if !is_hex(main, 1, 64, false) {
            return Err(Error::Value(format!("{scope}.main must be 1..64 hexadecimal digits")));
        }
        let sdk = match opt_str(b, "sdk", &scope)? {
            Some(s) => {
                if !is_hex(s, 1, 64, false) {
                    return Err(Error::Value(format!("{scope}.sdk must be 1..64 hexadecimal digits")));
                }
                Some(s.to_string())
            }
            None => None,
        };
        let status = match opt_str(b, "status", &scope)? {
            Some(s) => {
                if !matches!(s, "verified" | "supported" | "experimental" | "untested") {
                    return Err(Error::Value(format!("{scope}.status: unknown build status {s:?}")));
                }
                s.to_string()
            }
            None => default_status
                .ok_or_else(|| Error::Value(format!("{scope}.status must be a non-empty string")))?
                .to_string(),
        };
        let shaders = opt_str(b, "shaders", &scope)?.map(str::to_string);
        let seeds = match opt_str(b, "seeds", &scope)? {
            Some(s) => {
                if !is_valid_rel_path(s, false) {
                    return Err(Error::Value(format!("{scope}.seeds: invalid path {s:?}")));
                }
                Some(s.to_string())
            }
            None => None,
        };
        builds.insert(
            ver.to_string(),
            ProjectBuild { version: ver.to_string(), main: main.to_string(), sdk, status, shaders, seeds },
        );
    }
    Ok(builds)
}

fn parse_engine_holds(tbl: &Table, scope: &str) -> Result<Vec<EngineHoldSpec>> {
    let Some(arr_val) = tbl.get("engine_holds") else {
        return Ok(Vec::new());
    };
    let arr =
        arr_val.as_array().ok_or_else(|| Error::Value(format!("{scope}.engine_holds must be an array of tables")))?;
    let mut holds = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let t = item.as_table().ok_or_else(|| Error::Value(format!("{scope}.engine_holds[{idx}] must be a table")))?;
        let gate = match t.get("gate").and_then(Value::as_str) {
            Some(s) if !s.is_empty() => s.to_string(),
            _ => return Err(Error::Value(format!("{scope}.engine_holds[{idx}].gate must be a non-empty string"))),
        };
        let reason = match t.get("reason").and_then(Value::as_str) {
            Some(s) if !s.is_empty() => s.to_string(),
            _ => return Err(Error::Value(format!("{scope}.engine_holds[{idx}].reason must be a non-empty string"))),
        };
        holds.push(EngineHoldSpec { gate, reason });
    }
    Ok(holds)
}

fn parse_capabilities(doc: &Table, required: bool) -> Result<ProjectCapabilities> {
    let cap_tbl = if required {
        Some(req_table(doc, "capabilities", "project")?)
    } else {
        opt_table(doc, "capabilities", "project")?
    };
    let Some(t) = cap_tbl else {
        return Ok(ProjectCapabilities::default());
    };
    Ok(ProjectCapabilities {
        runtime_tuning: opt_bool(t, "runtime_tuning", false, "capabilities")?,
        typed_patches: opt_bool(t, "typed_patches", false, "capabilities")?,
        raw_code_cuts: opt_bool(t, "raw_code_cuts", false, "capabilities")?,
        content_recipes: opt_bool(t, "content_recipes", false, "capabilities")?,
        native_screen_fill: opt_bool(t, "native_screen_fill", false, "capabilities")?,
        custom_readers: opt_bool(t, "custom_readers", false, "capabilities")?,
        anchors: opt_bool(t, "anchors", false, "capabilities")?,
    })
}

/// Parses a `mistel.toml` (`format = "mistel-project/1"`) manifest into [`MistelProject`].
pub fn parse_mistel_project_bytes(bytes: &[u8]) -> Result<MistelProject> {
    let text = mncf::decode(bytes)?;
    let doc = mncf::parse_toml(&text)?;
    if doc.first_key() != Some("format") || doc.get("format").and_then(Value::as_str) != Some("mistel-project/1") {
        return Err(Error::Value("mistel.toml must have `format = \"mistel-project/1\"` as its first key".into()));
    }

    let id = req_str(&doc, "id", "project")?.to_string();
    let title_id = req_str(&doc, "title_id", "project")?;
    if !is_hex(title_id, 16, 16, false) {
        return Err(Error::Value("project.title_id must be 16 hexadecimal digits".into()));
    }
    let name = req_str(&doc, "name", "project")?.to_string();
    let version = req_str(&doc, "version", "project")?.to_string();
    let released = opt_str(&doc, "released", "project")?.map(str::to_string);
    let authors = opt_str_list(&doc, "authors", "project")?;
    let license = opt_str(&doc, "license", "project")?.map(str::to_string);
    let source = opt_str(&doc, "source", "project")?.map(str::to_string);
    let summary = opt_str(&doc, "summary", "project")?.map(str::to_string);

    let game_tbl = req_table(&doc, "game", "project")?;
    let platform = opt_str(game_tbl, "platform", "game")?.unwrap_or("switch").to_string();
    if platform.trim().is_empty() {
        return Err(Error::Value("game.platform must be a non-empty string".into()));
    }
    let program_id = opt_str(game_tbl, "program_id", "game")?.unwrap_or(title_id);
    if !is_hex(program_id, 16, 16, false) || !program_id.eq_ignore_ascii_case(title_id) {
        return Err(Error::Value("game.program_id must be 16 hexadecimal digits matching title_id".into()));
    }
    let engine = opt_str(game_tbl, "engine", "game")?.unwrap_or("unknown").to_string();
    let category = opt_str(game_tbl, "category", "game")?.map(str::to_string);
    let romfs_marker = opt_str(game_tbl, "romfs_marker", "game")?.map(str::to_string);

    let builds = parse_builds(&doc, Some("supported"))?;
    let capabilities = parse_capabilities(&doc, false)?;

    let mut peanuts = None;
    let mut mnmf = None;
    if let Some(targets_tbl) = opt_table(&doc, "targets", "project")? {
        if let Some(p_tbl) = opt_table(targets_tbl, "peanuts", "targets")? {
            peanuts = Some(PeanutsTargetConfig {
                core_api: opt_pos_u32(p_tbl, "core_api", "targets.peanuts")?,
                min_app: opt_str(p_tbl, "min_app", "targets.peanuts")?.map(str::to_string),
                profile_schema: opt_pos_u32(p_tbl, "profile_schema", "targets.peanuts")?,
                shader_chain: opt_pos_u32(p_tbl, "shader_chain", "targets.peanuts")?,
                engine_baseline: opt_pos_u32(p_tbl, "engine_baseline", "targets.peanuts")?,
                engine_holds: parse_engine_holds(p_tbl, "targets.peanuts")?,
                needs: {
                    let needs = opt_str_list(p_tbl, "needs", "targets.peanuts")?;
                    pnk::check_needs(&needs).map_err(|e| Error::Value(format!("targets.peanuts.needs: {e}")))?;
                    needs
                },
            });
        }
        if let Some(m_tbl) = opt_table(targets_tbl, "mnmf", "targets")? {
            mnmf = Some(MnmfTargetConfig {
                kinds: opt_str_list(m_tbl, "kinds", "targets.mnmf")?,
                part_id: opt_str(m_tbl, "part_id", "targets.mnmf")?.map(str::to_string),
                part_name: opt_str(m_tbl, "part_name", "targets.mnmf")?.map(str::to_string),
            });
        }
    }

    Ok(MistelProject {
        source_format: ProjectSourceFormat::MistelProject1,
        id,
        title_id: title_id.to_string(),
        name,
        version,
        released,
        authors,
        license,
        source,
        summary,
        game: ProjectGame { platform, program_id: program_id.to_string(), engine, category, romfs_marker },
        builds,
        capabilities,
        peanuts,
        mnmf,
        raw_kit_toml: None,
    })
}

/// Backwards-compatible loader converting a legacy `kit.toml` (`pnk/1`) into [`MistelProject`].
pub fn parse_legacy_kit_project_bytes(bytes: &[u8]) -> Result<MistelProject> {
    let text = mncf::decode(bytes)?;
    let doc = mncf::parse_toml(&text)?;
    if doc.first_key() != Some("format") || doc.get("format").and_then(Value::as_str) != Some("pnk/1") {
        return Err(Error::Value("kit.toml must have `format = \"pnk/1\"` as its first key".into()));
    }

    let id = req_str(&doc, "id", "kit")?.to_string();
    let title_id = req_str(&doc, "title_id", "kit")?;
    if !is_hex(title_id, 16, 16, false) {
        return Err(Error::Value("kit.title_id must be 16 hexadecimal digits".into()));
    }
    let name = req_str(&doc, "name", "kit")?.to_string();
    let version = req_str(&doc, "version", "kit")?.to_string();
    let released = opt_str(&doc, "released", "kit")?.map(str::to_string);
    let authors = opt_str_list(&doc, "authors", "kit")?;
    let license = opt_str(&doc, "license", "kit")?.map(str::to_string);
    let source = opt_str(&doc, "source", "kit")?.map(str::to_string);
    let summary = opt_str(&doc, "summary", "kit")?.map(str::to_string);

    let abi_tbl = req_table(&doc, "abi", "kit")?;
    let peanuts = Some(PeanutsTargetConfig {
        core_api: opt_pos_u32(abi_tbl, "core_api", "abi")?,
        min_app: Some(req_str(abi_tbl, "min_app", "abi")?.to_string()),
        profile_schema: opt_pos_u32(abi_tbl, "profile_schema", "abi")?,
        shader_chain: opt_pos_u32(abi_tbl, "shader_chain", "abi")?,
        engine_baseline: opt_pos_u32(abi_tbl, "engine_baseline", "abi")?,
        engine_holds: parse_engine_holds(abi_tbl, "abi")?,
        needs: {
            let needs = opt_str_list(abi_tbl, "needs", "abi")?;
            pnk::check_needs(&needs).map_err(|e| Error::Value(format!("abi.needs: {e}")))?;
            needs
        },
    });

    let game_tbl = req_table(&doc, "game", "kit")?;
    let program_id = req_str(game_tbl, "program_id", "game")?;
    if !is_hex(program_id, 16, 16, false) || !program_id.eq_ignore_ascii_case(title_id) {
        return Err(Error::Value("game.program_id must be 16 hexadecimal digits matching title_id".into()));
    }
    let engine = req_str(game_tbl, "engine", "game")?.to_string();
    let category = opt_str(game_tbl, "category", "game")?.map(str::to_string);
    let romfs_marker = opt_str(game_tbl, "romfs_marker", "game")?.map(str::to_string);

    let builds = parse_builds(&doc, None)?;
    let capabilities = parse_capabilities(&doc, true)?;

    Ok(MistelProject {
        source_format: ProjectSourceFormat::LegacyPnk1,
        id,
        title_id: title_id.to_string(),
        name,
        version,
        released,
        authors,
        license,
        source,
        summary,
        game: ProjectGame {
            platform: "switch".to_string(),
            program_id: program_id.to_string(),
            engine,
            category,
            romfs_marker,
        },
        builds,
        capabilities,
        peanuts,
        mnmf: None,
        raw_kit_toml: Some(bytes.to_vec()),
    })
}

fn push_kv_opt(out: &mut String, name: &str, value: Option<&str>) {
    if let Some(v) = value {
        out.push_str(&format!("{name} = {}\n", string(v)));
    }
}

fn push_str_list(out: &mut String, name: &str, values: &[String]) {
    if !values.is_empty() {
        let items: Vec<String> = values.iter().map(|s| string(s)).collect();
        out.push_str(&format!("{name} = [{}]\n", items.join(", ")));
    }
}

fn push_builds_section(out: &mut String, builds: &BTreeMap<String, ProjectBuild>, include_peanuts_fields: bool) {
    for (ver, b) in builds {
        out.push_str(&format!("\n[builds.{}]\n", key(ver)));
        out.push_str(&format!("main = {}\n", string(&b.main)));
        push_kv_opt(out, "sdk", b.sdk.as_deref());
        out.push_str(&format!("status = {}\n", string(&b.status)));
        if include_peanuts_fields {
            push_kv_opt(out, "shaders", b.shaders.as_deref());
            push_kv_opt(out, "seeds", b.seeds.as_deref());
        }
    }
}

fn push_capabilities_section(out: &mut String, caps: &ProjectCapabilities) {
    out.push_str("\n[capabilities]\n");
    out.push_str(&format!("runtime_tuning = {}\n", caps.runtime_tuning));
    out.push_str(&format!("typed_patches = {}\n", caps.typed_patches));
    out.push_str(&format!("raw_code_cuts = {}\n", caps.raw_code_cuts));
    out.push_str(&format!("content_recipes = {}\n", caps.content_recipes));
    out.push_str(&format!("native_screen_fill = {}\n", caps.native_screen_fill));
    out.push_str(&format!("custom_readers = {}\n", caps.custom_readers));
    out.push_str(&format!("anchors = {}\n", caps.anchors));
}

impl MistelProject {
    /// Emits a base `kit.toml` (`pnk/1`, before `[modules]` digests are appended) for the Peanuts target.
    pub fn to_peanuts_kit_toml_base(&self) -> Vec<u8> {
        if let Some(raw) = &self.raw_kit_toml {
            return raw.clone();
        }
        let p = self.peanuts.as_ref();
        let core_api = p.and_then(|c| c.core_api).unwrap_or(2);
        let min_app = p.and_then(|c| c.min_app.as_deref()).unwrap_or("0.3.0");
        let profile_schema = p.and_then(|c| c.profile_schema).unwrap_or(PROFILE_SCHEMA);
        let shader_chain = p.and_then(|c| c.shader_chain).unwrap_or(SHADER_CHAIN);

        let engine_baseline = p.and_then(|c| c.engine_baseline);
        let engine_holds = p.map(|c| c.engine_holds.as_slice()).unwrap_or(&[]);
        let needs = p.map(|c| c.needs.as_slice()).unwrap_or(&[]);

        let mut out = String::new();
        out.push_str("format = \"pnk/1\"\n");
        out.push_str(&format!("id = {}\n", string(&self.id)));
        out.push_str(&format!("title_id = {}\n", string(&self.title_id)));
        out.push_str(&format!("name = {}\n", string(&self.name)));
        out.push_str(&format!("version = {}\n", string(&self.version)));
        push_kv_opt(&mut out, "released", self.released.as_deref());
        push_str_list(&mut out, "authors", &self.authors);
        push_kv_opt(&mut out, "license", self.license.as_deref());
        push_kv_opt(&mut out, "source", self.source.as_deref());
        push_kv_opt(&mut out, "summary", self.summary.as_deref());

        out.push_str("\n[abi]\n");
        out.push_str(&format!("core_api = {core_api}\n"));
        out.push_str(&format!("min_app = {}\n", string(min_app)));
        out.push_str(&format!("profile_schema = {profile_schema}\n"));
        out.push_str(&format!("shader_chain = {shader_chain}\n"));
        if let Some(baseline) = engine_baseline {
            out.push_str(&format!("engine_baseline = {baseline}\n"));
        }
        if !engine_holds.is_empty() {
            let items: Vec<String> = engine_holds
                .iter()
                .map(|h| format!("{{ gate = {}, reason = {} }}", string(&h.gate), string(&h.reason)))
                .collect();
            out.push_str(&format!("engine_holds = [{}]\n", items.join(", ")));
        }
        if !needs.is_empty() {
            push_str_list(&mut out, "needs", needs);
        }

        out.push_str("\n[game]\n");
        out.push_str(&format!("program_id = {}\n", string(&self.game.program_id)));
        out.push_str(&format!("engine = {}\n", string(&self.game.engine)));
        push_kv_opt(&mut out, "category", self.game.category.as_deref());
        push_kv_opt(&mut out, "romfs_marker", self.game.romfs_marker.as_deref());

        push_builds_section(&mut out, &self.builds, true);
        push_capabilities_section(&mut out, &self.capabilities);

        out.into_bytes()
    }

    /// Emits a runtime-agnostic `mod.toml` (`mnmf/1`) for the `.mnmf` target without leaking
    /// kit-only capabilities or `peanuts/` kit namespaces.
    pub fn to_mnmf_mod_toml(&self) -> Vec<u8> {
        let mod_id =
            if let Some(rest) = self.id.strip_prefix("peanuts/") { format!("mod/{rest}") } else { self.id.clone() };
        let mut out = String::new();
        out.push_str("format = \"mnmf/1\"\n");
        out.push_str(&format!("id = {}\n", string(&mod_id)));
        out.push_str(&format!("title_id = {}\n", string(&self.title_id)));
        out.push_str(&format!("name = {}\n", string(&self.name)));
        out.push_str(&format!("version = {}\n", string(&self.version)));
        push_kv_opt(&mut out, "released", self.released.as_deref());
        push_str_list(&mut out, "authors", &self.authors);
        push_kv_opt(&mut out, "license", self.license.as_deref());
        push_kv_opt(&mut out, "source", self.source.as_deref());
        push_kv_opt(&mut out, "summary", self.summary.as_deref());

        if let Some(m) = &self.mnmf {
            push_str_list(&mut out, "kinds", &m.kinds);
            push_kv_opt(&mut out, "part_id", m.part_id.as_deref());
            push_kv_opt(&mut out, "part_name", m.part_name.as_deref());
        } else {
            push_str_list(&mut out, "kinds", &["content".to_string()]);
        }

        out.push_str("\n[game]\n");
        out.push_str(&format!("platform = {}\n", string(&self.game.platform)));
        out.push_str(&format!("program_id = {}\n", string(&self.game.program_id)));
        out.push_str(&format!("engine = {}\n", string(&self.game.engine)));
        push_kv_opt(&mut out, "category", self.game.category.as_deref());
        push_kv_opt(&mut out, "romfs_marker", self.game.romfs_marker.as_deref());

        push_builds_section(&mut out, &self.builds, false);

        out.into_bytes()
    }
}

/// One device test result the creator confirmed, appended to `compat.toml` as a `[[device_reports]]` entry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceReportDraft {
    pub device: String,
    #[serde(default)]
    pub soc: Option<String>,
    #[serde(default)]
    pub gpu: Option<String>,
    #[serde(default)]
    pub driver: Option<String>,
    pub game_version: String,
    #[serde(default)]
    pub kit_version: Option<String>,
    #[serde(default)]
    pub app_version: Option<String>,
    pub status: String,
    #[serde(default)]
    pub fps_avg: Option<f64>,
    #[serde(default)]
    pub fps_p1: Option<f64>,
    #[serde(default)]
    pub temp_c_avg: Option<f64>,
    #[serde(default)]
    pub temp_c_peak: Option<f64>,
    #[serde(default)]
    pub power_w_avg: Option<f64>,
    #[serde(default)]
    pub cpu_frame_ms: Option<f64>,
    #[serde(default)]
    pub gpu_frame_ms: Option<f64>,
    #[serde(default)]
    pub ram_peak_mb: Option<f64>,
    #[serde(default)]
    pub ram_drift_mb_per_min: Option<f64>,
    #[serde(default)]
    pub render_passes_avg: Option<f64>,
    #[serde(default)]
    pub screen_shape: Option<String>,
    #[serde(default)]
    pub tested_on: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

impl DeviceReportDraft {
    /// The `[[device_reports]]` block for this report.
    pub fn to_toml(&self) -> String {
        let mut out = String::from("[[device_reports]]\n");
        out.push_str(&format!("device = {}\n", string(&self.device)));
        for (k, v) in [("soc", &self.soc), ("gpu", &self.gpu), ("driver", &self.driver)] {
            if let Some(v) = v.as_deref().filter(|v| !v.trim().is_empty()) {
                out.push_str(&format!("{k} = {}\n", string(v)));
            }
        }
        out.push_str(&format!("game_version = {}\n", string(&self.game_version)));
        for (k, v) in [("kit_version", &self.kit_version), ("app_version", &self.app_version)] {
            if let Some(v) = v.as_deref().filter(|v| !v.trim().is_empty()) {
                out.push_str(&format!("{k} = {}\n", string(v)));
            }
        }
        out.push_str(&format!("status = {}\n", string(&self.status)));
        for (k, v) in [("fps_avg", self.fps_avg), ("fps_p1", self.fps_p1)] {
            if let Some(v) = v.filter(|v| v.is_finite()) {
                out.push_str(&format!("{k} = {:.1}\n", v));
            }
        }
        for (k, v) in [
            ("temp_c_avg", self.temp_c_avg),
            ("temp_c_peak", self.temp_c_peak),
            ("power_w_avg", self.power_w_avg),
            ("cpu_frame_ms", self.cpu_frame_ms),
            ("gpu_frame_ms", self.gpu_frame_ms),
            ("ram_peak_mb", self.ram_peak_mb),
            ("ram_drift_mb_per_min", self.ram_drift_mb_per_min),
            ("render_passes_avg", self.render_passes_avg),
        ] {
            if let Some(v) = v.filter(|v| v.is_finite()) {
                out.push_str(&format!("{k} = {:.2}\n", v));
            }
        }
        for (k, v) in [("screen_shape", &self.screen_shape), ("tested_on", &self.tested_on), ("notes", &self.notes)] {
            if let Some(v) = v.as_deref().filter(|v| !v.trim().is_empty()) {
                out.push_str(&format!("{k} = {}\n", string(v)));
            }
        }
        out
    }
}

const VALID_COMPAT_STATUSES: [&str; 6] = ["perfect", "playable", "ingame", "menus", "boots", "broken"];

/// Appends a confirmed device report to the project's `compat.toml` and checks that the file is still valid
/// `pnk-compat/1`; if it is not, nothing is written (`compat.invalid`). Returns the new file text.
pub fn append_device_report(project_dir: &Path, draft: &DeviceReportDraft) -> Result<String> {
    let status = draft.status.trim();
    if !VALID_COMPAT_STATUSES.contains(&status) {
        return Err(Error::coded(
            "compat.invalid",
            format!("unknown device report status {status:?} (expected one of: {})", VALID_COMPAT_STATUSES.join(", ")),
        ));
    }
    let path = project_dir.join("compat.toml");
    let old = std::fs::read(&path).map_err(|e| io_error(&path, &e))?;
    let mut text = mncf::decode(&old)?;
    while text.ends_with("\n\n") {
        text.pop();
    }
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push('\n');
    text.push_str(&draft.to_toml());
    pnk::parse_compat_report(text.as_bytes())
        .map_err(|e| Error::coded("compat.invalid", format!("compat.toml with the new report: {e}")))?;
    write_atomic(&path, text.as_bytes())?;
    Ok(text)
}

/// Validates a Mistel project directory tree, enforcing zero-game-data, symlink/path safety,
/// size limits, and loading either `mistel.toml` (`mistel-project/1`) or legacy `kit.toml` (`pnk/1`).
pub fn validate_project_tree(project_dir: &Path) -> Result<ProjectTree> {
    let meta = std::fs::symlink_metadata(project_dir).map_err(|e| io_error(project_dir, &e))?;
    if !meta.is_dir() {
        return Err(Error::Value(format!("{} is not a directory", project_dir.display())));
    }

    let mut file_paths: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut stack: Vec<(PathBuf, String)> = vec![(project_dir.to_path_buf(), String::new())];

    while let Some((dir, prefix)) = stack.pop() {
        let rd = std::fs::read_dir(&dir).map_err(|e| io_error(&dir, &e))?;
        let mut entries = Vec::new();
        for item in rd {
            entries.push(item.map_err(|e| io_error(&dir, &e))?);
        }
        entries.sort_by_key(|e| e.file_name());

        for entry in entries {
            let abs = entry.path();
            let raw_name = entry.file_name();
            let Some(name) = raw_name.to_str() else {
                return Err(Error::Value(format!("non-UTF-8 file name in project directory: {}", abs.display())));
            };
            let rel = if prefix.is_empty() { name.to_string() } else { format!("{prefix}/{name}") };

            if is_forbidden_entry(&rel) {
                return Err(Error::Value(format!(
                    "zero-game-data violation: forbidden game file or key {rel:?} cannot be exported"
                )));
            }

            let meta = std::fs::symlink_metadata(&abs).map_err(|e| io_error(&abs, &e))?;
            if meta.file_type().is_symlink() {
                return Err(Error::Value(format!("symbolic links are not allowed in Mistel projects: {rel:?}")));
            }

            if meta.is_dir() {
                if !is_valid_rel_path(&rel, false) {
                    return Err(Error::Value(format!("invalid project directory path {rel:?}")));
                }
                if prefix.is_empty() && !MODULE_DIRS.contains(&name) && !REPO_ONLY_DIRS.contains(&name) {
                    return Err(Error::Value(format!(
                        "unrecognized top-level directory {name:?} in Mistel project (expected module directories such as profile/, shaders/, seeds/, display/, presets/, ux/, content/, compat/, mods/, readers/)"
                    )));
                }
                stack.push((abs, rel));
            } else if meta.is_file() {
                if !is_valid_rel_path(&rel, false) {
                    return Err(Error::Value(format!("invalid archive path {rel:?}")));
                }
                if rel == "kit.sig" {
                    return Err(Error::Value(
                        "kit.sig cannot be packaged by unsigned export; sign the exported archive separately".into(),
                    ));
                }
                if prefix.is_empty() && REPO_ONLY_FILES.contains(&name) {
                    continue;
                }
                if prefix.split('/').next().is_some_and(|top| !prefix.is_empty() && REPO_ONLY_DIRS.contains(&top)) {
                    continue;
                }
                if prefix.is_empty() && !matches!(name, "mistel.toml" | "kit.toml" | "compat.toml" | "tests.toml") {
                    return Err(Error::Value(format!(
                        "file {rel:?} is not a recognized root manifest or module entry"
                    )));
                }
                if file_paths.len() >= MAX_ENTRIES {
                    return Err(Error::Value(format!("Mistel project exceeds maximum of {MAX_ENTRIES} entries")));
                }
                file_paths.insert(rel, abs);
            } else {
                return Err(Error::Value(format!("unsupported non-regular file in Mistel project: {rel:?}")));
            }
        }
    }

    let mut contents = BTreeMap::new();
    let mut total_unpacked = 0usize;
    for (rel, abs) in &file_paths {
        let meta = std::fs::metadata(abs).map_err(|e| io_error(abs, &e))?;
        let single_limit = if is_manifest_or_tsv(rel) { pnk::max_entry_bytes(rel) } else { MAX_UNPACKED_BYTES };
        if meta.len() > single_limit as u64 {
            return Err(Error::Value(format!(
                "{rel}: size {} bytes exceeds limit of {single_limit} bytes",
                meta.len()
            )));
        }
        let data = read(abs)?;
        if data.len() > single_limit {
            return Err(Error::Value(format!(
                "{rel}: size {} bytes exceeds limit of {single_limit} bytes",
                data.len()
            )));
        }
        total_unpacked = total_unpacked
            .checked_add(data.len())
            .ok_or_else(|| Error::Value("unpacked project size overflow".into()))?;
        if total_unpacked > MAX_UNPACKED_BYTES {
            return Err(Error::Value(format!(
                "Mistel project unpacked size exceeds limit of {MAX_UNPACKED_BYTES} bytes"
            )));
        }
        contents.insert(rel.clone(), data);
    }

    if let Some(tests_bytes) = contents.remove("tests.toml") {
        // `pnk-tests/1` lives beside the kit in the catalog and is never packed into `.pnk`.
        pnk::parse_test_reports(&tests_bytes).map_err(|e| Error::Value(format!("tests.toml: {e}")))?;
    }

    let project = if let Some(mistel_bytes) = contents.remove("mistel.toml") {
        contents.remove("kit.toml");
        parse_mistel_project_bytes(&mistel_bytes)?
    } else if let Some(kit_bytes) = contents.remove("kit.toml") {
        parse_legacy_kit_project_bytes(&kit_bytes)?
    } else {
        return Err(Error::Value(format!(
            "Mistel project {} is missing mistel.toml (or legacy kit.toml)",
            project_dir.display()
        )));
    };

    Ok(ProjectTree { project, files: contents })
}

/// Reads only the project manifest (`mistel.toml` or legacy `kit.toml`) without walking or reading
/// module payloads such as large `shaders/*.tsv` tables.
pub fn load_project_manifest(project_dir: &Path) -> Result<MistelProject> {
    let dir_meta = std::fs::symlink_metadata(project_dir).map_err(|e| io_error(project_dir, &e))?;
    if !dir_meta.is_dir() {
        return Err(Error::Value(format!("{} is not a directory", project_dir.display())));
    }
    let read_manifest = |path: &Path| -> Result<Vec<u8>> {
        let meta = std::fs::symlink_metadata(path).map_err(|e| io_error(path, &e))?;
        if meta.file_type().is_symlink() {
            return Err(Error::Value(format!("symbolic links are not allowed in Mistel projects: {}", path.display())));
        }
        if meta.len() > MAX_MANIFEST_BYTES as u64 {
            return Err(Error::Value(format!(
                "{}: size {} bytes exceeds limit of {MAX_MANIFEST_BYTES} bytes",
                path.display(),
                meta.len()
            )));
        }
        read(path)
    };
    let mistel_path = project_dir.join("mistel.toml");
    if mistel_path.is_file() {
        return parse_mistel_project_bytes(&read_manifest(&mistel_path)?);
    }
    let kit_path = project_dir.join("kit.toml");
    if kit_path.is_file() {
        return parse_legacy_kit_project_bytes(&read_manifest(&kit_path)?);
    }
    Err(Error::Value(format!("Mistel project {} is missing mistel.toml (or legacy kit.toml)", project_dir.display())))
}

/// Loads and validates a Mistel project directory (`mistel.toml` or legacy `kit.toml`),
/// returning its parsed [`MistelProject`] metadata.
pub fn load_project(project_dir: &Path) -> Result<MistelProject> {
    Ok(validate_project_tree(project_dir)?.project)
}

fn normalize_init_targets(raw: &[String]) -> Result<Vec<String>> {
    if raw.is_empty() {
        return Ok(vec!["peanuts".to_string()]);
    }
    let mut out = Vec::new();
    for item in raw {
        let norm = item.trim().to_ascii_lowercase();
        if !matches!(norm.as_str(), "peanuts" | "mnmf") {
            return Err(Error::Value(format!("unsupported init target {item:?}; expected \"peanuts\" or \"mnmf\"")));
        }
        if !out.contains(&norm) {
            out.push(norm);
        }
    }
    Ok(out)
}

fn select_romfs_marker(sample_files: &[String]) -> Option<String> {
    let preferred_suffixes =
        [".pak", "globalgamemanagers", ".msbt", ".byml", ".bgyml", ".bfsar", ".bflyt", ".szs", ".zs"];
    let preferred = sample_files.iter().find(|p| {
        let lower = p.to_ascii_lowercase();
        preferred_suffixes.iter().any(|s| lower.ends_with(s)) && is_valid_rel_path(p, false) && !is_forbidden_entry(p)
    });
    preferred
        .cloned()
        .or_else(|| sample_files.iter().find(|p| is_valid_rel_path(p, false) && !is_forbidden_entry(p)).cloned())
}

fn parse_explicit_title_id(raw: Option<&str>) -> Result<Option<String>> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if !is_hex(trimmed, 16, 16, false) {
        return Err(Error::Value(format!("title_id {trimmed:?} must be 16 hexadecimal digits")));
    }
    Ok(Some(trimmed.to_ascii_uppercase()))
}

struct ScaffoldParams<'a> {
    project_dir: &'a Path,
    opts: &'a ProjectInitOptions,
    title_id: String,
    engine: String,
    romfs_marker: Option<String>,
    main_build_id: Option<String>,
    sdk_build_id: Option<String>,
    summary: String,
    warnings: Vec<String>,
}

fn scaffold_project(params: ScaffoldParams<'_>) -> Result<ProjectInitReport> {
    let ScaffoldParams {
        project_dir,
        opts,
        title_id,
        engine,
        romfs_marker,
        main_build_id,
        sdk_build_id,
        summary,
        warnings,
    } = params;

    let targets = normalize_init_targets(&opts.targets)?;
    let has_peanuts = targets.iter().any(|t| t == "peanuts");
    let has_mnmf = targets.iter().any(|t| t == "mnmf");

    let manifest_path = project_dir.join("mistel.toml");
    if manifest_path.exists() && !opts.force {
        return Err(Error::Value(format!("{} already exists (pass force=true to overwrite)", manifest_path.display())));
    }

    let proj_name = opts
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("Game {title_id}"));
    let proj_id = format!("mistel/{}", title_id.to_ascii_lowercase());

    let mut mistel_toml = String::new();
    mistel_toml.push_str("format = \"mistel-project/1\"\n");
    mistel_toml.push_str(&format!("id = {}\n", string(&proj_id)));
    mistel_toml.push_str(&format!("title_id = {}\n", string(&title_id)));
    mistel_toml.push_str(&format!("name = {}\n", string(&proj_name)));
    mistel_toml.push_str("version = \"0.1.0\"\n");
    mistel_toml.push_str(&format!("summary = {}\n", string(&summary)));

    mistel_toml.push_str("\n[game]\n");
    mistel_toml.push_str("platform = \"switch\"\n");
    mistel_toml.push_str(&format!("program_id = {}\n", string(&title_id)));
    mistel_toml.push_str(&format!("engine = {}\n", string(&engine)));
    push_kv_opt(&mut mistel_toml, "romfs_marker", romfs_marker.as_deref());

    if let Some(main_bid) = main_build_id {
        let ver_label = opts.version.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("1.0.0").to_string();
        let mut builds_map = BTreeMap::new();
        builds_map.insert(
            ver_label.clone(),
            ProjectBuild {
                version: ver_label,
                main: main_bid,
                sdk: sdk_build_id,
                status: "experimental".to_string(),
                shaders: if has_peanuts { Some("base".to_string()) } else { None },
                seeds: None,
            },
        );
        push_builds_section(&mut mistel_toml, &builds_map, has_peanuts);
    }

    let caps = ProjectCapabilities {
        runtime_tuning: true,
        typed_patches: true,
        raw_code_cuts: false,
        content_recipes: true,
        native_screen_fill: true,
        custom_readers: false,
        anchors: false,
    };
    push_capabilities_section(&mut mistel_toml, &caps);

    if has_peanuts {
        mistel_toml.push_str("\n[targets.peanuts]\n");
        mistel_toml.push_str("core_api = 2\n");
        mistel_toml.push_str("min_app = \"0.3.0\"\n");
        mistel_toml.push_str(&format!("profile_schema = {PROFILE_SCHEMA}\n"));
        mistel_toml.push_str(&format!("shader_chain = {SHADER_CHAIN}\n"));
        mistel_toml.push_str(&format!("engine_baseline = {ENGINE_BASELINE}\n"));
    }
    if has_mnmf {
        mistel_toml.push_str("\n[targets.mnmf]\n");
        mistel_toml.push_str("kinds = [\"content\"]\n");
    }

    let compat_toml = "\
format = \"pnk-compat/1\"\n\
\n\
[overall]\n\
status = \"boots\"\n\
confidence = \"experimental\"\n\
tested_versions = []\n\
summary = \"Starter compatibility report ready for device verification.\"\n";

    let screen_toml = "\
format = \"pnk-display/1\"\n\
\n\
[support]\n\
min_aspect = 1.0\n\
max_aspect = 2.4\n\
modes = [\"native_fill\", \"16:9\"]\n\
grade = \"full\"\n\
respect_safe_insets = true\n\
\n\
[resolution]\n\
strategy = \"hor_plus_vert_plus\"\n\
base_handheld = [1280, 720]\n\
base_docked = [1920, 1080]\n\
align = 8\n\
\n\
[camera]\n\
wider_fov_mode = \"maintain_y_fov\"\n\
taller_fov_mode = \"maintain_x_fov\"\n\
unconstrain_aspect = true\n\
movies = \"aspect_fit\"\n";

    let mut files_to_write: Vec<(&str, Vec<u8>)> =
        vec![("mistel.toml", mistel_toml.into_bytes()), ("compat.toml", compat_toml.as_bytes().to_vec())];
    if has_peanuts {
        let game_tsv = format!("title\t{title_id}\nengine\t{engine}\n");
        files_to_write.push(("display/screen.toml", screen_toml.as_bytes().to_vec()));
        files_to_write.push(("profile/game.tsv", game_tsv.into_bytes()));
    }

    for (rel, _) in &files_to_write {
        if !is_valid_rel_path(rel, false) || is_forbidden_entry(rel) {
            return Err(Error::Value(format!("refusing unsafe or forbidden scaffold entry {rel:?}")));
        }
    }

    std::fs::create_dir_all(project_dir).map_err(|e| io_error(project_dir, &e))?;
    std::fs::create_dir_all(project_dir.join("content")).map_err(|e| io_error(&project_dir.join("content"), &e))?;
    if has_peanuts {
        std::fs::create_dir_all(project_dir.join("display")).map_err(|e| io_error(&project_dir.join("display"), &e))?;
        std::fs::create_dir_all(project_dir.join("profile")).map_err(|e| io_error(&project_dir.join("profile"), &e))?;
    }

    let mut created_files = Vec::with_capacity(files_to_write.len());
    for (rel, bytes) in &files_to_write {
        let dest = project_dir.join(rel);
        write_atomic(&dest, bytes)?;
        created_files.push((*rel).to_string());
    }
    created_files.sort();

    // Validate the generated tree, zero-game-data contract, and starter pnk manifests.
    let loaded = load_project(project_dir)?;
    let tree = validate_project_tree(project_dir)?;
    pnk::parse_compat_report(compat_toml.as_bytes())?;
    if has_peanuts {
        pnk::parse_screen_config(screen_toml.as_bytes())?;
    }

    Ok(ProjectInitReport {
        ok: true,
        project_dir: project_dir.to_path_buf(),
        manifest_path,
        title_id: loaded.title_id,
        builds: tree.project.builds.keys().cloned().collect(),
        targets,
        created_files,
        warnings,
    })
}

/// Scaffolds a clean, zero-game-data `mistel-project/1` tree at `project_dir` by inspecting
/// `dump_dir` in strictly read-only mode, then validates the generated project before returning.
pub fn init_from_dump(dump_dir: &Path, project_dir: &Path, opts: &ProjectInitOptions) -> Result<ProjectInitReport> {
    let manifest_path = project_dir.join("mistel.toml");
    if manifest_path.exists() && !opts.force {
        return Err(Error::Value(format!("{} already exists (pass force=true to overwrite)", manifest_path.display())));
    }

    let override_tid = parse_explicit_title_id(opts.title_id.as_deref())?;
    let dump = crate::dump::inspect_dump(dump_dir)?;
    let mut warnings = dump.warnings.clone();

    let title_id = if let Some(tid) = override_tid {
        tid
    } else {
        match dump.title_id.as_deref() {
            Some(tid) if is_hex(tid, 16, 16, false) => tid.to_ascii_uppercase(),
            _ => {
                warnings.push(
                    "could not detect 16-hex Title ID from dump path; using placeholder 0100000000000000".to_string(),
                );
                "0100000000000000".to_string()
            }
        }
    };

    let main_build_id = dump
        .main_build_id_16
        .clone()
        .or_else(|| dump.main_build_id_32.clone())
        .or_else(|| dump.main_build_id_short.clone());
    let sdk_build_id = dump
        .modules
        .iter()
        .find(|m| m.name == "sdk")
        .and_then(|m| m.build_id_16.clone().or_else(|| m.build_id_32.clone()).or_else(|| m.build_id_short.clone()));
    if main_build_id.is_none() {
        warnings.push("no readable main NSO0 build ID found in dump; [builds] left empty".to_string());
    }

    let engine = dump.romfs.engine_hint.as_deref().unwrap_or("unknown").to_string();
    let romfs_marker = select_romfs_marker(&dump.romfs.sample_files);
    let summary = format!("Starter Mistel project initialized from local dump {title_id}.");

    scaffold_project(ScaffoldParams {
        project_dir,
        opts,
        title_id,
        engine,
        romfs_marker,
        main_build_id,
        sdk_build_id,
        summary,
        warnings,
    })
}

/// Scaffolds a valid, zero-game-data `mistel-project/1` project directory without needing a dump folder yet.
pub fn init_blank(project_dir: &Path, opts: &ProjectInitOptions) -> Result<ProjectInitReport> {
    let mut warnings = Vec::new();
    let title_id = match parse_explicit_title_id(opts.title_id.as_deref())? {
        Some(tid) => tid,
        None => {
            warnings.push(
                "no Title ID provided; using placeholder 0100000000000000 (update in mistel.toml or link a dump later)"
                    .to_string(),
            );
            "0100000000000000".to_string()
        }
    };

    scaffold_project(ScaffoldParams {
        project_dir,
        opts,
        title_id,
        engine: "unknown".to_string(),
        romfs_marker: None,
        main_build_id: None,
        sdk_build_id: None,
        summary: "Starter Mistel project ready for configuration or dump linking.".to_string(),
        warnings,
    })
}

/// Checks that `output_path` is not placed inside `project_dir` when writing to disk.
pub fn ensure_output_outside_project(project_dir: &Path, output_path: &Path) -> Result<()> {
    if let Ok(canon_proj) = std::fs::canonicalize(project_dir) {
        if let Some(parent) = output_path.parent() {
            let check_parent = if parent.as_os_str().is_empty() { Path::new(".") } else { parent };
            if let Ok(canon_parent) = std::fs::canonicalize(check_parent) {
                if canon_parent.starts_with(&canon_proj) {
                    return Err(Error::coded(
                        "export.output_inside",
                        "output_path must not be placed inside project_dir",
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Writes a deterministic ZIP archive with optional per-entry Deflate compression.
pub fn write_deterministic_zip(entries: &[(&str, &[u8], bool)], max_archive_bytes: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for &(name, data, allow_deflate) in entries {
        let offset =
            u32::try_from(out.len()).map_err(|_| Error::Value("archive offset exceeds 32-bit ZIP limit".into()))?;
        let crc = mncf::zip::crc32(data);
        let (method, payload): (u16, Vec<u8>) = if allow_deflate {
            let deflated = miniz_oxide::deflate::compress_to_vec(data, 6);
            if deflated.len() < data.len() {
                (8, deflated)
            } else {
                (0, data.to_vec())
            }
        } else {
            (0, data.to_vec())
        };

        let packed_len = u32::try_from(payload.len())
            .map_err(|_| Error::Value(format!("{name}: compressed entry exceeds 32-bit ZIP limit")))?;
        let raw_len = u32::try_from(data.len())
            .map_err(|_| Error::Value(format!("{name}: uncompressed entry exceeds 32-bit ZIP limit")))?;
        let name_len = u16::try_from(name.len())
            .map_err(|_| Error::Value(format!("{name}: entry name exceeds 16-bit ZIP limit")))?;

        let mut head = Vec::with_capacity(26);
        head.extend_from_slice(&20u16.to_le_bytes()); // version needed: 2.0
        head.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 filename flag (bit 11)
        head.extend_from_slice(&method.to_le_bytes());
        head.extend_from_slice(&[0, 0, 0x21, 0]); // 00:00, 1980-01-01
        head.extend_from_slice(&crc.to_le_bytes());
        head.extend_from_slice(&packed_len.to_le_bytes());
        head.extend_from_slice(&raw_len.to_le_bytes());
        head.extend_from_slice(&name_len.to_le_bytes());
        head.extend_from_slice(&0u16.to_le_bytes()); // extra len

        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&head);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&payload);

        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&[20, 3]); // made by: version 2.0, Unix
        central.extend_from_slice(&head);
        central.extend_from_slice(&[0, 0, 0, 0, 0, 0]); // comment, disk, internal attrs
        central.extend_from_slice(&(0o644u32 << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }

    let cd_offset = u32::try_from(out.len())
        .map_err(|_| Error::Value("central directory offset exceeds 32-bit ZIP limit".into()))?;
    let cd_size =
        u32::try_from(central.len()).map_err(|_| Error::Value("central directory exceeds 32-bit ZIP limit".into()))?;
    let count = u16::try_from(entries.len())
        .map_err(|_| Error::Value("archive entry count exceeds 16-bit ZIP limit".into()))?;

    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&[0, 0]);

    if out.len() > max_archive_bytes {
        return Err(Error::Value(format!(
            "exported archive ({} bytes) exceeds maximum size of {max_archive_bytes} bytes",
            out.len()
        )));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "mistel-project-{tag}-{}-{}",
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

    #[test]
    fn parses_mistel_project_and_legacy_kit() {
        let mistel_toml = br#"format = "mistel-project/1"
id = "example/0100000000abc000"
title_id = "0100000000ABC000"
name = "Universal Quest"
version = "1.0.0"
authors = ["tester"]
license = "MIT"
summary = "Runtime-agnostic project manifest."

[game]
platform = "switch"
program_id = "0100000000ABC000"
engine = "ue4"
category = "action"
romfs_marker = "Example/Content/Paks/Example-Switch.pak"

[builds."1.0.2"]
main = "A1B2C3D4E5F6071899AABBCCDDEEFF00"
status = "verified"
shaders = "base"

[capabilities]
runtime_tuning = true
typed_patches = true
content_recipes = true
native_screen_fill = true

[targets.peanuts]
core_api = 2
min_app = "0.3.0"
profile_schema = 8
shader_chain = 2

[targets.mnmf]
kinds = ["ui", "text"]
part_id = "ui-labels"
part_name = "UI Labels"
"#;
        let proj = parse_mistel_project_bytes(mistel_toml).unwrap();
        assert_eq!(proj.source_format, ProjectSourceFormat::MistelProject1);
        assert_eq!(proj.game.platform, "switch");
        assert_eq!(proj.peanuts.as_ref().unwrap().core_api, Some(2));
        assert_eq!(proj.mnmf.as_ref().unwrap().kinds, vec!["ui", "text"]);
        assert!(pnk::parse_kit_manifest(&[
            proj.to_peanuts_kit_toml_base(),
            b"\n[modules]\nprofile = { sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\", impact = \"code\" }\n".to_vec()
        ].concat()).is_ok());

        let legacy_kit = br#"format = "pnk/1"
id = "peanuts/0100000000abc000"
title_id = "0100000000ABC000"
name = "Legacy Kit"
version = "1.0.0"

[abi]
core_api = 2
min_app = "0.3.0"
profile_schema = 8
shader_chain = 2

[game]
program_id = "0100000000ABC000"
engine = "ue4"

[capabilities]
runtime_tuning = true
"#;
        let legacy = parse_legacy_kit_project_bytes(legacy_kit).unwrap();
        assert_eq!(legacy.source_format, ProjectSourceFormat::LegacyPnk1);
        assert_eq!(legacy.game.platform, "switch");
        assert_eq!(legacy.peanuts.as_ref().unwrap().profile_schema, Some(8));
    }

    #[test]
    fn validate_project_tree_rejects_game_files_and_keys() {
        for bad in ["content/game.nso", "prod.keys", "seeds/secret.keys", "profile/title.nsp"] {
            let root = temp_dir("bad-entry");
            write_file(
                &root.join("mistel.toml"),
                b"format = \"mistel-project/1\"\nid = \"example/0100000000abc000\"\ntitle_id = \"0100000000ABC000\"\nname = \"Bad\"\nversion = \"1.0.0\"\n[game]\nplatform = \"switch\"\nengine = \"ue4\"\n",
            );
            write_file(&root.join(bad), b"forbidden");
            let err = validate_project_tree(&root).unwrap_err();
            assert!(err.to_string().contains("zero-game-data"), "got: {err}");
            std::fs::remove_dir_all(&root).unwrap();
        }
    }

    fn synthetic_nso_bytes(build_id: &[u8; 32]) -> Vec<u8> {
        let mut buf = vec![0u8; 0x120];
        buf[0..4].copy_from_slice(b"NSO0");
        buf[0x10..0x14].copy_from_slice(&0x100u32.to_le_bytes());
        buf[0x18..0x1C].copy_from_slice(&0x10u32.to_le_bytes());
        buf[0x20..0x24].copy_from_slice(&0x110u32.to_le_bytes());
        buf[0x24..0x28].copy_from_slice(&0x1000u32.to_le_bytes());
        buf[0x28..0x2C].copy_from_slice(&0x10u32.to_le_bytes());
        buf[0x30..0x34].copy_from_slice(&0x120u32.to_le_bytes());
        buf[0x34..0x38].copy_from_slice(&0x2000u32.to_le_bytes());
        buf[0x40..0x60].copy_from_slice(build_id);
        buf
    }

    fn create_synthetic_dump_dir(root: &Path) -> PathBuf {
        let dump = root.join("0100000000ABC000");
        let exefs = dump.join("exefs");
        let romfs = dump.join("romfs").join("Example").join("Content").join("Paks");
        std::fs::create_dir_all(&exefs).unwrap();
        std::fs::create_dir_all(&romfs).unwrap();

        let mut main_bid = [0u8; 32];
        main_bid[..16].copy_from_slice(&[
            0xA1, 0xB2, 0xC3, 0xD4, 0xE5, 0xF6, 0x07, 0x18, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF, 0x00,
        ]);
        let mut sdk_bid = [0u8; 32];
        sdk_bid[..16].copy_from_slice(&[
            0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0x00, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF,
        ]);
        write_file(&exefs.join("main"), &synthetic_nso_bytes(&main_bid));
        write_file(&exefs.join("sdk"), &synthetic_nso_bytes(&sdk_bid));
        write_file(&romfs.join("Example-Switch.pak"), b"synthetic pak");
        dump
    }

    #[test]
    fn init_from_dump_scaffolds_universal_project_and_exports_both_targets() {
        let root = temp_dir("init-e2e");
        let dump = create_synthetic_dump_dir(&root);
        let project_dir = root.join("scaffolded-project");

        let kit_default =
            init_from_dump(&dump, &project_dir.join("kit-default"), &ProjectInitOptions::default()).unwrap();
        assert_eq!(kit_default.targets, vec!["peanuts"]);
        let _ = std::fs::remove_dir_all(project_dir.join("kit-default"));

        let report = init_from_dump(
            &dump,
            &project_dir,
            &ProjectInitOptions {
                name: None,
                title_id: None,
                targets: vec!["peanuts".to_string(), "mnmf".to_string()],
                version: Some("1.0.0".to_string()),
                force: false,
            },
        )
        .unwrap();
        assert!(report.ok);
        assert_eq!(report.title_id, "0100000000ABC000");
        assert_eq!(report.builds, vec!["1.0.0"]);
        assert_eq!(report.targets, vec!["peanuts", "mnmf"]);
        assert_eq!(report.created_files, vec!["compat.toml", "display/screen.toml", "mistel.toml", "profile/game.tsv"]);
        assert!(project_dir.join("content").is_dir());

        // Zero CR bytes in generated manifests.
        for rel in &report.created_files {
            let bytes = std::fs::read(project_dir.join(rel)).unwrap();
            assert!(!bytes.contains(&b'\r'), "{rel} must use LF line endings only");
        }

        let loaded = load_project(&project_dir).unwrap();
        assert_eq!(loaded.game.engine, "ue4");
        assert_eq!(loaded.game.romfs_marker.as_deref(), Some("Example/Content/Paks/Example-Switch.pak"));
        assert!(loaded.capabilities.content_recipes);
        assert!(loaded.capabilities.native_screen_fill);
        assert!(loaded.capabilities.runtime_tuning);
        assert!(loaded.capabilities.typed_patches);
        assert!(!loaded.capabilities.raw_code_cuts);
        assert_eq!(loaded.builds["1.0.0"].main, "A1B2C3D4E5F6071899AABBCCDDEEFF00");
        assert_eq!(loaded.builds["1.0.0"].sdk.as_deref(), Some("11223344556677889900AABBCCDDEEFF"));

        // Export to both peanuts (.pnk) and mnmf (.mnmf) and verify both against the dump.
        let reg = crate::targets::TargetRegistry::with_defaults();
        let pnk_out = root.join("scaffolded.pnk");
        let mnmf_out = root.join("scaffolded.mnmf");

        let exp_pnk = reg.export("peanuts", &project_dir, &pnk_out, false).unwrap();
        assert!(exp_pnk.ok && exp_pnk.written && !exp_pnk.signed);
        let exp_mnmf = reg.export("mnmf", &project_dir, &mnmf_out, false).unwrap();
        assert!(exp_mnmf.ok && exp_mnmf.written && !exp_mnmf.signed);

        let ver_pnk = crate::targets::verify_artifact(&pnk_out, Some(&dump), None).unwrap();
        assert!(ver_pnk.ok, "pnk verify errors: {:?}", ver_pnk.errors);
        assert_eq!(ver_pnk.identity.title_id.as_deref(), Some("0100000000ABC000"));
        assert_eq!(ver_pnk.details["dumpMatch"]["matchedBuildVersion"], "1.0.0");

        let ver_mnmf = crate::targets::verify_artifact(&mnmf_out, Some(&dump), None).unwrap();
        assert!(ver_mnmf.ok, "mnmf verify errors: {:?}", ver_mnmf.errors);
        assert_eq!(ver_mnmf.identity.title_id.as_deref(), Some("0100000000ABC000"));
        assert_eq!(ver_mnmf.details["dumpMatch"]["matchedBuildVersion"], "1.0.0");

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn init_from_dump_refuses_overwrite_without_force_and_honors_force() {
        let root = temp_dir("init-force");
        let dump = create_synthetic_dump_dir(&root);
        let project_dir = root.join("proj");

        let first = init_from_dump(&dump, &project_dir, &ProjectInitOptions::default()).unwrap();
        assert!(first.ok);
        let manifest_before = std::fs::read(&first.manifest_path).unwrap();

        let err = init_from_dump(&dump, &project_dir, &ProjectInitOptions::default()).unwrap_err();
        assert!(err.to_string().contains("already exists"), "got: {err}");
        assert_eq!(std::fs::read(&first.manifest_path).unwrap(), manifest_before);

        let forced = init_from_dump(
            &dump,
            &project_dir,
            &ProjectInitOptions {
                name: Some("Custom Quest".to_string()),
                title_id: None,
                targets: vec!["mnmf".to_string()],
                version: Some("1.2.0".to_string()),
                force: true,
            },
        )
        .unwrap();
        assert!(forced.ok);
        assert_eq!(forced.targets, vec!["mnmf"]);
        assert_eq!(forced.builds, vec!["1.2.0"]);
        assert!(!forced.created_files.contains(&"display/screen.toml".to_string()));
        let reloaded = load_project(&project_dir).unwrap();
        assert_eq!(reloaded.name, "Custom Quest");
        assert!(reloaded.peanuts.is_none());
        assert!(reloaded.mnmf.is_some());

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn init_blank_scaffolds_valid_project_without_dump() {
        let root = std::env::temp_dir().join(format!("mistel-init-blank-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);

        let proj_explicit = root.join("explicit");
        let rep = init_blank(
            &proj_explicit,
            &ProjectInitOptions {
                name: Some("My Game".to_string()),
                title_id: Some("0100123456789abc".to_string()),
                targets: vec!["peanuts".to_string()],
                version: None,
                force: false,
            },
        )
        .unwrap();
        assert!(rep.ok);
        assert_eq!(rep.title_id, "0100123456789ABC");
        assert!(rep.builds.is_empty());
        assert!(rep.warnings.is_empty());
        let loaded = load_project(&proj_explicit).unwrap();
        assert_eq!(loaded.name, "My Game");
        assert_eq!(loaded.title_id, "0100123456789ABC");
        validate_project_tree(&proj_explicit).unwrap();

        let proj_default = root.join("default-tid");
        let rep2 = init_blank(&proj_default, &ProjectInitOptions::default()).unwrap();
        assert!(rep2.ok);
        assert_eq!(rep2.title_id, "0100000000000000");
        assert!(rep2.warnings.iter().any(|w| w.contains("placeholder 0100000000000000")));
        validate_project_tree(&proj_default).unwrap();

        let bad_tid = init_blank(
            &root.join("bad-tid"),
            &ProjectInitOptions { title_id: Some("not-hex".to_string()), ..ProjectInitOptions::default() },
        );
        assert!(bad_tid.is_err());

        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(test)]
mod device_report_tests {
    use super::*;

    #[test]
    fn device_reports_append_and_bad_ones_leave_the_file_alone() {
        let dir = std::env::temp_dir().join(format!("mistel-device-report-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let start = "format = \"pnk-compat/1\"\n\n[overall]\nstatus = \"boots\"\nconfidence = \"experimental\"\n";
        std::fs::write(dir.join("compat.toml"), start).unwrap();
        let draft = DeviceReportDraft {
            device: "Example Handheld".into(),
            soc: None,
            gpu: Some("Example GPU".into()),
            driver: Some("Example driver".into()),
            game_version: "1.0.2".into(),
            kit_version: Some("1.0.1".into()),
            app_version: None,
            status: "playable".into(),
            fps_avg: Some(59.64),
            fps_p1: Some(f64::NAN),
            temp_c_avg: Some(44.8),
            temp_c_peak: Some(46.2),
            power_w_avg: Some(5.45),
            cpu_frame_ms: None,
            gpu_frame_ms: None,
            ram_peak_mb: Some(1840.0),
            ram_drift_mb_per_min: Some(0.12),
            render_passes_avg: None,
            screen_shape: Some("20:9".into()),
            tested_on: None,
            notes: None,
        };
        let text = append_device_report(&dir, &draft).unwrap();
        assert!(text.contains("[[device_reports]]\ndevice = \"Example Handheld\""));
        assert!(text.contains("fps_avg = 59.6\n"));
        assert!(text.contains("temp_c_avg = 44.80\n"));
        assert!(text.contains("power_w_avg = 5.45\n"));
        assert!(text.contains("ram_peak_mb = 1840.00\n"));
        assert!(text.contains("ram_drift_mb_per_min = 0.12\n"));
        assert!(!text.contains("fps_p1"));
        assert_eq!(std::fs::read_to_string(dir.join("compat.toml")).unwrap(), text);

        let bad = DeviceReportDraft { status: "great".into(), ..draft };
        let err = append_device_report(&dir, &bad).unwrap_err();
        assert_eq!(err.code(), Some("compat.invalid"));
        assert_eq!(std::fs::read_to_string(dir.join("compat.toml")).unwrap(), text);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn catalog_repo_only_sidecars_are_allowed_and_excluded_from_tree() {
        let dir = std::env::temp_dir().join(format!("mistel-repo-only-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        init_blank(&dir, &ProjectInitOptions { title_id: Some("0100000000ABC000".into()), ..Default::default() })
            .unwrap();
        std::fs::write(dir.join("README.md"), "# Example kit\n").unwrap();
        std::fs::write(dir.join("NOTES.tsv"), "version\tdate\tnote\n1.0.0\t2026-12-25\tInitial\n").unwrap();
        std::fs::create_dir_all(dir.join("extra")).unwrap();
        std::fs::write(dir.join("extra").join("helper.py"), "# helper\n").unwrap();

        let tree = validate_project_tree(&dir).unwrap();
        assert!(!tree.files.contains_key("README.md"));
        assert!(!tree.files.contains_key("NOTES.tsv"));
        assert!(!tree.files.keys().any(|k| k.starts_with("extra/")));

        // Unrecognized directories like dist/ are still rejected.
        std::fs::create_dir_all(dir.join("dist")).unwrap();
        std::fs::write(dir.join("dist").join("out.bin"), b"x").unwrap();
        assert!(validate_project_tree(&dir).is_err());
        std::fs::remove_dir_all(dir.join("dist")).unwrap();

        // Forbidden files inside extra/ are still rejected by zero-game-data checks.
        std::fs::write(dir.join("extra").join("prod.keys"), b"secret").unwrap();
        assert!(validate_project_tree(&dir).is_err());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
