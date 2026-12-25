//! Parser and validator for `display/screen.toml` (`pnk-display/1`).

use pnk_format::{is_valid_entry_path, validate_zero_game_data, PnkError};
use toml::Table;

use crate::toml_util::{opt_bool, opt_f64, opt_str, opt_str_list, opt_table, parse_strict_toml, req_str, req_table};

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
    pub half_aspect: bool,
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

fn opt_res_pair(t: &Table, key: &str, default: [u32; 2], scope: &str) -> Result<[u32; 2], PnkError> {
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
        match item.as_integer() {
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

fn opt_align(t: &Table, key: &str, default: u32, scope: &str) -> Result<u32, PnkError> {
    let Some(val) = t.get(key) else {
        return Ok(default);
    };
    match val.as_integer() {
        Some(v) if (1..=256).contains(&v) => Ok(v as u32),
        _ => {
            Err(PnkError::new(format!("schema:{scope}.{key}"), format!("{scope}.{key} must be an integer in 1..=256")))
        }
    }
}

/// Parses and validates `display/screen.toml` (`pnk-display/1`).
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
    let half_aspect = opt_bool(sup, "half_aspect", false, "support")?;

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
            let engine_rules = match opt_str(u, "engine_rules", "ui")? {
                Some(p) => {
                    if !is_valid_entry_path(p, false) {
                        return Err(PnkError::new(
                            "schema:ui.engine_rules",
                            format!("invalid ui.engine_rules path {:?}", p),
                        ));
                    }
                    validate_zero_game_data(p)?;
                    Some(p.to_string())
                }
                None => None,
            };
            (opt_str(u, "mode", "ui")?.map(str::to_string), engine_rules, margin)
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
        half_aspect,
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
