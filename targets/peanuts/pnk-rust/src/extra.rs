//! Parsers for `profile/anchors.toml` (`pnk-anchors/1`), `display/screen.toml` (`pnk-display/1`),
//! and `content/*.toml` (`mistel-content-patch/1`).

use mncf::value::Value;

use crate::error::PnkError;
use crate::manifest::{
    opt_bool, opt_f64, opt_str, opt_str_list, opt_table, parse_strict_toml, req_str, req_table, Capabilities,
};
use crate::patches::{parse_hex_bytes, parse_site, PatchSite};

/// Anchor category in `profile/anchors.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorKind {
    CodeHook,
    DataPtr,
    ObsGate,
}

impl AnchorKind {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "code_hook" => Self::CodeHook,
            "data_ptr" => Self::DataPtr,
            "obs_gate" => Self::ObsGate,
            _ => return None,
        })
    }
}

/// One named game anchor in `profile/anchors.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchorEntry {
    pub name: String,
    pub kind: AnchorKind,
    pub module: String,
    pub build: Option<String>,
    pub site: PatchSite,
    pub expect: Vec<u8>,
    pub pattern: Option<Vec<Option<u8>>>,
    pub abi: Option<String>,
    pub summary: Option<String>,
}

/// Parsed `profile/anchors.toml` (`pnk-anchors/1`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AnchorsManifest {
    pub anchors: Vec<AnchorEntry>,
}

/// Parses `profile/anchors.toml` and enforces `capabilities.anchors`.
pub fn parse_anchors_with_capabilities(bytes: &[u8], caps: &Capabilities) -> Result<AnchorsManifest, PnkError> {
    let doc = parse_strict_toml(bytes, "pnk-anchors/1", "profile/anchors.toml")?;
    let mut anchors = Vec::new();
    if let Some(arr) = doc.get("anchor") {
        let items =
            arr.as_array().ok_or_else(|| PnkError::new("schema:anchor", "`anchor` must be an array of tables"))?;
        for (idx, item) in items.iter().enumerate() {
            let scope = format!("anchor[{}]", idx);
            let t = item.as_table().ok_or_else(|| PnkError::new("schema:anchor", "entry must be a table"))?;
            let name = req_str(t, "name", &scope)?.to_string();
            let kind_s = req_str(t, "kind", &scope)?;
            let kind = AnchorKind::parse(kind_s)
                .ok_or_else(|| PnkError::new("schema:anchor.kind", format!("unknown anchor kind {:?}", kind_s)))?;
            let module = opt_str(t, "module", &scope)?.unwrap_or("main").to_string();
            let build = opt_str(t, "build", &scope)?.map(str::to_string);
            let site_val = t.get("site").ok_or_else(|| PnkError::new("schema:anchor.site", "missing `site`"))?;
            let site = parse_site(site_val, &scope)?;
            let expect_s = req_str(t, "expect", &scope)?;
            let expect = parse_hex_bytes(expect_s)
                .ok_or_else(|| PnkError::new("schema:anchor.expect", "invalid hex bytes in `expect`"))?;
            let pattern = match t.get("pattern") {
                None => None,
                Some(v) => Some(
                    mncf::scalar::parse_pattern(v)
                        .ok_or_else(|| PnkError::new("schema:anchor.pattern", "invalid byte pattern"))?,
                ),
            };
            let abi = opt_str(t, "abi", &scope)?.map(str::to_string);
            let summary = opt_str(t, "summary", &scope)?.map(str::to_string);
            anchors.push(AnchorEntry { name, kind, module, build, site, expect, pattern, abi, summary });
        }
    }
    if !caps.anchors && !anchors.is_empty() {
        return Err(PnkError::new(
            "capability",
            "profile/anchors.toml defines anchors but capabilities.anchors is false",
        ));
    }
    Ok(AnchorsManifest { anchors })
}

/// Native screen fill grade in `display/screen.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenFillGrade {
    Full,
    PillarboxUi,
    ThreeDOnly,
}

impl ScreenFillGrade {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "full" => Self::Full,
            "pillarbox-ui" => Self::PillarboxUi,
            "3d-only" => Self::ThreeDOnly,
            _ => return None,
        })
    }
}

/// Replay-level quad cover/fit rule in `display/screen.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayRule {
    pub name: String,
    pub vs_hashes: Vec<String>,
    pub action: String,
}

/// Parsed `display/screen.toml` (`pnk-display/1`).
#[derive(Debug, Clone, PartialEq)]
pub struct ScreenConfig {
    pub min_aspect: f64,
    pub max_aspect: f64,
    pub modes: Vec<String>,
    pub grade: ScreenFillGrade,
    pub respect_safe_insets: bool,
    pub resolution_strategy: Option<String>,
    pub base_handheld: [u32; 2],
    pub base_docked: [u32; 2],
    pub align: u32,
    pub resolution_anchor: Option<String>,
    pub wider_fov_mode: Option<String>,
    pub taller_fov_mode: Option<String>,
    pub unconstrain_aspect: bool,
    pub movies: Option<String>,
    pub ui_mode: Option<String>,
    pub engine_rules: Option<String>,
    pub safe_area_margin_pct: f64,
    pub replay_rules: Vec<ReplayRule>,
}

fn opt_res_pair(t: &mncf::value::Table, key: &str, default: [u32; 2], scope: &str) -> Result<[u32; 2], PnkError> {
    let Some(val) = t.get(key) else {
        return Ok(default);
    };
    let arr = val.as_array().ok_or_else(|| {
        PnkError::new(format!("schema:{scope}.{key}"), format!("{scope}.{key} must be a 2-element integer array"))
    })?;
    if arr.len() != 2 {
        return Err(PnkError::new(
            format!("schema:{scope}.{key}"),
            format!("{scope}.{key} must contain exactly [width, height]"),
        ));
    }
    let mut out = [0u32; 2];
    for (idx, item) in arr.iter().enumerate() {
        match item.as_int() {
            Some(v) if (1..=16384).contains(&v) => out[idx] = v as u32,
            _ => {
                return Err(PnkError::new(
                    format!("schema:{scope}.{key}"),
                    format!("{scope}.{key}[{idx}] must be an integer in 1..=16384"),
                ));
            }
        }
    }
    Ok(out)
}

fn opt_align(t: &mncf::value::Table, key: &str, default: u32, scope: &str) -> Result<u32, PnkError> {
    let Some(val) = t.get(key) else {
        return Ok(default);
    };
    match val.as_int() {
        Some(v) if (1..=256).contains(&v) => Ok(v as u32),
        _ => {
            Err(PnkError::new(format!("schema:{scope}.{key}"), format!("{scope}.{key} must be an integer in 1..=256")))
        }
    }
}

/// Parses `display/screen.toml` (`pnk-display/1`).
pub fn parse_screen_config(bytes: &[u8]) -> Result<ScreenConfig, PnkError> {
    let doc = parse_strict_toml(bytes, "pnk-display/1", "display/screen.toml")?;
    let sup = req_table(&doc, "support", "display")?;
    let min_aspect = opt_f64(sup, "min_aspect", "support")?
        .ok_or_else(|| PnkError::new("schema:support.min_aspect", "support.min_aspect is required"))?;
    let max_aspect = opt_f64(sup, "max_aspect", "support")?
        .ok_or_else(|| PnkError::new("schema:support.max_aspect", "support.max_aspect is required"))?;
    if min_aspect <= 0.0 || min_aspect > max_aspect {
        return Err(PnkError::new("schema:support", "require 0.0 < min_aspect <= max_aspect"));
    }
    let modes = opt_str_list(sup, "modes", "support")?;
    let grade_s = req_str(sup, "grade", "support")?;
    let grade = ScreenFillGrade::parse(grade_s)
        .ok_or_else(|| PnkError::new("schema:support.grade", format!("unknown display grade {:?}", grade_s)))?;
    let respect_safe_insets = opt_bool(sup, "respect_safe_insets", true, "support")?;

    let (resolution_strategy, base_handheld, base_docked, align, resolution_anchor) =
        match opt_table(&doc, "resolution", "display")? {
            Some(r) => (
                opt_str(r, "strategy", "resolution")?.map(str::to_string),
                opt_res_pair(r, "base_handheld", [1280, 720], "resolution")?,
                opt_res_pair(r, "base_docked", [1920, 1080], "resolution")?,
                opt_align(r, "align", 8, "resolution")?,
                opt_str(r, "anchor", "resolution")?.map(str::to_string),
            ),
            None => (None, [1280, 720], [1920, 1080], 8, None),
        };
    let (wider_fov_mode, taller_fov_mode, unconstrain_aspect, movies) = match opt_table(&doc, "camera", "display")? {
        Some(c) => {
            let movies = opt_str(c, "movies", "camera")?.map(str::to_string);
            if let Some(ref m) = movies {
                if !matches!(m.as_str(), "aspect_fit" | "cover") {
                    return Err(PnkError::new(
                        "schema:camera.movies",
                        format!("unknown camera.movies mode {:?} (expected \"aspect_fit\" or \"cover\")", m),
                    ));
                }
            }
            (
                opt_str(c, "wider_fov_mode", "camera")?.map(str::to_string),
                opt_str(c, "taller_fov_mode", "camera")?.map(str::to_string),
                opt_bool(c, "unconstrain_aspect", true, "camera")?,
                movies,
            )
        }
        None => (None, None, true, None),
    };
    let (ui_mode, engine_rules, safe_area_margin_pct) = match opt_table(&doc, "ui", "display")? {
        Some(u) => {
            let margin = opt_f64(u, "safe_area_margin_pct", "ui")?.unwrap_or(0.0);
            if !(0.0..=25.0).contains(&margin) {
                return Err(PnkError::new(
                    "schema:ui.safe_area_margin_pct",
                    "ui.safe_area_margin_pct must be within 0.0..=25.0",
                ));
            }
            (
                opt_str(u, "mode", "ui")?.map(str::to_string),
                opt_str(u, "engine_rules", "ui")?.map(str::to_string),
                margin,
            )
        }
        None => (None, None, 0.0),
    };

    let mut replay_rules = Vec::new();
    if let Some(arr) = doc.get("replay_rules") {
        let items = arr
            .as_array()
            .ok_or_else(|| PnkError::new("schema:replay_rules", "`replay_rules` must be an array of tables"))?;
        for (idx, item) in items.iter().enumerate() {
            let scope = format!("replay_rules[{idx}]");
            let t = item.as_table().ok_or_else(|| PnkError::new("schema:replay_rules", "entry must be a table"))?;
            let name = req_str(t, "name", &scope)?.to_string();
            let vs_hashes = opt_str_list(t, "vs_hashes", &scope)?;
            let action = req_str(t, "action", &scope)?.to_string();
            if !matches!(action.as_str(), "cover" | "center_16_9") {
                return Err(PnkError::new(
                    "schema:replay_rules.action",
                    format!("{scope}: unknown replay action {:?}", action),
                ));
            }
            replay_rules.push(ReplayRule { name, vs_hashes, action });
        }
    }

    Ok(ScreenConfig {
        min_aspect,
        max_aspect,
        modes,
        grade,
        respect_safe_insets,
        resolution_strategy,
        base_handheld,
        base_docked,
        align,
        resolution_anchor,
        wider_fov_mode,
        taller_fov_mode,
        unconstrain_aspect,
        movies,
        ui_mode,
        engine_rules,
        safe_area_margin_pct,
        replay_rules,
    })
}

/// One declarative content patch entry in `content/*.toml` (`mistel-content-patch/1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentPatch {
    pub id: String,
    pub when: Option<String>,
    pub kind: String,
    pub target: String,
    pub expect_format: Option<String>,
    pub expect_sha256: Option<String>,
}

/// Parsed `content/*.toml` (`mistel-content-patch/1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentRecipeFile {
    pub path: String,
    pub patches: Vec<ContentPatch>,
}

const CONTENT_KINDS: [&str; 12] =
    ["msbt", "byml", "aamp", "bcsv", "ue_locres", "ue_ini", "ue_umg", "blyt", "bfan", "json", "toml", "yaml"];

/// Parses one `content/*.toml` recipe file (`mistel-content-patch/1`).
pub fn parse_content_recipe(path: &str, bytes: &[u8]) -> Result<ContentRecipeFile, PnkError> {
    let doc = parse_strict_toml(bytes, "mistel-content-patch/1", path)?;
    let mut patches = Vec::new();
    if let Some(arr) = doc.get("patch") {
        let items =
            arr.as_array().ok_or_else(|| PnkError::new("schema:patch", "`patch` must be an array of tables"))?;
        for (idx, item) in items.iter().enumerate() {
            let scope = format!("{}:patch[{}]", path, idx);
            let t = item.as_table().ok_or_else(|| PnkError::new("schema:patch", "entry must be a table"))?;
            let id = req_str(t, "id", &scope)?.to_string();
            let when = opt_str(t, "when", &scope)?.map(str::to_string);
            let kind = req_str(t, "kind", &scope)?;
            if !CONTENT_KINDS.contains(&kind) {
                return Err(PnkError::new("schema:patch.kind", format!("unknown content patch kind {:?}", kind)));
            }
            let target = req_str(t, "target", &scope)?.to_string();
            let expect_format = opt_str(t, "expect_format", &scope)?.map(str::to_string);
            let expect_sha256 = opt_str(t, "expect_sha256", &scope)?.map(str::to_string);
            if expect_format.is_none() && expect_sha256.is_none() {
                return Err(PnkError::new(
                    "schema:patch",
                    format!("{}: content patch must specify `expect_format` or `expect_sha256`", scope),
                ));
            }
            if let Some(Value::Table(_)) = t.get("entries") {}
            patches.push(ContentPatch { id, when, kind: kind.to_string(), target, expect_format, expect_sha256 });
        }
    }
    Ok(ContentRecipeFile { path: path.to_string(), patches })
}
