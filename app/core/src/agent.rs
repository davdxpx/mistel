//! Unified JSON tool registry and dispatcher shared by `mistel-cli` and the local MCP server.
//!
//! Security guardrails enforced unconditionally:
//! - Safe local inspection, verification, diffing, display planning, content preview, and unsigned project/kit export tools only
//!   (`dump.inspect`, `lab.targets`, `check.file`, `kit.verify`, `kit.export`, `kit.diff`,
//!   `targets.list`, `project.export`, `artifact.verify`, `display.plan`, `content.list`, `content.preview`).
//! - No signing tools, no private-key or OS keychain access, no dump mutation, and no release-package push.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::check;
use crate::content_patch::{self, MergeOptions};
use crate::display_plan::{self, OperationMode, SafeInsets};
use crate::dump;
use crate::kit_export::{self, ExportOptions};
use crate::kit_verify;
use crate::lab::LabRegistry;
use crate::targets::TargetRegistry;

/// Tool descriptor compatible with both CLI schema inspection and MCP `tools/list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// Result of running `check.file`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckFileReport {
    pub ok: bool,
    pub path: String,
    pub lines: Vec<String>,
}

/// Errors produced when dispatching a tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolError {
    Forbidden(String),
    UnknownTool(String),
    InvalidArguments(String),
    Execution(String),
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ToolError::Forbidden(m)
            | ToolError::UnknownTool(m)
            | ToolError::InvalidArguments(m)
            | ToolError::Execution(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for ToolError {}

/// Execution context for tool calls, injectable for deterministic testing.
pub struct AgentContext {
    pub lab: LabRegistry,
    pub targets: TargetRegistry,
}

impl Default for AgentContext {
    fn default() -> Self {
        Self { lab: LabRegistry::with_defaults(), targets: TargetRegistry::with_defaults() }
    }
}

impl AgentContext {
    pub fn with_lab(lab: LabRegistry) -> Self {
        Self { lab, targets: TargetRegistry::with_defaults() }
    }
}

/// Guardrail predicate: refuses any tool name associated with signing, private keys, or keystore access.
pub fn is_forbidden_tool_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    const FORBIDDEN_SUBSTRINGS: [&str; 6] = ["sign", "keygen", "keystore", "private_key", "secret", "release_push"];
    FORBIDDEN_SUBSTRINGS.iter().any(|bad| lower.contains(bad))
}

/// Returns the registered safe tool definitions for CLI and MCP `tools/list`.
pub fn list_tools() -> Vec<ToolDefinition> {
    let tools = vec![
        ToolDefinition {
            name: "dump.inspect".to_string(),
            description: "Inspect a local Switch dump folder (Title ID, exefs NSO0 Build IDs, romfs summary) in read-only mode.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "dir": {
                        "type": "string",
                        "description": "Path to the local Switch dump directory."
                    }
                },
                "required": ["dir"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "lab.targets".to_string(),
            description: "List available test targets across Android ADB (allowlisted test/dev packages only) and configured Desktop Local sandboxes.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "check.file".to_string(),
            description: "Check an .mncf cheat file against the mncf/1 specification.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Path to the .mncf file to validate."
                    }
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "kit.verify".to_string(),
            description: "Audit a .pnk archive using the pnk/1 verifier (container layout, manifest schema, capabilities, patch-ops/1, compat.toml, module SHA-256 digests, 3-tier trust, and optional dump build resolution).".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Path to the .pnk archive file."
                    },
                    "dump": {
                        "type": "string",
                        "description": "Optional path to a local Switch dump directory to verify build compatibility and shader resolution against."
                    },
                    "trust": {
                        "type": "string",
                        "description": "Optional path to an mncf-keys/1 trust list file (such as trusted.toml) or .pub key file."
                    }
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "kit.export".to_string(),
            description: "Export a Mistel kit project folder into an unsigned, spec-verified Peanuts .pnk archive with computed canonical module SHA-256 digests.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": {
                        "type": "string",
                        "description": "Path to the Mistel kit project directory containing kit.toml and module folders."
                    },
                    "output_path": {
                        "type": "string",
                        "description": "Destination file path for the unsigned .pnk archive."
                    },
                    "dry_run": {
                        "type": "boolean",
                        "description": "When true, build and verify the .pnk archive in memory without writing to disk."
                    }
                },
                "required": ["project_dir", "output_path"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "kit.diff".to_string(),
            description: "Compute the granular update impact (none, meta, play, content, shaders, code) and module delta between two .pnk archives.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "old_path": {
                        "type": "string",
                        "description": "Path to the installed/older .pnk archive."
                    },
                    "new_path": {
                        "type": "string",
                        "description": "Path to the candidate/newer .pnk archive."
                    }
                },
                "required": ["old_path", "new_path"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "targets.list".to_string(),
            description: "List registered Mistel target adapters (peanuts, mnmf, mncf) with export and verification capabilities.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "project.export".to_string(),
            description: "Export a universal Mistel project folder (mistel.toml or legacy kit.toml) to an unsigned, spec-verified target artifact (peanuts .pnk or mnmf .mnmf).".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "description": "Target runtime adapter id (for example, \"peanuts\" or \"mnmf\")."
                    },
                    "project_dir": {
                        "type": "string",
                        "description": "Path to the Mistel project directory containing mistel.toml or legacy kit.toml."
                    },
                    "output_path": {
                        "type": "string",
                        "description": "Destination file path for the unsigned exported artifact."
                    },
                    "dry_run": {
                        "type": "boolean",
                        "description": "When true, build and verify the artifact in memory without writing to disk."
                    }
                },
                "required": ["target", "project_dir", "output_path"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "artifact.verify".to_string(),
            description: "Inspect and verify a .pnk, .mnmf, or .mncf artifact using the TargetRegistry.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Path to the .pnk, .mnmf, or .mncf artifact file."
                    },
                    "dump": {
                        "type": "string",
                        "description": "Optional path to a local Switch dump directory."
                    },
                    "trust": {
                        "type": "string",
                        "description": "Optional path to an mncf-keys/1 trust list file or .pub key file."
                    }
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "display.plan".to_string(),
            description: "Plan runtime-parameterized Native Screen Fill resolution, camera FOV, movie fit rectangle, and optional UI pane re-anchoring from a pnk-display/1 display/screen.toml.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "screen_toml_path": {
                        "type": "string",
                        "description": "Path to a pnk-display/1 display/screen.toml file."
                    },
                    "aspect": {
                        "type": "string",
                        "description": "Target display aspect ratio such as \"20:9\", \"16:10\", \"19.5:9\", \"4:3\", \"1:1\", or decimal \"2.222\"."
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["handheld", "docked"],
                        "description": "Optional Switch operation mode selecting the base reference resolution (default: \"handheld\")."
                    },
                    "insets": {
                        "description": "Optional Android normalized safe insets as \"left,top,right,bottom\" or { left, top, right, bottom } (each in 0.0..=0.25).",
                        "oneOf": [
                            { "type": "string" },
                            {
                                "type": "object",
                                "properties": {
                                    "left": { "type": "number" },
                                    "top": { "type": "number" },
                                    "right": { "type": "number" },
                                    "bottom": { "type": "number" }
                                },
                                "additionalProperties": false
                            }
                        ]
                    },
                    "panes_json_path": {
                        "type": "string",
                        "description": "Optional path to a JSON file describing 16:9 UI design panes to re-anchor."
                    }
                },
                "required": ["screen_toml_path", "aspect"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "content.list".to_string(),
            description: "List entries inside a local .msbt, .sarc/.szs, .json, or .ini file from a user's dump in strictly read-only mode.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Path to the local content file (or <archive>!<inner> path for SARC/SZS archives)."
                    },
                    "inner": {
                        "type": "string",
                        "description": "Optional inner member path inside a .sarc/.szs archive."
                    }
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "content.preview".to_string(),
            description: "Dry-run 1..N mistel-content-patch/1 recipe files against a local original file with optional active feature flags, returning key diffs, conflicts, and output SHA-256 without modifying any file on disk.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "description": "Path to the untouched local original file (read-only)."
                    },
                    "recipes": {
                        "type": "array",
                        "items": { "type": "string" },
                        "minItems": 1,
                        "description": "List of paths to mistel-content-patch/1 TOML recipe files."
                    },
                    "features": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional active feature flag names (for example, peanuts_online)."
                    },
                    "locale": {
                        "type": "string",
                        "description": "Optional preferred locale for localized recipe entries (default: en)."
                    }
                },
                "required": ["target", "recipes"],
                "additionalProperties": false
            }),
        },
    ];
    debug_assert!(tools.iter().all(|t| !is_forbidden_tool_name(&t.name)));
    tools
}

fn required_string<'a>(args: &'a Value, field: &str) -> std::result::Result<&'a str, ToolError> {
    let obj =
        args.as_object().ok_or_else(|| ToolError::InvalidArguments("tool arguments must be a JSON object".into()))?;
    let val = obj
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ToolError::InvalidArguments(format!("missing required non-empty string field {field:?}")))?;
    Ok(val)
}

fn optional_string<'a>(args: &'a Value, field: &str) -> std::result::Result<Option<&'a str>, ToolError> {
    let obj =
        args.as_object().ok_or_else(|| ToolError::InvalidArguments("tool arguments must be a JSON object".into()))?;
    match obj.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed))
            }
        }
        Some(_) => Err(ToolError::InvalidArguments(format!("field {field:?} must be a string"))),
    }
}

fn optional_bool(args: &Value, field: &str, default: bool) -> std::result::Result<bool, ToolError> {
    let obj =
        args.as_object().ok_or_else(|| ToolError::InvalidArguments("tool arguments must be a JSON object".into()))?;
    match obj.get(field) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(ToolError::InvalidArguments(format!("field {field:?} must be a boolean"))),
    }
}

fn optional_insets(args: &Value, field: &str) -> std::result::Result<SafeInsets, ToolError> {
    let obj =
        args.as_object().ok_or_else(|| ToolError::InvalidArguments("tool arguments must be a JSON object".into()))?;
    match obj.get(field) {
        None | Some(Value::Null) => Ok(SafeInsets::default()),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(SafeInsets::default())
            } else {
                SafeInsets::parse_csv(trimmed).map_err(|e| ToolError::InvalidArguments(e.to_string()))
            }
        }
        Some(Value::Object(_)) => {
            let insets: SafeInsets = serde_json::from_value(obj[field].clone())
                .map_err(|e| ToolError::InvalidArguments(format!("invalid {field:?} object: {e}")))?;
            insets.validate().map_err(|e| ToolError::InvalidArguments(e.to_string()))?;
            Ok(insets)
        }
        Some(_) => Err(ToolError::InvalidArguments(format!(
            "field {field:?} must be a \"left,top,right,bottom\" string or an insets object"
        ))),
    }
}

fn required_string_list(args: &Value, field: &str) -> std::result::Result<Vec<String>, ToolError> {
    let obj =
        args.as_object().ok_or_else(|| ToolError::InvalidArguments("tool arguments must be a JSON object".into()))?;
    let arr = obj
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| ToolError::InvalidArguments(format!("missing required string array field {field:?}")))?;
    if arr.is_empty() {
        return Err(ToolError::InvalidArguments(format!("field {field:?} must contain at least one item")));
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let s =
            item.as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
                ToolError::InvalidArguments(format!("field {field:?} must contain non-empty strings"))
            })?;
        out.push(s.to_string());
    }
    Ok(out)
}

fn optional_string_list(args: &Value, field: &str) -> std::result::Result<Vec<String>, ToolError> {
    let obj =
        args.as_object().ok_or_else(|| ToolError::InvalidArguments("tool arguments must be a JSON object".into()))?;
    match obj.get(field) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item.as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
                    ToolError::InvalidArguments(format!("field {field:?} must contain non-empty strings"))
                })?;
                out.push(s.to_string());
            }
            Ok(out)
        }
        Some(_) => Err(ToolError::InvalidArguments(format!("field {field:?} must be an array of strings"))),
    }
}

/// Dispatches a unified JSON tool call.
pub fn call_tool(ctx: &AgentContext, name: &str, args: Value) -> std::result::Result<Value, ToolError> {
    if is_forbidden_tool_name(name) {
        return Err(ToolError::Forbidden(format!(
            "tool {name:?} is disabled by security policy: signing and private key access require human confirmation"
        )));
    }

    match name {
        "dump.inspect" => {
            let dir = required_string(&args, "dir")?;
            let report = dump::inspect_dump(Path::new(dir)).map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "lab.targets" => {
            if !args.is_null() && !args.is_object() {
                return Err(ToolError::InvalidArguments("tool arguments must be a JSON object".into()));
            }
            let report = ctx.lab.discover();
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "check.file" => {
            let path = required_string(&args, "path")?;
            let (ok, lines) =
                check::check(Path::new(path), &[], None).map_err(|e| ToolError::Execution(e.to_string()))?;
            let report = CheckFileReport { ok, path: path.to_string(), lines };
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "kit.verify" => {
            let path = required_string(&args, "path")?;
            let dump = optional_string(&args, "dump")?;
            let trust_path = optional_string(&args, "trust")?;
            let trust = match trust_path {
                Some(p) => Some(
                    kit_verify::load_trust_list_file(Path::new(p)).map_err(|e| ToolError::Execution(e.to_string()))?,
                ),
                None => None,
            };
            let report = kit_verify::verify_kit_file(Path::new(path), dump.map(Path::new), trust.as_ref())
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "kit.export" => {
            let project_dir = required_string(&args, "project_dir")?;
            let output_path = required_string(&args, "output_path")?;
            let dry_run = optional_bool(&args, "dry_run", false)?;
            let report = kit_export::export_peanuts_kit(
                Path::new(project_dir),
                Path::new(output_path),
                ExportOptions { dry_run },
            )
            .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "kit.diff" => {
            let old_path = required_string(&args, "old_path")?;
            let new_path = required_string(&args, "new_path")?;
            let report = kit_verify::diff_kits(Path::new(old_path), Path::new(new_path))
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "targets.list" => {
            if !args.is_null() && !args.is_object() {
                return Err(ToolError::InvalidArguments("tool arguments must be a JSON object".into()));
            }
            let targets = ctx.targets.list_targets();
            Ok(json!({ "targets": targets }))
        }
        "project.export" => {
            let target = required_string(&args, "target")?;
            let project_dir = required_string(&args, "project_dir")?;
            let output_path = required_string(&args, "output_path")?;
            let dry_run = optional_bool(&args, "dry_run", false)?;
            let report = ctx
                .targets
                .export(target, Path::new(project_dir), Path::new(output_path), dry_run)
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "artifact.verify" => {
            let path = required_string(&args, "path")?;
            let dump = optional_string(&args, "dump")?;
            let trust_path = optional_string(&args, "trust")?;
            let trust = match trust_path {
                Some(p) => Some(
                    kit_verify::load_trust_list_file(Path::new(p)).map_err(|e| ToolError::Execution(e.to_string()))?,
                ),
                None => None,
            };
            let report = ctx
                .targets
                .verify_artifact(Path::new(path), dump.map(Path::new), trust.as_ref())
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "display.plan" => {
            let screen_toml_path = required_string(&args, "screen_toml_path")?;
            let aspect = required_string(&args, "aspect")?;
            let mode = match optional_string(&args, "mode")? {
                Some(m) => OperationMode::parse(m).map_err(|e| ToolError::InvalidArguments(e.to_string()))?,
                None => OperationMode::Handheld,
            };
            let insets = optional_insets(&args, "insets")?;
            let panes_json_path = optional_string(&args, "panes_json_path")?;
            let report = display_plan::plan_display_from_files(
                Path::new(screen_toml_path),
                aspect,
                mode,
                insets,
                panes_json_path.map(Path::new),
            )
            .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "content.list" => {
            let path = required_string(&args, "path")?;
            let inner = optional_string(&args, "inner")?;
            let report = content_patch::list_content_file(Path::new(path), inner)
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "content.preview" => {
            let target = required_string(&args, "target")?;
            let recipes: Vec<PathBuf> =
                required_string_list(&args, "recipes")?.into_iter().map(PathBuf::from).collect();
            let features = optional_string_list(&args, "features")?;
            let locale = optional_string(&args, "locale")?.unwrap_or("en").to_string();
            let mut opts = MergeOptions::with_features(features);
            opts.locale = locale;
            let report = content_patch::preview_content_recipes(Path::new(target), &recipes, &opts)
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        _ => Err(ToolError::UnknownTool(format!("unknown tool {name:?}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_excludes_signing_and_key_tools() {
        let tools = list_tools();
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "dump.inspect",
                "lab.targets",
                "check.file",
                "kit.verify",
                "kit.export",
                "kit.diff",
                "targets.list",
                "project.export",
                "artifact.verify",
                "display.plan",
                "content.list",
                "content.preview",
            ]
        );
        for name in &names {
            assert!(!is_forbidden_tool_name(name));
        }

        let ctx = AgentContext::with_lab(LabRegistry::new());
        assert!(matches!(call_tool(&ctx, "kit.sign", json!({})), Err(ToolError::Forbidden(_))));
        assert!(matches!(call_tool(&ctx, "keystore.export", json!({})), Err(ToolError::Forbidden(_))));
        assert!(matches!(call_tool(&ctx, "unknown.tool", json!({})), Err(ToolError::UnknownTool(_))));
    }
}
