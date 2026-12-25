//! Parser and contract validator for `content/*.toml` (`mistel-content-patch/1`).

use pnk_format::{validate_zero_game_data, PnkError, MAX_PATH_BYTES};
use toml::Value;

use crate::mod_kit::validate_romfs_only_path;
use crate::toml_util::{is_hex, opt_str, parse_strict_toml, req_str};

/// Allowed target scope when validating `mistel-content-patch/1` recipes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TargetScope {
    #[default]
    Any,
    /// Hard data-only lock enforced for `pnk-mod/1` and `layer = "mod"` recipes.
    RomfsOnly,
}

/// Deterministic merge layer classification for content recipes: `display` < `kit_content` < `mod`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum ContentLayer {
    Display = 0,
    #[default]
    KitContent = 1,
    Mod = 2,
}

impl ContentLayer {
    /// Canonical string representation of this layer.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Display => "display",
            Self::KitContent => "kit_content",
            Self::Mod => "mod",
        }
    }

    /// Parses a layer name matching Mistel's deterministic merge order.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "display" => Some(Self::Display),
            "kit_content" | "content" | "kit" => Some(Self::KitContent),
            "mod" | "mnmf" => Some(Self::Mod),
            _ => None,
        }
    }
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

/// Full contract validation summary for one `content/*.toml` recipe file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentRecipeValidation {
    pub default_layer: ContentLayer,
    pub layers: Vec<ContentLayer>,
    pub recipe: ContentRecipeFile,
}

const CONTENT_KINDS: [&str; 12] =
    ["msbt", "byml", "aamp", "bcsv", "ue_locres", "ue_ini", "ue_umg", "blyt", "bfan", "json", "toml", "yaml"];

fn parse_layer_value(val: &Value, scope: &str) -> Result<ContentLayer, PnkError> {
    let s = val
        .as_str()
        .ok_or_else(|| PnkError::new("schema:patch.layer", format!("{}: `layer` must be a string", scope)))?;
    ContentLayer::parse(s).ok_or_else(|| {
        PnkError::new(
            "recipe.unknown_layer",
            format!("{}: unknown layer {:?} (expected display, kit_content, or mod)", scope, s),
        )
    })
}

/// Validates a relative content recipe target path, allowing `*` wildcards while rejecting
/// traversal (`..`), absolute paths, backslashes, trailing dots, and invalid characters.
fn is_valid_pattern_path(path: &str) -> bool {
    if path.is_empty() || path.len() > MAX_PATH_BYTES {
        return false;
    }
    path.split('/').all(|seg| {
        !seg.is_empty() && !seg.ends_with('.') && seg.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-*".contains(&b))
    })
}

fn validate_recipe_target(target: &str, scope: &str, target_scope: TargetScope) -> Result<(), PnkError> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err(PnkError::new("schema:patch.target", format!("{}.target must be a non-empty string", scope)));
    }
    let (outer, inner) = match trimmed.split_once('!') {
        Some((o, i)) => (o, Some(i)),
        None => (trimmed, None),
    };
    if target_scope == TargetScope::RomfsOnly {
        validate_romfs_only_path(outer, scope)?;
        if let Some(inner_path) = inner {
            validate_romfs_only_path(inner_path, scope)?;
        }
        return Ok(());
    }
    let outer_path = outer
        .strip_prefix("romfs:")
        .or_else(|| outer.strip_prefix("exefs:"))
        .or_else(|| outer.strip_prefix("sdcard:"))
        .unwrap_or(outer);
    if !is_valid_pattern_path(outer_path) {
        return Err(PnkError::new("path", format!("{}: unsafe recipe target path {:?}", scope, target)));
    }
    validate_zero_game_data(outer_path)?;
    if let Some(inner_path) = inner {
        if !is_valid_pattern_path(inner_path) {
            return Err(PnkError::new("path", format!("{}: unsafe inner target path {:?}", scope, inner_path)));
        }
        validate_zero_game_data(inner_path)?;
    }
    Ok(())
}

/// Parses and validates one `content/*.toml` recipe file (`mistel-content-patch/1`), enforcing
/// `target_scope` (such as [`TargetScope::RomfsOnly`] for `pnk-mod/1` mods).
pub fn validate_content_recipe_with_scope(
    path: &str,
    bytes: &[u8],
    target_scope: TargetScope,
) -> Result<ContentRecipeValidation, PnkError> {
    validate_zero_game_data(path)?;
    let doc = parse_strict_toml(bytes, "mistel-content-patch/1", path)?;
    let default_layer = match doc.get("layer") {
        None => ContentLayer::KitContent,
        Some(v) => parse_layer_value(v, path)?,
    };

    let mut layers = vec![default_layer];
    let mut patches = Vec::new();
    if let Some(arr) = doc.get("patch") {
        let items =
            arr.as_array().ok_or_else(|| PnkError::new("schema:patch", "`patch` must be an array of tables"))?;
        for (idx, item) in items.iter().enumerate() {
            let scope = format!("{}:patch[{}]", path, idx);
            let t = item.as_table().ok_or_else(|| PnkError::new("schema:patch", "entry must be a table"))?;
            let id = req_str(t, "id", &scope)?.to_string();
            let when = opt_str(t, "when", &scope)?.map(str::to_string);
            let effective_layer = match t.get("layer") {
                Some(v) => {
                    let layer = parse_layer_value(v, &scope)?;
                    if !layers.contains(&layer) {
                        layers.push(layer);
                    }
                    layer
                }
                None => default_layer,
            };
            let kind = req_str(t, "kind", &scope)?;
            if !CONTENT_KINDS.contains(&kind) {
                return Err(PnkError::new("schema:patch.kind", format!("unknown content patch kind {:?}", kind)));
            }
            let target = req_str(t, "target", &scope)?.to_string();
            let eff_scope = if target_scope == TargetScope::RomfsOnly || effective_layer == ContentLayer::Mod {
                TargetScope::RomfsOnly
            } else {
                TargetScope::Any
            };
            validate_recipe_target(&target, &scope, eff_scope)?;
            let expect_format = opt_str(t, "expect_format", &scope)?.map(str::to_string);
            let expect_sha256 = match opt_str(t, "expect_sha256", &scope)? {
                None => None,
                Some(sha) => {
                    let s = sha.trim();
                    if !is_hex(s, 64, 64, false) {
                        return Err(PnkError::new(
                            "schema:patch.expect_sha256",
                            format!("{}: expect_sha256 must be 64 hexadecimal digits", scope),
                        ));
                    }
                    Some(s.to_ascii_lowercase())
                }
            };
            if expect_format.is_none() && expect_sha256.is_none() {
                return Err(PnkError::new(
                    "schema:patch",
                    format!("{}: content patch must specify `expect_format` or `expect_sha256`", scope),
                ));
            }
            if let Some(entries_val) = t.get("entries") {
                if !entries_val.is_table() {
                    return Err(PnkError::new("schema:patch.entries", format!("{scope}: `entries` must be a table")));
                }
            }
            patches.push(ContentPatch { id, when, kind: kind.to_string(), target, expect_format, expect_sha256 });
        }
    }
    Ok(ContentRecipeValidation { default_layer, layers, recipe: ContentRecipeFile { path: path.to_string(), patches } })
}

/// Parses and validates one `content/*.toml` recipe file (`mistel-content-patch/1`), returning layer
/// classification and parsed patch metadata.
pub fn validate_content_recipe(path: &str, bytes: &[u8]) -> Result<ContentRecipeValidation, PnkError> {
    validate_content_recipe_with_scope(path, bytes, TargetScope::Any)
}

/// Parses one `content/*.toml` recipe file (`mistel-content-patch/1`).
pub fn parse_content_recipe(path: &str, bytes: &[u8]) -> Result<ContentRecipeFile, PnkError> {
    validate_content_recipe(path, bytes).map(|v| v.recipe)
}

/// Returns every distinct [`ContentLayer`] declared by a `content/*.toml` recipe file.
pub fn recipe_layers(path: &str, bytes: &[u8]) -> Result<Vec<ContentLayer>, PnkError> {
    validate_content_recipe(path, bytes).map(|v| v.layers)
}
