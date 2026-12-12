//! Runtime-parameterized Native Screen Fill planner and UI layout re-anchoring engine.
//!
//! Evaluates a `pnk-display/1` (`display/screen.toml`) configuration against a live target
//! display shape, Android normalized `SafeInsets`, operation mode (`handheld` or `docked`),
//! and an optional list of 16:9 UI design panes.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use pnk::{parse_screen_config, ScreenConfig, ScreenFillGrade};
use serde::{Deserialize, Serialize};

use crate::error::{read, Error, Result};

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
}

/// Parses an aspect ratio string such as `"16:9"`, `"19.5:9"`, `"20:9"`, `"4:3"`, `"1:1"`, or `"2.222"`.
pub fn parse_aspect(raw: &str) -> Result<TargetAspect> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(Error::Value("aspect ratio must not be empty".into()));
    }
    let ratio = if let Some((w_str, h_str)) = trimmed.split_once(':') {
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
        let val: f64 =
            trimmed.parse().map_err(|_| Error::Value(format!("invalid decimal aspect ratio {trimmed:?}")))?;
        if !val.is_finite() || val <= 0.0 {
            return Err(Error::Value(format!("aspect ratio must be a positive finite number: {trimmed:?}")));
        }
        val
    };
    if !(MIN_ALLOWED_ASPECT..=MAX_ALLOWED_ASPECT).contains(&ratio) {
        return Err(Error::Value(format!(
            "aspect ratio {ratio:.4} is outside the supported range {MIN_ALLOWED_ASPECT}..={MAX_ALLOWED_ASPECT}"
        )));
    }
    Ok(TargetAspect { spec: trimmed.to_string(), ratio })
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

fn mode_allows_target(modes: &[String], requested_aspect: f64) -> bool {
    if modes.is_empty() {
        return true;
    }
    for m in modes {
        let lower = m.trim().to_ascii_lowercase();
        if lower == "native_fill" || lower == "native" {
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

    let mut effective_aspect = if !mode_allows_target(&config.modes, target.ratio) {
        fallback_to_16_9 = true;
        warnings.push(format!("target aspect {} is not permitted by support.modes; falling back to 16:9", target.spec));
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

    if !config.respect_safe_insets
        && (insets.left > 0.0 || insets.top > 0.0 || insets.right > 0.0 || insets.bottom > 0.0)
    {
        warnings.push("display/screen.toml sets respect_safe_insets = false; device safe insets were ignored".into());
    }

    Ok(DisplayPlanReport {
        ok: true,
        grade: grade_str(config.grade).to_string(),
        respect_safe_insets: config.respect_safe_insets,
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

/// Loads `display/screen.toml` (and optional panes JSON) from disk and computes a Native Screen Fill plan.
pub fn plan_display_from_files(
    screen_toml_path: &Path,
    aspect_spec: &str,
    mode: OperationMode,
    insets: SafeInsets,
    panes_json_path: Option<&Path>,
) -> Result<DisplayPlanReport> {
    let screen_bytes = read(screen_toml_path)?;
    let config = parse_screen_config(&screen_bytes)?;
    let target = parse_aspect(aspect_spec)?;
    let layout = match panes_json_path {
        Some(p) => {
            let bytes = read(p)?;
            Some(parse_ui_layout_json(&bytes)?)
        }
        None => None,
    };
    plan_display_from_config(&config, &target, mode, insets, layout.as_ref())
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
}
