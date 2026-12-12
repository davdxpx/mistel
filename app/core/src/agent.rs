//! Unified JSON tool registry and dispatcher shared by `mistel-cli` and the local MCP server.
//!
//! Security guardrails enforced unconditionally:
//! - Read-only and local inspection/verification tools only (`dump.inspect`, `lab.targets`, `check.file`, `kit.verify`).
//! - No signing tools, no private-key or OS keychain access, and no release-package push.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::check;
use crate::dump;
use crate::kit_verify;
use crate::lab::LabRegistry;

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
}

impl Default for AgentContext {
    fn default() -> Self {
        Self { lab: LabRegistry::with_defaults() }
    }
}

impl AgentContext {
    pub fn with_lab(lab: LabRegistry) -> Self {
        Self { lab }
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
            description: "Audit a .pnk archive (container layout, manifest schema, module SHA-256 digests, compatibility metadata, and optional dump match).".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Path to the .pnk archive file."
                    },
                    "dump": {
                        "type": "string",
                        "description": "Optional path to a local Switch dump directory to verify build compatibility against."
                    }
                },
                "required": ["path"],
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
            let report = kit_verify::verify_kit_file(Path::new(path), dump.map(Path::new), None)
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
        assert_eq!(names, vec!["dump.inspect", "lab.targets", "check.file", "kit.verify"]);
        for name in &names {
            assert!(!is_forbidden_tool_name(name));
        }

        let ctx = AgentContext::with_lab(LabRegistry::new());
        assert!(matches!(call_tool(&ctx, "kit.sign", json!({})), Err(ToolError::Forbidden(_))));
        assert!(matches!(call_tool(&ctx, "keystore.export", json!({})), Err(ToolError::Forbidden(_))));
        assert!(matches!(call_tool(&ctx, "unknown.tool", json!({})), Err(ToolError::UnknownTool(_))));
    }
}
