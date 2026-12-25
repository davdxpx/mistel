//! Runtime-parameterized Native Screen Fill planner and UI layout re-anchoring engine.
//!
//! Evaluates a `pnk-display/1` (`display/screen.toml`) configuration against a live target
//! display shape, Android normalized `SafeInsets`, operation mode (`handheld` or `docked`),
//! and an optional list of 16:9 UI design panes.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use pnk::{parse_screen_config, ScreenConfig, ScreenFillGrade};
use serde::{Deserialize, Serialize};

use crate::content_patch::{decompress_yaz0, is_sarc, is_yaz0, Endian, SarcArchive, MAX_CONTENT_FILE_BYTES};
use crate::error::{io_error, read, Error, Result};

/// Reference 16:9 Switch display aspect ratio.
pub const BASE_ASPECT: f64 = 16.0 / 9.0;

const ASPECT_EPSILON: f64 = 1e-4;
const MIN_ALLOWED_ASPECT: f64 = 0.25;
const MAX_ALLOWED_ASPECT: f64 = 8.0;
const MAX_SAFE_INSET: f64 = 0.25;

/// Target Switch operation mode selecting the base reference resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationMode {
    #[default]
    Handheld,
    Docked,
}

impl OperationMode {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "handheld" => Ok(Self::Handheld),
            "docked" => Ok(Self::Docked),
            other => Err(Error::Value(format!("unknown display mode {other:?} (expected \"handheld\" or \"docked\")"))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Handheld => "handheld",
            Self::Docked => "docked",
        }
    }
}

/// Normalized Android DisplayCutout and rounded-corner insets (`0.0..=0.25` per edge).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SafeInsets {
    #[serde(default)]
    pub left: f64,
    #[serde(default)]
    pub top: f64,
    #[serde(default)]
    pub right: f64,
    #[serde(default)]
    pub bottom: f64,
}

impl SafeInsets {
    pub fn validate(&self) -> Result<()> {
        for (name, val) in [("left", self.left), ("top", self.top), ("right", self.right), ("bottom", self.bottom)] {
            if !val.is_finite() || !(0.0..=MAX_SAFE_INSET).contains(&val) {
                return Err(Error::Value(format!("safe_insets.{name} must be finite within 0.0..={MAX_SAFE_INSET}")));
            }
        }
        if self.left + self.right >= 1.0 || self.top + self.bottom >= 1.0 {
            return Err(Error::Value("safe_insets horizontal or vertical sum must be less than 1.0".into()));
        }
        Ok(())
    }

    /// Parses comma-separated `left,top,right,bottom` normalized insets.
    pub fn parse_csv(raw: &str) -> Result<Self> {
        let parts: Vec<&str> = raw.split(',').map(str::trim).collect();
        if parts.len() != 4 {
            return Err(Error::Value(format!(
                "invalid safe insets {raw:?}: expected four comma-separated numbers `left,top,right,bottom`"
            )));
        }
        let parse_one = |s: &str, label: &str| -> Result<f64> {
            s.parse::<f64>().map_err(|_| Error::Value(format!("invalid float for safe_insets.{label}: {s:?}")))
        };
        let insets = Self {
            left: parse_one(parts[0], "left")?,
            top: parse_one(parts[1], "top")?,
            right: parse_one(parts[2], "right")?,
            bottom: parse_one(parts[3], "bottom")?,
        };
        insets.validate()?;
        Ok(insets)
    }
}

/// Parsed target display aspect ratio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetAspect {
    pub spec: String,
    pub ratio: f64,
    #[serde(default)]
    pub half_aspect: bool,
}

/// Parses an aspect ratio string such as `"16:9"`, `"19.5:9"`, `"20:9"`, `"4:3"`, `"1:1"`, `"2.222"`,
/// or a half-width target prefixed with `"half:"` (for example `"half:20:9"` -> `10:9`).
pub fn parse_aspect(raw: &str) -> Result<TargetAspect> {
    parse_aspect_with_half(raw, false)
}

/// Parses an aspect ratio string and optionally halves its horizontal ratio for split/half-aspect layouts.
pub fn parse_aspect_with_half(raw: &str, half_aspect: bool) -> Result<TargetAspect> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(Error::Value("aspect ratio must not be empty".into()));
    }
    let (body, prefixed_half) = match trimmed.strip_prefix("half:").or_else(|| trimmed.strip_prefix("HALF:")) {
        Some(rest) => (rest.trim(), true),
        None => (trimmed, false),
    };
    let effective_half = half_aspect || prefixed_half;
    let base_ratio = if let Some((w_str, h_str)) = body.split_once(':') {
        if h_str.contains(':') {
            return Err(Error::Value(format!("invalid aspect ratio {trimmed:?}")));
        }
        let w: f64 = w_str.trim().parse().map_err(|_| Error::Value(format!("invalid aspect width in {trimmed:?}")))?;
        let h: f64 = h_str.trim().parse().map_err(|_| Error::Value(format!("invalid aspect height in {trimmed:?}")))?;
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return Err(Error::Value(format!("aspect ratio dimensions must be positive numbers: {trimmed:?}")));
        }
        w / h
    } else {
        let val: f64 = body.parse().map_err(|_| Error::Value(format!("invalid decimal aspect ratio {trimmed:?}")))?;
        if !val.is_finite() || val <= 0.0 {
            return Err(Error::Value(format!("aspect ratio must be a positive finite number: {trimmed:?}")));
        }
        val
    };
    let ratio = if effective_half { base_ratio / 2.0 } else { base_ratio };
    if !(MIN_ALLOWED_ASPECT..=MAX_ALLOWED_ASPECT).contains(&ratio) {
        return Err(Error::Value(format!(
            "aspect ratio {ratio:.4} is outside the supported range {MIN_ALLOWED_ASPECT}..={MAX_ALLOWED_ASPECT}"
        )));
    }
    let spec = if effective_half && !prefixed_half { format!("half:{trimmed}") } else { trimmed.to_string() };
    Ok(TargetAspect { spec, ratio, half_aspect: effective_half })
}

/// One UI pane/widget described on the 16:9 design frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiPaneInput {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    #[serde(default)]
    pub role: Option<String>,
}

/// Optional UI layout input containing a 16:9 design frame size and a list of panes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiLayoutInput {
    #[serde(default, alias = "design_width")]
    pub design_width: Option<f64>,
    #[serde(default, alias = "design_height")]
    pub design_height: Option<f64>,
    pub panes: Vec<UiPaneInput>,
}

/// Parses a panes JSON file supporting either a bare JSON array of panes or a `{ designWidth, designHeight, panes }` object.
pub fn parse_ui_layout_json(bytes: &[u8]) -> Result<UiLayoutInput> {
    let val: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| Error::Value(format!("invalid panes JSON: {e}")))?;
    if val.is_array() {
        let panes: Vec<UiPaneInput> =
            serde_json::from_value(val).map_err(|e| Error::Value(format!("invalid panes array: {e}")))?;
        Ok(UiLayoutInput { design_width: None, design_height: None, panes })
    } else if val.is_object() {
        serde_json::from_value(val).map_err(|e| Error::Value(format!("invalid panes layout object: {e}")))
    } else {
        Err(Error::Value("panes JSON must be an array of panes or an object with a `panes` field".into()))
    }
}

/// Rectangle in pixel or design-space coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Computed internal resolution and aspect scaling metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolutionPlan {
    pub mode: String,
    pub strategy: String,
    pub base_width: u32,
    pub base_height: u32,
    pub align: u32,
    pub width: u32,
    pub height: u32,
    pub requested_aspect: f64,
    pub effective_aspect: f64,
    pub actual_aspect: f64,
    /// `"identity"`, `"wider_hor_plus"`, or `"taller_vert_plus"`.
    pub orientation: String,
    pub clamped: bool,
    pub fallback_to_16_9: bool,
    pub aspect_scale_x: f64,
    pub aspect_scale_y: f64,
    pub anchor: Option<String>,
}

/// Computed letterbox, pillarbox, or cover placement for 16:9 pre-rendered movies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MovieRectPlan {
    pub mode: String,
    /// `"exact"`, `"pillarbox"`, `"letterbox"`, `"cover_crop_vertical"`, or `"cover_crop_horizontal"`.
    pub fit_kind: String,
    pub pixels: Rect,
    pub normalized: Rect,
}

/// Computed 3D camera projection and movie presentation parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraPlan {
    pub fov_mode: String,
    pub unconstrain_aspect: bool,
    pub aspect_scale_x: f64,
    pub aspect_scale_y: f64,
    pub movie: MovieRectPlan,
}

/// Structured warning emitted for a specific UI pane during layout planning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiWarning {
    pub pane_id: String,
    pub code: String,
    pub message: String,
}

/// Re-anchored output record for one UI pane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedUiPane {
    pub id: String,
    pub role: String,
    pub anchor: String,
    pub original: Rect,
    pub placed: Rect,
    pub delta_x: f64,
    pub delta_y: f64,
    pub safe_area_clamped: bool,
}

/// Complete UI layout re-anchoring plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiLayoutPlan {
    pub ui_mode: String,
    pub engine_rules: Option<String>,
    pub design_width: f64,
    pub design_height: f64,
    pub live_width: f64,
    pub live_height: f64,
    pub effective_insets: SafeInsets,
    pub safe_rect: Rect,
    pub panes: Vec<PlannedUiPane>,
    pub warnings: Vec<UiWarning>,
}

/// Top-level Native Screen Fill plan returned by `plan_display_from_config` and `display.plan`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayPlanReport {
    pub ok: bool,
    pub grade: String,
    pub respect_safe_insets: bool,
    #[serde(default)]
    pub half_aspect: bool,
    pub safe_area_margin_pct: f64,
    pub target_spec: String,
    pub input_insets: SafeInsets,
    pub resolution: ResolutionPlan,
    pub camera: CameraPlan,
    pub ui: Option<UiLayoutPlan>,
    pub warnings: Vec<String>,
}

fn grade_str(grade: ScreenFillGrade) -> &'static str {
    match grade {
        ScreenFillGrade::Full => "full",
        ScreenFillGrade::PillarboxUi => "pillarbox-ui",
        ScreenFillGrade::ThreeDOnly => "3d-only",
    }
}

fn round_align(value: f64, align: u32) -> u32 {
    let a = align.max(1) as f64;
    let steps = (value / a).round().max(1.0) as u32;
    steps * align.max(1)
}

fn round3(v: f64) -> f64 {
    let r = (v * 1000.0).round() / 1000.0;
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

fn round4(v: f64) -> f64 {
    let r = (v * 10000.0).round() / 10000.0;
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

fn round_rect(r: Rect) -> Rect {
    Rect { x: round3(r.x), y: round3(r.y), w: round3(r.w), h: round3(r.h) }
}

fn mode_allows_target(modes: &[String], requested_aspect: f64, half_aspect: bool, config_half_aspect: bool) -> bool {
    if modes.is_empty() {
        return true;
    }
    for m in modes {
        let lower = m.trim().to_ascii_lowercase();
        if lower == "native_fill" || lower == "native" {
            return true;
        }
        if half_aspect && (lower == "half_aspect" || lower == "half_width" || config_half_aspect) {
            return true;
        }
        if let Ok(parsed) = parse_aspect(&lower) {
            if (parsed.ratio - requested_aspect).abs() <= 1e-3 {
                return true;
            }
        }
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AxisZone {
    Start,
    Center,
    End,
}

/// Proven edge-zone rule generalized to both axes:
/// an edge is chosen if the widget touches it within 10% (without spanning the opposite 90%),
/// otherwise if it sits within the near quarter while staying inside that half; else center.
fn axis_zone(a0: f64, a1: f64, size: f64) -> AxisZone {
    if a0 <= 0.1 * size && a1 < 0.9 * size {
        return AxisZone::Start;
    }
    if a1 >= 0.9 * size && a0 > 0.1 * size {
        return AxisZone::End;
    }
    if a0 <= 0.25 * size && a1 <= 0.5 * size {
        return AxisZone::Start;
    }
    if a1 >= 0.75 * size && a0 >= 0.5 * size {
        return AxisZone::End;
    }
    AxisZone::Center
}

fn is_full_bleed(pane: &UiPaneInput, fw: f64, fh: f64) -> bool {
    pane.x <= 0.02 * fw && (pane.x + pane.w) >= 0.98 * fw && pane.y <= 0.02 * fh && (pane.y + pane.h) >= 0.98 * fh
}

fn anchor_label(zx: AxisZone, zy: AxisZone) -> &'static str {
    match (zx, zy) {
        (AxisZone::Start, AxisZone::Start) => "top_left",
        (AxisZone::End, AxisZone::Start) => "top_right",
        (AxisZone::Start, AxisZone::End) => "bottom_left",
        (AxisZone::End, AxisZone::End) => "bottom_right",
        (AxisZone::Center, AxisZone::Start) => "top_center",
        (AxisZone::Center, AxisZone::End) => "bottom_center",
        (AxisZone::Start, AxisZone::Center) => "center_left",
        (AxisZone::End, AxisZone::Center) => "center_right",
        (AxisZone::Center, AxisZone::Center) => "center",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ParsedRole {
    Auto,
    BackdropCover,
    Rigid,
    Center,
    Linked(String),
}

impl ParsedRole {
    fn parse(raw: Option<&str>) -> Result<Self> {
        let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(Self::Auto);
        };
        if let Some(leader) = s.strip_prefix("linked:") {
            let leader = leader.trim();
            if leader.is_empty() {
                return Err(Error::Value("linked role requires a non-empty leader id: `linked:<leader_id>`".into()));
            }
            return Ok(Self::Linked(leader.to_string()));
        }
        match s {
            "auto" => Ok(Self::Auto),
            "backdrop_cover" => Ok(Self::BackdropCover),
            "rigid" => Ok(Self::Rigid),
            "center" => Ok(Self::Center),
            other => Err(Error::Value(format!(
                "unknown pane role {other:?} (expected auto, backdrop_cover, rigid, center, or linked:<leader_id>)"
            ))),
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Auto => "auto".to_string(),
            Self::BackdropCover => "backdrop_cover".to_string(),
            Self::Rigid => "rigid".to_string(),
            Self::Center => "center".to_string(),
            Self::Linked(leader) => format!("linked:{leader}"),
        }
    }
}

fn compute_movie_rect(width: u32, height: u32, actual_aspect: f64, movie_mode: &str) -> MovieRectPlan {
    let lw = width as f64;
    let lh = height as f64;
    let (fit_kind, x, y, w, h) = if (actual_aspect - BASE_ASPECT).abs() <= ASPECT_EPSILON {
        ("exact", 0.0, 0.0, lw, lh)
    } else if movie_mode == "cover" {
        if actual_aspect > BASE_ASPECT {
            let h = lw / BASE_ASPECT;
            ("cover_crop_vertical", 0.0, (lh - h) / 2.0, lw, h)
        } else {
            let w = lh * BASE_ASPECT;
            ("cover_crop_horizontal", (lw - w) / 2.0, 0.0, w, lh)
        }
    } else if actual_aspect > BASE_ASPECT {
        let w = lh * BASE_ASPECT;
        ("pillarbox", (lw - w) / 2.0, 0.0, w, lh)
    } else {
        let h = lw / BASE_ASPECT;
        ("letterbox", 0.0, (lh - h) / 2.0, lw, h)
    };

    MovieRectPlan {
        mode: movie_mode.to_string(),
        fit_kind: fit_kind.to_string(),
        pixels: round_rect(Rect { x, y, w, h }),
        normalized: Rect { x: round4(x / lw), y: round4(y / lh), w: round4(w / lw), h: round4(h / lh) },
    }
}

fn plan_ui_layout(
    config: &ScreenConfig,
    insets: SafeInsets,
    actual_aspect: f64,
    layout: &UiLayoutInput,
) -> Result<UiLayoutPlan> {
    let mut seen_ids = HashSet::new();
    let mut max_x = 0.0f64;
    let mut max_y = 0.0f64;
    let mut parsed_roles = Vec::with_capacity(layout.panes.len());

    for pane in &layout.panes {
        if pane.id.trim().is_empty() {
            return Err(Error::Value("UI pane id must not be empty".into()));
        }
        if !seen_ids.insert(pane.id.clone()) {
            return Err(Error::Value(format!("duplicate UI pane id {:?}", pane.id)));
        }
        if !pane.x.is_finite() || !pane.y.is_finite() || !pane.w.is_finite() || !pane.h.is_finite() {
            return Err(Error::Value(format!("UI pane {:?} has non-finite coordinates", pane.id)));
        }
        if pane.w <= 0.0 || pane.h <= 0.0 {
            return Err(Error::Value(format!("UI pane {:?} must have positive width and height", pane.id)));
        }
        max_x = max_x.max(pane.x + pane.w);
        max_y = max_y.max(pane.y + pane.h);
        parsed_roles.push(ParsedRole::parse(pane.role.as_deref())?);
    }

    let (fw, fh) = match (layout.design_width, layout.design_height) {
        (Some(w), Some(h)) => {
            if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
                return Err(Error::Value("designWidth and designHeight must be positive finite numbers".into()));
            }
            (w, h)
        }
        (Some(w), None) => {
            if !w.is_finite() || w <= 0.0 {
                return Err(Error::Value("designWidth must be a positive finite number".into()));
            }
            (w, w / BASE_ASPECT)
        }
        (None, Some(h)) => {
            if !h.is_finite() || h <= 0.0 {
                return Err(Error::Value("designHeight must be a positive finite number".into()));
            }
            (h * BASE_ASPECT, h)
        }
        (None, None) => {
            if max_x > 1920.5 || max_y > 1080.5 {
                (3840.0, 2160.0)
            } else {
                (1920.0, 1080.0)
            }
        }
    };

    let (lw, lh) = if (actual_aspect - BASE_ASPECT).abs() <= ASPECT_EPSILON {
        (fw, fh)
    } else if actual_aspect > BASE_ASPECT {
        (fh * actual_aspect, fh)
    } else {
        (fw, fw / actual_aspect)
    };
    let pad_x = (lw - fw) / 2.0;
    let pad_y = (lh - fh) / 2.0;

    let margin = (config.safe_area_margin_pct / 100.0).clamp(0.0, 0.25);
    let eff_insets = if config.respect_safe_insets {
        SafeInsets {
            left: (insets.left + margin).min(0.45),
            top: (insets.top + margin).min(0.45),
            right: (insets.right + margin).min(0.45),
            bottom: (insets.bottom + margin).min(0.45),
        }
    } else {
        SafeInsets { left: margin, top: margin, right: margin, bottom: margin }
    };

    let safe_x0 = eff_insets.left * lw;
    let safe_x1 = ((1.0 - eff_insets.right) * lw).max(safe_x0);
    let safe_y0 = eff_insets.top * lh;
    let safe_y1 = ((1.0 - eff_insets.bottom) * lh).max(safe_y0);
    let safe_rect = Rect { x: safe_x0, y: safe_y0, w: safe_x1 - safe_x0, h: safe_y1 - safe_y0 };

    let ui_mode = config.ui_mode.as_deref().unwrap_or("reanchor");
    let reanchor_enabled = ui_mode == "reanchor" && config.grade == ScreenFillGrade::Full;

    let mut placed_by_idx: Vec<Option<PlannedUiPane>> = vec![None; layout.panes.len()];
    let mut id_to_idx: HashMap<&str, usize> = HashMap::with_capacity(layout.panes.len());
    for (i, p) in layout.panes.iter().enumerate() {
        id_to_idx.insert(p.id.as_str(), i);
    }
    let mut warnings: Vec<UiWarning> = Vec::new();

    // Pass 1: place all non-linked panes.
    for (idx, (pane, role)) in layout.panes.iter().zip(parsed_roles.iter()).enumerate() {
        if matches!(role, ParsedRole::Linked(_)) {
            continue;
        }
        let orig = Rect { x: pane.x, y: pane.y, w: pane.w, h: pane.h };
        let (anchor, placed, clamped) = match role {
            ParsedRole::BackdropCover => {
                let scale = (lw / pane.w).max(lh / pane.h);
                let nw = pane.w * scale;
                let nh = pane.h * scale;
                let nx = (lw - nw) / 2.0;
                let ny = (lh - nh) / 2.0;
                ("full_bleed_cover".to_string(), Rect { x: nx, y: ny, w: nw, h: nh }, false)
            }
            ParsedRole::Center => {
                let nx = pad_x + pane.x;
                let ny = pad_y + pane.y;
                ("center".to_string(), Rect { x: nx, y: ny, w: pane.w, h: pane.h }, false)
            }
            ParsedRole::Rigid => {
                let nx = pad_x + pane.x;
                let ny = pad_y + pane.y;
                let rect = Rect { x: nx, y: ny, w: pane.w, h: pane.h };
                if nx < -1e-3 || ny < -1e-3 || nx + pane.w > lw + 1e-3 || ny + pane.h > lh + 1e-3 {
                    warnings.push(UiWarning {
                        pane_id: pane.id.clone(),
                        code: "rigid_canvas_overflow".to_string(),
                        message: format!(
                            "rigid pane {:?} ({:.1},{:.1} {:.1}x{:.1}) overflows live canvas {:.1}x{:.1}",
                            pane.id, nx, ny, pane.w, pane.h, lw, lh
                        ),
                    });
                }
                if nx < safe_x0 - 1e-3
                    || ny < safe_y0 - 1e-3
                    || nx + pane.w > safe_x1 + 1e-3
                    || ny + pane.h > safe_y1 + 1e-3
                {
                    warnings.push(UiWarning {
                        pane_id: pane.id.clone(),
                        code: "rigid_safe_area_overlap".to_string(),
                        message: format!(
                            "rigid pane {:?} intersects safe-area inset boundary ({:.1}..{:.1}, {:.1}..{:.1})",
                            pane.id, safe_x0, safe_x1, safe_y0, safe_y1
                        ),
                    });
                }
                ("rigid".to_string(), rect, false)
            }
            ParsedRole::Auto => {
                if is_full_bleed(pane, fw, fh) {
                    let scale = (lw / pane.w).max(lh / pane.h);
                    let nw = pane.w * scale;
                    let nh = pane.h * scale;
                    let nx = (lw - nw) / 2.0;
                    let ny = (lh - nh) / 2.0;
                    ("full_bleed_cover".to_string(), Rect { x: nx, y: ny, w: nw, h: nh }, false)
                } else if !reanchor_enabled {
                    let nx = pad_x + pane.x;
                    let ny = pad_y + pane.y;
                    ("center".to_string(), Rect { x: nx, y: ny, w: pane.w, h: pane.h }, false)
                } else {
                    let zx = axis_zone(pane.x, pane.x + pane.w, fw);
                    let zy = axis_zone(pane.y, pane.y + pane.h, fh);
                    let label = anchor_label(zx, zy);
                    let raw_x = match zx {
                        AxisZone::Start => pane.x,
                        AxisZone::End => lw - (fw - pane.x),
                        AxisZone::Center => pad_x + pane.x,
                    };
                    let raw_y = match zy {
                        AxisZone::Start => pane.y,
                        AxisZone::End => lh - (fh - pane.y),
                        AxisZone::Center => pad_y + pane.y,
                    };
                    if zx == AxisZone::Center && zy == AxisZone::Center {
                        (label.to_string(), Rect { x: raw_x, y: raw_y, w: pane.w, h: pane.h }, false)
                    } else {
                        let safe_w = safe_x1 - safe_x0;
                        let safe_h = safe_y1 - safe_y0;
                        let nx = if pane.w <= safe_w {
                            raw_x.clamp(safe_x0, safe_x1 - pane.w)
                        } else {
                            warnings.push(UiWarning {
                                pane_id: pane.id.clone(),
                                code: "safe_area_overflow".to_string(),
                                message: format!(
                                    "pane {:?} width {:.1} exceeds safe-area width {:.1}",
                                    pane.id, pane.w, safe_w
                                ),
                            });
                            safe_x0 + (safe_w - pane.w) / 2.0
                        };
                        let ny = if pane.h <= safe_h {
                            raw_y.clamp(safe_y0, safe_y1 - pane.h)
                        } else {
                            warnings.push(UiWarning {
                                pane_id: pane.id.clone(),
                                code: "safe_area_overflow".to_string(),
                                message: format!(
                                    "pane {:?} height {:.1} exceeds safe-area height {:.1}",
                                    pane.id, pane.h, safe_h
                                ),
                            });
                            safe_y0 + (safe_h - pane.h) / 2.0
                        };
                        let clamped = (nx - raw_x).abs() > 1e-3 || (ny - raw_y).abs() > 1e-3;
                        (label.to_string(), Rect { x: nx, y: ny, w: pane.w, h: pane.h }, clamped)
                    }
                }
            }
            ParsedRole::Linked(_) => unreachable!(),
        };

        let dx = placed.x - orig.x;
        let dy = placed.y - orig.y;
        placed_by_idx[idx] = Some(PlannedUiPane {
            id: pane.id.clone(),
            role: role.label(),
            anchor,
            original: round_rect(orig),
            placed: round_rect(placed),
            delta_x: round3(dx),
            delta_y: round3(dy),
            safe_area_clamped: clamped,
        });
    }

    // Pass 2: resolve linked panes (supports chains, detects missing leaders and cycles).
    let mut remaining: Vec<usize> =
        parsed_roles.iter().enumerate().filter_map(|(i, r)| matches!(r, ParsedRole::Linked(_)).then_some(i)).collect();

    while !remaining.is_empty() {
        let mut progressed = false;
        let mut next_remaining = Vec::new();
        for idx in remaining {
            let ParsedRole::Linked(ref leader_id) = parsed_roles[idx] else {
                continue;
            };
            let Some(&leader_idx) = id_to_idx.get(leader_id.as_str()) else {
                return Err(Error::Value(format!(
                    "pane {:?} links to unknown leader {:?}",
                    layout.panes[idx].id, leader_id
                )));
            };
            if let Some(ref leader_plan) = placed_by_idx[leader_idx] {
                let pane = &layout.panes[idx];
                let orig = Rect { x: pane.x, y: pane.y, w: pane.w, h: pane.h };
                let dx = leader_plan.delta_x;
                let dy = leader_plan.delta_y;
                let placed = Rect { x: pane.x + dx, y: pane.y + dy, w: pane.w, h: pane.h };
                let anchor = format!("linked:{}", leader_plan.id);
                let clamped = leader_plan.safe_area_clamped;
                placed_by_idx[idx] = Some(PlannedUiPane {
                    id: pane.id.clone(),
                    role: parsed_roles[idx].label(),
                    anchor,
                    original: round_rect(orig),
                    placed: round_rect(placed),
                    delta_x: round3(dx),
                    delta_y: round3(dy),
                    safe_area_clamped: clamped,
                });
                progressed = true;
            } else {
                next_remaining.push(idx);
            }
        }
        if !progressed {
            let cycle_ids: Vec<&str> = next_remaining.iter().map(|&i| layout.panes[i].id.as_str()).collect();
            return Err(Error::Value(format!("cyclic linked UI pane roles detected: {}", cycle_ids.join(", "))));
        }
        remaining = next_remaining;
    }

    let panes = placed_by_idx.into_iter().map(|p| p.expect("all panes resolved")).collect();

    Ok(UiLayoutPlan {
        ui_mode: ui_mode.to_string(),
        engine_rules: config.engine_rules.clone(),
        design_width: round3(fw),
        design_height: round3(fh),
        live_width: round3(lw),
        live_height: round3(lh),
        effective_insets: SafeInsets {
            left: round4(eff_insets.left),
            top: round4(eff_insets.top),
            right: round4(eff_insets.right),
            bottom: round4(eff_insets.bottom),
        },
        safe_rect: round_rect(safe_rect),
        panes,
        warnings,
    })
}

/// Computes a full Native Screen Fill plan from an in-memory `ScreenConfig`.
pub fn plan_display_from_config(
    config: &ScreenConfig,
    target: &TargetAspect,
    mode: OperationMode,
    insets: SafeInsets,
    ui_layout: Option<&UiLayoutInput>,
) -> Result<DisplayPlanReport> {
    insets.validate()?;
    let mut warnings = Vec::new();

    let strategy = config.resolution_strategy.as_deref().unwrap_or("hor_plus_vert_plus");
    let mut clamped = false;
    let mut fallback_to_16_9 = false;

    let mut effective_aspect =
        if !mode_allows_target(&config.modes, target.ratio, target.half_aspect, config.half_aspect) {
            fallback_to_16_9 = true;
            warnings
                .push(format!("target aspect {} is not permitted by support.modes; falling back to 16:9", target.spec));
            BASE_ASPECT
        } else if target.ratio < config.min_aspect {
            clamped = true;
            warnings.push(format!(
                "target aspect {:.4} is below support.min_aspect {:.4}; clamped",
                target.ratio, config.min_aspect
            ));
            config.min_aspect
        } else if target.ratio > config.max_aspect {
            clamped = true;
            warnings.push(format!(
                "target aspect {:.4} exceeds support.max_aspect {:.4}; clamped",
                target.ratio, config.max_aspect
            ));
            config.max_aspect
        } else {
            target.ratio
        };

    if strategy == "hor_plus_only" && effective_aspect < BASE_ASPECT - ASPECT_EPSILON {
        fallback_to_16_9 = true;
        effective_aspect = BASE_ASPECT;
        warnings.push("resolution.strategy is hor_plus_only; taller target fell back to 16:9".to_string());
    } else if strategy == "vert_plus_only" && effective_aspect > BASE_ASPECT + ASPECT_EPSILON {
        fallback_to_16_9 = true;
        effective_aspect = BASE_ASPECT;
        warnings.push("resolution.strategy is vert_plus_only; wider target fell back to 16:9".to_string());
    }

    let [base_w, base_h] = match mode {
        OperationMode::Handheld => config.base_handheld,
        OperationMode::Docked => config.base_docked,
    };
    let align = config.align.max(1);

    let (width, height, orientation) = if (effective_aspect - BASE_ASPECT).abs() <= ASPECT_EPSILON {
        (round_align(base_w as f64, align), round_align(base_h as f64, align), "identity")
    } else if effective_aspect > BASE_ASPECT {
        (round_align(base_h as f64 * effective_aspect, align), round_align(base_h as f64, align), "wider_hor_plus")
    } else {
        (round_align(base_w as f64, align), round_align(base_w as f64 / effective_aspect, align), "taller_vert_plus")
    };

    let actual_aspect = width as f64 / height as f64;
    let aspect_scale_x = actual_aspect / BASE_ASPECT;
    let aspect_scale_y = BASE_ASPECT / actual_aspect;

    let fov_mode = if actual_aspect < BASE_ASPECT - ASPECT_EPSILON {
        config.taller_fov_mode.as_deref().unwrap_or("maintain_x_fov")
    } else {
        config.wider_fov_mode.as_deref().unwrap_or("maintain_y_fov")
    };
    let movie_mode = config.movies.as_deref().unwrap_or("aspect_fit");
    let movie = compute_movie_rect(width, height, actual_aspect, movie_mode);

    let ui = match ui_layout {
        Some(layout) => Some(plan_ui_layout(config, insets, actual_aspect, layout)?),
        None => None,
    };

    if target.half_aspect
        && !config.half_aspect
        && !config.modes.iter().any(|m| {
            let l = m.trim().to_ascii_lowercase();
            l == "half_aspect" || l == "half_width"
        })
    {
        warnings.push(
            "half-aspect requested, but display/screen.toml does not set support.half_aspect = true or include half_aspect in support.modes"
                .into(),
        );
    }

    if !config.respect_safe_insets
        && (insets.left > 0.0 || insets.top > 0.0 || insets.right > 0.0 || insets.bottom > 0.0)
    {
        warnings.push("display/screen.toml sets respect_safe_insets = false; device safe insets were ignored".into());
    }

    Ok(DisplayPlanReport {
        ok: true,
        grade: grade_str(config.grade).to_string(),
        respect_safe_insets: config.respect_safe_insets,
        half_aspect: target.half_aspect,
        safe_area_margin_pct: config.safe_area_margin_pct,
        target_spec: target.spec.clone(),
        input_insets: insets,
        resolution: ResolutionPlan {
            mode: mode.as_str().to_string(),
            strategy: strategy.to_string(),
            base_width: base_w,
            base_height: base_h,
            align,
            width,
            height,
            requested_aspect: round4(target.ratio),
            effective_aspect: round4(effective_aspect),
            actual_aspect: round4(actual_aspect),
            orientation: orientation.to_string(),
            clamped,
            fallback_to_16_9,
            aspect_scale_x: round4(aspect_scale_x),
            aspect_scale_y: round4(aspect_scale_y),
            anchor: config.resolution_anchor.clone(),
        },
        camera: CameraPlan {
            fov_mode: fov_mode.to_string(),
            unconstrain_aspect: config.unconstrain_aspect,
            aspect_scale_x: round4(aspect_scale_x),
            aspect_scale_y: round4(aspect_scale_y),
            movie,
        },
        ui,
        warnings,
    })
}

/// Loads `display/screen.toml` (and optional panes JSON or Nintendo `.bflyt` layout) from disk
/// and computes a Native Screen Fill plan, optionally halving the horizontal aspect ratio.
pub fn plan_display_from_files_with_options(
    screen_toml_path: &Path,
    aspect_spec: &str,
    mode: OperationMode,
    insets: SafeInsets,
    panes_json_path: Option<&Path>,
    blyt_path: Option<&Path>,
    half_aspect: bool,
) -> Result<DisplayPlanReport> {
    if panes_json_path.is_some() && blyt_path.is_some() {
        return Err(Error::Value("specify either panes_json_path or blyt_path, not both".into()));
    }
    let screen_bytes = read(screen_toml_path)?;
    let config = parse_screen_config(&screen_bytes)?;
    let target = parse_aspect_with_half(aspect_spec, half_aspect)?;
    let layout = match (panes_json_path, blyt_path) {
        (Some(p), None) => {
            let bytes = read(p)?;
            Some(parse_ui_layout_json(&bytes)?)
        }
        (None, Some(b)) => Some(extract_blyt_layout(b)?),
        (None, None) => None,
        (Some(_), Some(_)) => unreachable!(),
    };
    plan_display_from_config(&config, &target, mode, insets, layout.as_ref())
}

/// Loads `display/screen.toml` (and optional panes JSON or Nintendo `.bflyt` layout) from disk
/// and computes a Native Screen Fill plan.
pub fn plan_display_from_files(
    screen_toml_path: &Path,
    aspect_spec: &str,
    mode: OperationMode,
    insets: SafeInsets,
    panes_json_path: Option<&Path>,
    blyt_path: Option<&Path>,
) -> Result<DisplayPlanReport> {
    plan_display_from_files_with_options(screen_toml_path, aspect_spec, mode, insets, panes_json_path, blyt_path, false)
}

// ---------------------------------------------------------------------------
// Nintendo BLYT (`FLYT`) read-only UI layout pane extractor
// ---------------------------------------------------------------------------

const MAX_BLYT_SECTIONS: usize = 4096;
const MAX_BLYT_DEPTH: usize = 64;

/// Section tag of a parsed `FLYT` layout pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlytPaneKind {
    Pan1,
    Pic1,
    Txt1,
    Wnd1,
    Bnd1,
    Prt1,
}

/// One parsed pane from a Nintendo `FLYT` (`.bflyt`) layout binary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlytPane {
    pub kind: BlytPaneKind,
    pub name: String,
    pub flags: u8,
    pub origin: u8,
    pub translate: [f32; 3],
    pub rotate: [f32; 3],
    pub scale: [f32; 2],
    pub size: [f32; 2],
    pub depth: usize,
    pub is_container: bool,
    pub screen_rect: Rect,
}

/// Parsed Nintendo `FLYT` (`.bflyt`) layout binary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlytFile {
    pub endian: Endian,
    pub version: u32,
    pub drawn_from_center: bool,
    pub canvas_width: f64,
    pub canvas_height: f64,
    pub panes: Vec<BlytPane>,
}

/// Returns true if `data` begins with a `FLYT` layout header.
pub fn is_blyt(data: &[u8]) -> bool {
    data.len() >= 20 && &data[0..4] == b"FLYT"
}

fn read_blyt_f32(endian: Endian, bytes: &[u8]) -> f32 {
    f32::from_bits(endian.read_u32(bytes))
}

#[derive(Debug, Clone, Copy)]
struct BlytTransformFrame {
    pane_idx: Option<usize>,
    center_x: f64,
    center_y: f64,
    width: f64,
    height: f64,
    scale_x: f64,
    scale_y: f64,
}

/// Parses a Nintendo `FLYT` (`.bflyt`) layout binary from untrusted bytes.
pub fn parse_blyt_bytes(data: &[u8]) -> Result<BlytFile> {
    if data.len() < 20 || &data[0..4] != b"FLYT" {
        return Err(Error::Value("invalid BLYT header (expected FLYT)".into()));
    }
    let endian =
        Endian::from_bom(data[4], data[5]).ok_or_else(|| Error::Value("invalid FLYT byte-order mark".into()))?;
    let header_len = usize::from(endian.read_u16(&data[6..8]));
    if header_len < 20 || header_len > data.len() {
        return Err(Error::Value("invalid FLYT header length".into()));
    }
    let version = endian.read_u32(&data[8..12]);
    let file_size = endian.read_u32(&data[12..16]) as usize;
    if file_size > data.len() {
        return Err(Error::Value("FLYT declared file size exceeds buffer".into()));
    }
    let section_count = usize::from(endian.read_u16(&data[16..18]));
    if section_count > MAX_BLYT_SECTIONS {
        return Err(Error::Value(format!("FLYT section count {section_count} exceeds limit")));
    }

    let limit = if file_size >= header_len { file_size } else { data.len() };
    let mut pos = header_len;

    let mut drawn_from_center = true;
    let mut canvas_width = 1920.0f64;
    let mut canvas_height = 1080.0f64;
    let mut has_lyt1 = false;

    let mut panes: Vec<BlytPane> = Vec::new();
    let mut stack: Vec<BlytTransformFrame> = Vec::new();
    let mut last_frame: Option<BlytTransformFrame> = None;

    for sec_idx in 0..section_count {
        if pos.checked_add(8).is_none_or(|end| end > limit) {
            return Err(Error::Value(format!("truncated FLYT section {sec_idx} header")));
        }
        let magic = &data[pos..pos + 4];
        let sec_size = endian.read_u32(&data[pos + 4..pos + 8]) as usize;
        if sec_size < 8 {
            return Err(Error::Value(format!("invalid FLYT section {sec_idx} size {sec_size}")));
        }
        let sec_end = pos.checked_add(sec_size).ok_or_else(|| Error::Value("FLYT section offset overflow".into()))?;
        if sec_end > limit {
            return Err(Error::Value(format!("truncated FLYT section {sec_idx} payload")));
        }

        if magic == b"lyt1" {
            if sec_size < 20 {
                return Err(Error::Value("truncated FLYT lyt1 section".into()));
            }
            drawn_from_center = data[pos + 8] != 0;
            let cw = f64::from(read_blyt_f32(endian, &data[pos + 12..pos + 16]));
            let ch = f64::from(read_blyt_f32(endian, &data[pos + 16..pos + 20]));
            if !cw.is_finite() || !ch.is_finite() || cw <= 0.0 || ch <= 0.0 {
                return Err(Error::Value(format!("invalid FLYT lyt1 canvas dimensions {cw}x{ch}")));
            }
            canvas_width = cw;
            canvas_height = ch;
            has_lyt1 = true;
            last_frame = None;
        } else if magic == b"pas1" {
            if stack.len() >= MAX_BLYT_DEPTH {
                return Err(Error::Value("FLYT pane nesting exceeds depth limit".into()));
            }
            let frame = last_frame.unwrap_or(BlytTransformFrame {
                pane_idx: None,
                center_x: 0.0,
                center_y: 0.0,
                width: canvas_width,
                height: canvas_height,
                scale_x: 1.0,
                scale_y: 1.0,
            });
            if let Some(idx) = frame.pane_idx {
                if let Some(p) = panes.get_mut(idx) {
                    p.is_container = true;
                }
            }
            stack.push(frame);
            last_frame = None;
        } else if magic == b"pae1" {
            if stack.pop().is_none() {
                return Err(Error::Value("unmatched FLYT pae1 section".into()));
            }
            last_frame = None;
        } else if let Some(kind) = match magic {
            b"pan1" => Some(BlytPaneKind::Pan1),
            b"pic1" => Some(BlytPaneKind::Pic1),
            b"txt1" => Some(BlytPaneKind::Txt1),
            b"wnd1" => Some(BlytPaneKind::Wnd1),
            b"bnd1" => Some(BlytPaneKind::Bnd1),
            b"prt1" => Some(BlytPaneKind::Prt1),
            _ => None,
        } {
            if sec_size < 0x54 {
                return Err(Error::Value(format!("truncated FLYT pane section {sec_idx}")));
            }
            let flags = data[pos + 8];
            let origin = data[pos + 9];
            let name_raw = &data[pos + 0x0C..pos + 0x24];
            let nul_pos = name_raw.iter().position(|&b| b == 0).unwrap_or(name_raw.len());
            let name = String::from_utf8_lossy(&name_raw[..nul_pos]).into_owned();

            let tx = read_blyt_f32(endian, &data[pos + 0x2C..pos + 0x30]);
            let ty = read_blyt_f32(endian, &data[pos + 0x30..pos + 0x34]);
            let tz = read_blyt_f32(endian, &data[pos + 0x34..pos + 0x38]);
            let rx = read_blyt_f32(endian, &data[pos + 0x38..pos + 0x3C]);
            let ry = read_blyt_f32(endian, &data[pos + 0x3C..pos + 0x40]);
            let rz = read_blyt_f32(endian, &data[pos + 0x40..pos + 0x44]);
            let sx = read_blyt_f32(endian, &data[pos + 0x44..pos + 0x48]);
            let sy = read_blyt_f32(endian, &data[pos + 0x48..pos + 0x4C]);
            let w = read_blyt_f32(endian, &data[pos + 0x4C..pos + 0x50]);
            let h = read_blyt_f32(endian, &data[pos + 0x50..pos + 0x54]);

            for (label, val) in [("tx", tx), ("ty", ty), ("sx", sx), ("sy", sy), ("w", w), ("h", h)] {
                if !val.is_finite() {
                    return Err(Error::Value(format!("non-finite FLYT pane {label} in {name:?}")));
                }
            }

            let parent = stack.last().copied().unwrap_or(BlytTransformFrame {
                pane_idx: None,
                center_x: 0.0,
                center_y: 0.0,
                width: canvas_width,
                height: canvas_height,
                scale_x: 1.0,
                scale_y: 1.0,
            });
            let pw = if parent.width > 0.0 { parent.width } else { canvas_width };
            let ph = if parent.height > 0.0 { parent.height } else { canvas_height };

            let ox = origin & 0x03;
            let oy = (origin >> 2) & 0x03;
            let px = (origin >> 4) & 0x03;
            let py = (origin >> 6) & 0x03;

            let anchor_x = match px {
                1 => parent.center_x - pw / 2.0,
                2 => parent.center_x + pw / 2.0,
                _ => parent.center_x,
            };
            let anchor_y = match py {
                1 => parent.center_y + ph / 2.0,
                2 => parent.center_y - ph / 2.0,
                _ => parent.center_y,
            };

            let orig_x = anchor_x + f64::from(tx) * parent.scale_x;
            let orig_y = anchor_y + f64::from(ty) * parent.scale_y;
            let world_sx = parent.scale_x * f64::from(sx);
            let world_sy = parent.scale_y * f64::from(sy);
            let sw = f64::from(w) * world_sx.abs();
            let sh = f64::from(h) * world_sy.abs();

            let cx = match ox {
                1 => orig_x + sw / 2.0,
                2 => orig_x - sw / 2.0,
                _ => orig_x,
            };
            let cy = match oy {
                1 => orig_y - sh / 2.0,
                2 => orig_y + sh / 2.0,
                _ => orig_y,
            };

            let (screen_x, screen_y) = if drawn_from_center {
                ((canvas_width / 2.0) + cx - sw / 2.0, (canvas_height / 2.0) - cy - sh / 2.0)
            } else {
                (cx - sw / 2.0, cy - sh / 2.0)
            };

            let idx = panes.len();
            panes.push(BlytPane {
                kind,
                name,
                flags,
                origin,
                translate: [tx, ty, tz],
                rotate: [rx, ry, rz],
                scale: [sx, sy],
                size: [w, h],
                depth: stack.len(),
                is_container: false,
                screen_rect: Rect { x: round3(screen_x), y: round3(screen_y), w: round3(sw), h: round3(sh) },
            });
            last_frame = Some(BlytTransformFrame {
                pane_idx: Some(idx),
                center_x: cx,
                center_y: cy,
                width: sw,
                height: sh,
                scale_x: world_sx,
                scale_y: world_sy,
            });
        } else {
            last_frame = None;
        }

        pos = sec_end;
    }

    if !has_lyt1 && panes.is_empty() {
        return Err(Error::Value("FLYT file contains neither lyt1 nor pane sections".into()));
    }

    Ok(BlytFile { endian, version, drawn_from_center, canvas_width, canvas_height, panes })
}

impl BlytFile {
    /// Converts extracted `FLYT` panes into top-left 16:9 `UiLayoutInput` design panes.
    pub fn to_ui_layout(&self) -> UiLayoutInput {
        let mut seen = HashSet::new();
        let mut out_panes = Vec::new();
        for (i, pane) in self.panes.iter().enumerate() {
            if pane.screen_rect.w <= 0.0 || pane.screen_rect.h <= 0.0 {
                continue;
            }
            let base_id = if pane.name.trim().is_empty() { format!("pane_{i}") } else { pane.name.trim().to_string() };
            let mut id = base_id.clone();
            let mut suffix = 2usize;
            while !seen.insert(id.clone()) {
                id = format!("{base_id}#{suffix}");
                suffix += 1;
            }
            let candidate = UiPaneInput {
                id,
                x: pane.screen_rect.x,
                y: pane.screen_rect.y,
                w: pane.screen_rect.w,
                h: pane.screen_rect.h,
                role: None,
            };
            let full_bleed = is_full_bleed(&candidate, self.canvas_width, self.canvas_height);
            let role = if full_bleed && matches!(pane.kind, BlytPaneKind::Pic1 | BlytPaneKind::Pan1) {
                Some("backdrop_cover".to_string())
            } else {
                Some("auto".to_string())
            };
            out_panes.push(UiPaneInput { role, ..candidate });
        }
        UiLayoutInput {
            design_width: Some(self.canvas_width),
            design_height: Some(self.canvas_height),
            panes: out_panes,
        }
    }
}

/// Reads a `.bflyt` or `<archive.sarc|.szs>!<member.bflyt>` layout and converts it to [`UiLayoutInput`].
pub fn extract_blyt_layout(path: &Path) -> Result<UiLayoutInput> {
    let (file_path, inner_member) = if path.exists() {
        (path.to_path_buf(), None)
    } else if let Some((outer, inner)) = path.to_string_lossy().split_once('!') {
        if inner.trim().is_empty() {
            return Err(Error::Value(format!("empty archive member path in {}", path.display())));
        }
        (Path::new(outer).to_path_buf(), Some(inner.to_string()))
    } else {
        (path.to_path_buf(), None)
    };

    let meta = std::fs::metadata(&file_path).map_err(|e| io_error(&file_path, &e))?;
    if meta.len() > MAX_CONTENT_FILE_BYTES as u64 {
        return Err(Error::Value(format!(
            "{} exceeds {} byte layout file limit",
            file_path.display(),
            MAX_CONTENT_FILE_BYTES
        )));
    }
    let raw = read(&file_path)?;
    let unwrapped = if is_yaz0(&raw) { decompress_yaz0(&raw)?.0 } else { raw };

    let blyt_bytes = if is_sarc(&unwrapped) {
        let member = inner_member.as_deref().ok_or_else(|| {
            Error::Value(format!(
                "{} is a SARC/SZS archive; specify !<member.bflyt> to extract a layout",
                file_path.display()
            ))
        })?;
        let sarc = SarcArchive::parse(&unwrapped)?;
        let idx = sarc
            .find_entry_index(member)
            .ok_or_else(|| Error::Value(format!("layout member {member:?} not found in {}", file_path.display())))?;
        let data = &sarc.entries[idx].data;
        if is_yaz0(data) {
            decompress_yaz0(data)?.0
        } else {
            data.clone()
        }
    } else {
        if inner_member.is_some() {
            return Err(Error::Value(format!("{} is not a SARC/SZS archive", file_path.display())));
        }
        unwrapped
    };

    Ok(parse_blyt_bytes(&blyt_bytes)?.to_ui_layout())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_screen_config() -> ScreenConfig {
        let toml = br#"format = "pnk-display/1"

[support]
min_aspect = 1.0
max_aspect = 2.4
modes = ["native_fill", "16:9", "21:9", "16:10", "4:3"]
grade = "full"
respect_safe_insets = true

[resolution]
strategy = "hor_plus_vert_plus"
base_handheld = [1280, 720]
base_docked = [1920, 1080]
align = 8
anchor = "game.display.set_res"

[camera]
wider_fov_mode = "maintain_y_fov"
taller_fov_mode = "maintain_x_fov"
unconstrain_aspect = true
movies = "aspect_fit"

[ui]
mode = "reanchor"
engine_rules = "display/ui_ue.toml"
safe_area_margin_pct = 1.5
"#;
        parse_screen_config(toml).unwrap()
    }

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() <= 0.05
    }

    #[test]
    fn parses_named_and_decimal_aspects_and_rejects_bad_values() {
        assert!(approx(parse_aspect("16:9").unwrap().ratio, 16.0 / 9.0));
        assert!(approx(parse_aspect("16:10").unwrap().ratio, 1.6));
        assert!(approx(parse_aspect("19.5:9").unwrap().ratio, 19.5 / 9.0));
        assert!(approx(parse_aspect("20:9").unwrap().ratio, 20.0 / 9.0));
        assert!(approx(parse_aspect("21:9").unwrap().ratio, 21.0 / 9.0));
        assert!(approx(parse_aspect("4:3").unwrap().ratio, 4.0 / 3.0));
        assert!(approx(parse_aspect("1:1").unwrap().ratio, 1.0));
        assert!(approx(parse_aspect("2.222").unwrap().ratio, 2.222));

        assert!(parse_aspect("0:9").is_err());
        assert!(parse_aspect("16:0").is_err());
        assert!(parse_aspect("-20:9").is_err());
        assert!(parse_aspect("bad").is_err());
        assert!(parse_aspect("10:1:1").is_err());
    }

    #[test]
    fn plans_16_9_identity_without_distortion() {
        let cfg = full_screen_config();
        let target = parse_aspect("16:9").unwrap();
        let plan =
            plan_display_from_config(&cfg, &target, OperationMode::Handheld, SafeInsets::default(), None).unwrap();

        assert_eq!(plan.resolution.width, 1280);
        assert_eq!(plan.resolution.height, 720);
        assert_eq!(plan.resolution.orientation, "identity");
        assert!(!plan.resolution.clamped);
        assert!(!plan.resolution.fallback_to_16_9);
        assert!(approx(plan.resolution.aspect_scale_x, 1.0));
        assert!(approx(plan.resolution.aspect_scale_y, 1.0));
        assert_eq!(plan.camera.movie.fit_kind, "exact");
        assert_eq!(plan.camera.movie.pixels, Rect { x: 0.0, y: 0.0, w: 1280.0, h: 720.0 });
    }

    #[test]
    fn plans_20_9_hor_plus_and_pillarbox_movie_fit() {
        let cfg = full_screen_config();
        let target = parse_aspect("20:9").unwrap();
        let plan = plan_display_from_config(&cfg, &target, OperationMode::Docked, SafeInsets::default(), None).unwrap();

        assert_eq!(plan.resolution.width, 2400);
        assert_eq!(plan.resolution.height, 1080);
        assert_eq!(plan.resolution.width % 8, 0);
        assert_eq!(plan.resolution.orientation, "wider_hor_plus");
        assert_eq!(plan.camera.fov_mode, "maintain_y_fov");
        assert!(approx(plan.camera.aspect_scale_x, 1.25));
        assert!(approx(plan.camera.aspect_scale_y, 0.8));
        assert_eq!(plan.camera.movie.mode, "aspect_fit");
        assert_eq!(plan.camera.movie.fit_kind, "pillarbox");
        assert!(approx(plan.camera.movie.pixels.x, 240.0));
        assert!(approx(plan.camera.movie.pixels.y, 0.0));
        assert!(approx(plan.camera.movie.pixels.w, 1920.0));
        assert!(approx(plan.camera.movie.pixels.h, 1080.0));
    }

    #[test]
    fn plans_4_3_and_1_1_vert_plus_and_letterbox_movie_fit() {
        let cfg = full_screen_config();

        let p43 = plan_display_from_config(
            &cfg,
            &parse_aspect("4:3").unwrap(),
            OperationMode::Handheld,
            SafeInsets::default(),
            None,
        )
        .unwrap();
        assert_eq!(p43.resolution.width, 1280);
        assert_eq!(p43.resolution.height, 960);
        assert_eq!(p43.resolution.orientation, "taller_vert_plus");
        assert_eq!(p43.camera.fov_mode, "maintain_x_fov");
        assert_eq!(p43.camera.movie.fit_kind, "letterbox");
        assert!(approx(p43.camera.movie.pixels.x, 0.0));
        assert!(approx(p43.camera.movie.pixels.y, 120.0));
        assert!(approx(p43.camera.movie.pixels.w, 1280.0));
        assert!(approx(p43.camera.movie.pixels.h, 720.0));

        let p11 = plan_display_from_config(
            &cfg,
            &parse_aspect("1:1").unwrap(),
            OperationMode::Handheld,
            SafeInsets::default(),
            None,
        )
        .unwrap();
        assert_eq!(p11.resolution.width, 1280);
        assert_eq!(p11.resolution.height, 1280);
        assert_eq!(p11.resolution.orientation, "taller_vert_plus");
        assert_eq!(p11.camera.fov_mode, "maintain_x_fov");
        assert_eq!(p11.camera.movie.fit_kind, "letterbox");
        assert!(approx(p11.camera.movie.pixels.y, 280.0));
    }

    #[test]
    fn clamps_aspect_bounds_and_handles_16_9_fallback() {
        let cfg = full_screen_config();
        let ultra = parse_aspect("32:9").unwrap();
        let clamped_plan =
            plan_display_from_config(&cfg, &ultra, OperationMode::Handheld, SafeInsets::default(), None).unwrap();
        assert!(clamped_plan.resolution.clamped);
        assert!(!clamped_plan.resolution.fallback_to_16_9);
        assert!(approx(clamped_plan.resolution.effective_aspect, 2.4));
        assert_eq!(clamped_plan.resolution.width, 1728);
        assert_eq!(clamped_plan.resolution.height, 720);

        let locked_toml = br#"format = "pnk-display/1"
[support]
min_aspect = 1.0
max_aspect = 2.4
modes = ["16:9"]
grade = "pillarbox-ui"
"#;
        let locked_cfg = parse_screen_config(locked_toml).unwrap();
        let fb = plan_display_from_config(
            &locked_cfg,
            &parse_aspect("20:9").unwrap(),
            OperationMode::Handheld,
            SafeInsets::default(),
            None,
        )
        .unwrap();
        assert!(fb.resolution.fallback_to_16_9);
        assert_eq!(fb.resolution.width, 1280);
        assert_eq!(fb.resolution.height, 720);
    }

    #[test]
    fn reanchors_hud_corners_backdrop_linked_and_rigid_warnings_on_20_9_with_cutout() {
        let cfg = full_screen_config();
        let target = parse_aspect("20:9").unwrap();
        let insets = SafeInsets { left: 0.05, top: 0.0, right: 0.02, bottom: 0.02 };

        let layout = UiLayoutInput {
            design_width: Some(1920.0),
            design_height: Some(1080.0),
            panes: vec![
                UiPaneInput {
                    id: "bg".into(),
                    x: 0.0,
                    y: 0.0,
                    w: 1920.0,
                    h: 1080.0,
                    role: Some("backdrop_cover".into()),
                },
                UiPaneInput { id: "hp_bar".into(), x: 40.0, y: 30.0, w: 420.0, h: 64.0, role: Some("auto".into()) },
                UiPaneInput {
                    id: "hp_icon".into(),
                    x: 24.0,
                    y: 38.0,
                    w: 48.0,
                    h: 48.0,
                    role: Some("linked:hp_bar".into()),
                },
                UiPaneInput { id: "minimap".into(), x: 1620.0, y: 820.0, w: 260.0, h: 220.0, role: None },
                UiPaneInput {
                    id: "dialog".into(),
                    x: 560.0,
                    y: 340.0,
                    w: 800.0,
                    h: 400.0,
                    role: Some("center".into()),
                },
                UiPaneInput {
                    id: "script_bar".into(),
                    x: -260.0,
                    y: 500.0,
                    w: 200.0,
                    h: 60.0,
                    role: Some("rigid".into()),
                },
            ],
        };

        let plan = plan_display_from_config(&cfg, &target, OperationMode::Docked, insets, Some(&layout)).unwrap();
        let ui = plan.ui.as_ref().unwrap();
        assert!(approx(ui.live_width, 2400.0));
        assert!(approx(ui.live_height, 1080.0));
        // Effective left inset = 0.05 + 0.015 = 0.065 -> 156.0 px on 2400 live width.
        assert!(approx(ui.safe_rect.x, 156.0));

        let by_id: HashMap<&str, &PlannedUiPane> = ui.panes.iter().map(|p| (p.id.as_str(), p)).collect();

        // Backdrop scales uniformly by 1.25x to cover 2400x1080 with zero distortion.
        let bg = by_id["bg"];
        assert_eq!(bg.anchor, "full_bleed_cover");
        assert!(approx(bg.placed.w, 2400.0));
        assert!(approx(bg.placed.h, 1350.0));
        assert!(approx(bg.placed.x, 0.0));
        assert!(approx(bg.placed.y, -135.0));

        // Top-left health bar shifted out of the camera cutout (clamped from x=40 -> 156).
        let hp = by_id["hp_bar"];
        assert_eq!(hp.anchor, "top_left");
        assert!(hp.safe_area_clamped);
        assert!(approx(hp.placed.x, 156.0));
        assert!(approx(hp.placed.y, 30.0));

        // Linked icon moves by the exact rigid delta of hp_bar (+116, 0).
        let icon = by_id["hp_icon"];
        assert_eq!(icon.anchor, "linked:hp_bar");
        assert!(approx(icon.delta_x, hp.delta_x));
        assert!(approx(icon.delta_y, hp.delta_y));
        assert!(approx(icon.placed.x, 24.0 + hp.delta_x));

        // Bottom-right minimap shifts toward the right edge and clamps inside right safe inset (2400 * (1 - 0.035) = 2316).
        let map = by_id["minimap"];
        assert_eq!(map.anchor, "bottom_right");
        assert!(map.safe_area_clamped);
        assert!(approx(map.placed.x + map.placed.w, 2316.0));
        assert!(approx(map.placed.w, 260.0));
        assert!(approx(map.placed.h, 220.0));

        // Centered dialog stays centered in the live 2400 canvas (pad_x = 240 -> 560 + 240 = 800) and unstretched.
        let dialog = by_id["dialog"];
        assert_eq!(dialog.anchor, "center");
        assert!(approx(dialog.placed.x, 800.0));
        assert!(approx(dialog.placed.y, 340.0));
        assert!(approx(dialog.placed.w, 800.0));

        // Rigid widget placed at pad_x - 260 = -20 triggers BOTH canvas overflow and safe-area overlap warnings!
        assert!(ui.warnings.iter().any(|w| w.pane_id == "script_bar" && w.code == "rigid_canvas_overflow"));
        assert!(ui.warnings.iter().any(|w| w.pane_id == "script_bar" && w.code == "rigid_safe_area_overlap"));
    }

    #[test]
    fn reanchors_vert_plus_4_3_panes_to_top_and_bottom_edges() {
        let cfg = full_screen_config();
        let target = parse_aspect("4:3").unwrap();
        let layout = UiLayoutInput {
            design_width: Some(1920.0),
            design_height: Some(1080.0),
            panes: vec![
                UiPaneInput { id: "top_banner".into(), x: 660.0, y: 24.0, w: 600.0, h: 60.0, role: None },
                UiPaneInput { id: "help_bar".into(), x: 460.0, y: 1000.0, w: 1000.0, h: 56.0, role: None },
                UiPaneInput { id: "pause_box".into(), x: 660.0, y: 390.0, w: 600.0, h: 300.0, role: None },
            ],
        };

        let plan =
            plan_display_from_config(&cfg, &target, OperationMode::Handheld, SafeInsets::default(), Some(&layout))
                .unwrap();
        let ui = plan.ui.as_ref().unwrap();
        assert!(approx(ui.live_width, 1920.0));
        assert!(approx(ui.live_height, 1440.0));

        let by_id: HashMap<&str, &PlannedUiPane> = ui.panes.iter().map(|p| (p.id.as_str(), p)).collect();
        // Top banner stays anchored to top (clamped to margin 1.5% of 1440 = 21.6, so y=24 stays 24).
        assert_eq!(by_id["top_banner"].anchor, "top_center");
        assert!(approx(by_id["top_banner"].placed.y, 24.0));
        // Help bar shifts down to bottom of 1440 canvas (1440 - (1080 - 1000) = 1360; 1360 + 56 = 1416 <= 1418.4).
        assert_eq!(by_id["help_bar"].anchor, "bottom_center");
        assert!(approx(by_id["help_bar"].placed.y, 1360.0));
        // Pause box stays centered vertically (pad_y = 180 -> 390 + 180 = 570).
        assert_eq!(by_id["pause_box"].anchor, "center");
        assert!(approx(by_id["pause_box"].placed.y, 570.0));
    }

    fn write_flyt_f32(endian: Endian, v: f32, out: &mut Vec<u8>) {
        endian.write_u32(v.to_bits(), out);
    }

    fn build_flyt_section_pan_like(
        endian: Endian,
        magic: &[u8; 4],
        name: &str,
        flags: u8,
        origin: u8,
        pos: [f32; 2],
        size: [f32; 2],
    ) -> Vec<u8> {
        let [tx, ty] = pos;
        let [w, h] = size;
        let mut s = Vec::with_capacity(0x54);
        s.extend_from_slice(magic);
        endian.write_u32(0x54, &mut s);
        s.push(flags);
        s.push(origin);
        s.push(255); // alpha
        s.push(0); // pane_mag_flags
        let mut name_buf = [0u8; 24];
        let bytes = name.as_bytes();
        let copy_len = bytes.len().min(23);
        name_buf[..copy_len].copy_from_slice(&bytes[..copy_len]);
        s.extend_from_slice(&name_buf);
        s.extend_from_slice(&[0u8; 8]); // userdata
        write_flyt_f32(endian, tx, &mut s);
        write_flyt_f32(endian, ty, &mut s);
        write_flyt_f32(endian, 0.0, &mut s); // tz
        write_flyt_f32(endian, 0.0, &mut s); // rx
        write_flyt_f32(endian, 0.0, &mut s); // ry
        write_flyt_f32(endian, 0.0, &mut s); // rz
        write_flyt_f32(endian, 1.0, &mut s); // sx
        write_flyt_f32(endian, 1.0, &mut s); // sy
        write_flyt_f32(endian, w, &mut s);
        write_flyt_f32(endian, h, &mut s);
        s
    }

    fn build_synthetic_flyt(endian: Endian, canvas_w: f32, canvas_h: f32) -> Vec<u8> {
        let mut sections: Vec<Vec<u8>> = Vec::new();
        // lyt1 (20 bytes)
        let mut lyt1 = Vec::new();
        lyt1.extend_from_slice(b"lyt1");
        endian.write_u32(20, &mut lyt1);
        lyt1.push(1); // drawn_from_center = true
        lyt1.extend_from_slice(&[0u8; 3]);
        write_flyt_f32(endian, canvas_w, &mut lyt1);
        write_flyt_f32(endian, canvas_h, &mut lyt1);
        sections.push(lyt1);

        // RootPane (pan1, full canvas container)
        sections.push(build_flyt_section_pan_like(
            endian,
            b"pan1",
            "RootPane",
            1,
            0x00,
            [0.0, 0.0],
            [canvas_w, canvas_h],
        ));
        let mut pas1 = Vec::new();
        pas1.extend_from_slice(b"pas1");
        endian.write_u32(8, &mut pas1);
        sections.push(pas1.clone());

        // Full-bleed backdrop pic1
        sections.push(build_flyt_section_pan_like(
            endian,
            b"pic1",
            "P_Backdrop",
            1,
            0x00,
            [0.0, 0.0],
            [canvas_w, canvas_h],
        ));

        // Top-left HUD container pan1 (center-origin offset from center)
        let tl_w = 320.0;
        let tl_h = 64.0;
        let tl_x = 32.0;
        let tl_y = 24.0;
        let tl_tx = (tl_x + tl_w / 2.0) - canvas_w / 2.0;
        let tl_ty = canvas_h / 2.0 - (tl_y + tl_h / 2.0);
        sections.push(build_flyt_section_pan_like(
            endian,
            b"pan1",
            "N_HudTopLeft",
            1,
            0x00,
            [tl_tx, tl_ty],
            [tl_w, tl_h],
        ));

        // Bottom-right HUD text using explicit parent/own Right+Bottom origin (0xAA)
        let br_origin = (2 << 6) | (2 << 4) | (2 << 2) | 2;
        sections.push(build_flyt_section_pan_like(
            endian,
            b"txt1",
            "T_Minimap",
            1,
            br_origin,
            [-24.0, 24.0],
            [240.0, 160.0],
        ));

        // Center-anchored window wnd1
        sections.push(build_flyt_section_pan_like(
            endian,
            b"wnd1",
            "W_CenterDialog",
            1,
            0x00,
            [0.0, 0.0],
            [520.0, 260.0],
        ));

        let mut pae1 = Vec::new();
        pae1.extend_from_slice(b"pae1");
        endian.write_u32(8, &mut pae1);
        sections.push(pae1);

        let body_len: usize = sections.iter().map(Vec::len).sum();
        let total_size = (20 + body_len) as u32;
        let mut out = Vec::with_capacity(total_size as usize);
        out.extend_from_slice(b"FLYT");
        out.extend_from_slice(&endian.bom_bytes());
        endian.write_u16(20, &mut out);
        endian.write_u32(0x0502_0000, &mut out);
        endian.write_u32(total_size, &mut out);
        endian.write_u16(sections.len() as u16, &mut out);
        endian.write_u16(0, &mut out);
        for sec in sections {
            out.extend_from_slice(&sec);
        }
        out
    }

    #[test]
    fn blyt_parses_le_and_be_and_reanchors_20_9_and_4_3_with_insets() {
        for (endian, cw, ch) in [(Endian::Little, 1280.0f32, 720.0f32), (Endian::Big, 1920.0f32, 1080.0f32)] {
            let flyt_bytes = build_synthetic_flyt(endian, cw, ch);
            assert!(is_blyt(&flyt_bytes));
            let parsed = parse_blyt_bytes(&flyt_bytes).unwrap();
            assert_eq!(parsed.endian, endian);
            assert!(approx(parsed.canvas_width, f64::from(cw)));
            assert!(approx(parsed.canvas_height, f64::from(ch)));
            assert!(parsed.panes[0].is_container);
            assert_eq!(parsed.panes.len(), 5);

            let layout = parsed.to_ui_layout();
            assert_eq!(layout.design_width, Some(f64::from(cw)));
            assert_eq!(layout.design_height, Some(f64::from(ch)));
            assert_eq!(layout.panes[0].role.as_deref(), Some("backdrop_cover"));
            assert_eq!(layout.panes[1].role.as_deref(), Some("backdrop_cover"));
            assert_eq!(layout.panes[2].role.as_deref(), Some("auto"));
            assert_eq!(layout.panes[3].role.as_deref(), Some("auto"));
            assert_eq!(layout.panes[4].role.as_deref(), Some("auto"));

            let cfg = full_screen_config();
            let insets = SafeInsets { left: 0.05, top: 0.0, right: 0.02, bottom: 0.02 };
            let plan_20_9 = plan_display_from_config(
                &cfg,
                &parse_aspect("20:9").unwrap(),
                OperationMode::Docked,
                insets,
                Some(&layout),
            )
            .unwrap();
            let ui20 = plan_20_9.ui.as_ref().unwrap();
            let map20: HashMap<&str, &PlannedUiPane> = ui20.panes.iter().map(|p| (p.id.as_str(), p)).collect();
            assert_eq!(map20["P_Backdrop"].anchor, "full_bleed_cover");
            assert_eq!(map20["N_HudTopLeft"].anchor, "top_left");
            assert!(map20["N_HudTopLeft"].safe_area_clamped);
            assert_eq!(map20["T_Minimap"].anchor, "bottom_right");
            assert!(map20["T_Minimap"].safe_area_clamped);
            assert_eq!(map20["W_CenterDialog"].anchor, "center");

            let plan_4_3 = plan_display_from_config(
                &cfg,
                &parse_aspect("4:3").unwrap(),
                OperationMode::Handheld,
                SafeInsets::default(),
                Some(&layout),
            )
            .unwrap();
            let ui43 = plan_4_3.ui.as_ref().unwrap();
            let map43: HashMap<&str, &PlannedUiPane> = ui43.panes.iter().map(|p| (p.id.as_str(), p)).collect();
            assert_eq!(map43["P_Backdrop"].anchor, "full_bleed_cover");
            assert_eq!(map43["N_HudTopLeft"].anchor, "top_left");
            assert_eq!(map43["T_Minimap"].anchor, "bottom_right");
            assert!(map43["T_Minimap"].delta_y > 100.0);
        }
    }

    #[test]
    fn blyt_extracts_from_nested_szs_sarc_archive() {
        let dir = std::env::temp_dir().join(format!("mistel-blyt-szs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let flyt = build_synthetic_flyt(Endian::Little, 1280.0, 720.0);
        let mut sarc = SarcArchive::new(Endian::Little);
        sarc.add_entry("blyt/HudMain.bflyt", flyt);
        let szs = crate::content_patch::compress_yaz0(&sarc.serialize().unwrap(), 0x2000, 0).unwrap();
        let szs_path = dir.join("Hud.szs");
        std::fs::write(&szs_path, &szs).unwrap();

        let spec_path = std::path::PathBuf::from(format!("{}!blyt/HudMain.bflyt", szs_path.display()));
        let layout = extract_blyt_layout(&spec_path).unwrap();
        assert_eq!(layout.design_width, Some(1280.0));
        assert_eq!(layout.design_height, Some(720.0));
        assert_eq!(layout.panes.len(), 5);
        assert_eq!(layout.panes[2].id, "N_HudTopLeft");
        assert!(approx(layout.panes[2].x, 32.0));
        assert!(approx(layout.panes[2].y, 24.0));

        assert!(parse_blyt_bytes(b"FLYT\xFF\xFE\x14\x00").is_err());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn half_aspect_halves_target_and_honors_screen_config_flag() {
        let half = parse_aspect("half:20:9").unwrap();
        assert!(half.half_aspect);
        assert!(approx(half.ratio, 10.0 / 9.0));

        let raw = br#"format = "pnk-display/1"

[support]
min_aspect = 1.0
max_aspect = 2.4
modes = ["native_fill", "half_aspect"]
grade = "full"
half_aspect = true
"#;
        let cfg = parse_screen_config(raw).unwrap();
        assert!(cfg.half_aspect);
        let plan = plan_display_from_config(&cfg, &half, OperationMode::Handheld, SafeInsets::default(), None).unwrap();
        assert!(plan.half_aspect);
        assert!(approx(plan.resolution.requested_aspect, 1.1111));
        assert_eq!(plan.resolution.orientation, "taller_vert_plus");
        assert!(plan.warnings.is_empty());

        let half_2 = parse_aspect_with_half("20:9", true).unwrap();
        assert_eq!(half_2.spec, "half:20:9");
        assert!(approx(half_2.ratio, 10.0 / 9.0));
    }
}
