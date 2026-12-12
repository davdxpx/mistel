//! Universal, runtime-agnostic Mistel project model (`mistel.toml`, `mistel-project/1`)
//! with backwards-compatible loading for legacy `kit.toml` (`pnk/1`) folders and centralized
//! zero-game-data and path-safety enforcement.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mncf::value::{Table, Value};
use mncf::write::{key, string};
use serde::{Deserialize, Serialize};

use crate::error::{io_error, read, Error, Result};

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

/// Canonical module directories recognized inside a Mistel project folder.
pub const MODULE_DIRS: [&str; 9] =
    ["profile", "shaders", "seeds", "display", "presets", "ux", "content", "mods", "readers"];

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

/// Optional Peanuts Native adapter settings under `[targets.peanuts]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeanutsTargetConfig {
    pub core_api: Option<u32>,
    pub min_app: Option<String>,
    pub profile_schema: Option<u32>,
    pub shader_chain: Option<u32>,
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
        let profile_schema = p.and_then(|c| c.profile_schema).unwrap_or(7);
        let shader_chain = p.and_then(|c| c.shader_chain).unwrap_or(1);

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

        out.push_str("\n[game]\n");
        out.push_str(&format!("program_id = {}\n", string(&self.game.program_id)));
        out.push_str(&format!("engine = {}\n", string(&self.game.engine)));
        push_kv_opt(&mut out, "category", self.game.category.as_deref());
        push_kv_opt(&mut out, "romfs_marker", self.game.romfs_marker.as_deref());

        push_builds_section(&mut out, &self.builds, true);
        push_capabilities_section(&mut out, &self.capabilities);

        out.into_bytes()
    }

    /// Emits a runtime-agnostic `mod.toml` (`mnmf/1`) for the `.mnmf` target.
    pub fn to_mnmf_mod_toml(&self) -> Vec<u8> {
        let mut out = String::new();
        out.push_str("format = \"mnmf/1\"\n");
        out.push_str(&format!("id = {}\n", string(&self.id)));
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
        push_capabilities_section(&mut out, &self.capabilities);

        out.into_bytes()
    }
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
                if prefix.is_empty() && !MODULE_DIRS.contains(&name) {
                    return Err(Error::Value(format!(
                        "unrecognized top-level directory {name:?} in Mistel project (expected module directories such as profile/, shaders/, seeds/, display/, presets/, ux/, content/, mods/, readers/)"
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
                if prefix.is_empty() && !matches!(name, "mistel.toml" | "kit.toml" | "compat.toml") {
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
        let single_limit = if is_manifest_or_tsv(rel) { MAX_MANIFEST_BYTES } else { MAX_UNPACKED_BYTES };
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

/// Checks that `output_path` is not placed inside `project_dir` when writing to disk.
pub fn ensure_output_outside_project(project_dir: &Path, output_path: &Path) -> Result<()> {
    if let Ok(canon_proj) = std::fs::canonicalize(project_dir) {
        if let Some(parent) = output_path.parent() {
            let check_parent = if parent.as_os_str().is_empty() { Path::new(".") } else { parent };
            if let Ok(canon_parent) = std::fs::canonicalize(check_parent) {
                if canon_parent.starts_with(&canon_proj) {
                    return Err(Error::Value("output_path must not be placed inside project_dir".into()));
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
profile_schema = 7
shader_chain = 1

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
profile_schema = 7
shader_chain = 1

[game]
program_id = "0100000000ABC000"
engine = "ue4"

[capabilities]
runtime_tuning = true
"#;
        let legacy = parse_legacy_kit_project_bytes(legacy_kit).unwrap();
        assert_eq!(legacy.source_format, ProjectSourceFormat::LegacyPnk1);
        assert_eq!(legacy.game.platform, "switch");
        assert_eq!(legacy.peanuts.as_ref().unwrap().profile_schema, Some(7));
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
}
