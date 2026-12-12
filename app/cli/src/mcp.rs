//! Stdio JSON-RPC 2.0 Model Context Protocol (MCP) server backed by `mistel_core::agent`.

use std::io::{BufRead, Write};

use mistel_core::agent::{call_tool, list_tools, AgentContext, ToolError};
use serde_json::{json, Value};

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

const SUPPORTED_PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
const DEFAULT_PROTOCOL: &str = "2024-11-05";

fn error_response(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into()
        }
    })
}

fn result_response(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn negotiate_protocol(params: Option<&Value>) -> &'static str {
    let requested = params
        .and_then(|p| p.get("protocolVersion"))
        .and_then(Value::as_str);
    if let Some(req) = requested {
        if let Some(&matched) = SUPPORTED_PROTOCOLS.iter().find(|&&v| v == req) {
            return matched;
        }
    }
    DEFAULT_PROTOCOL
}

/// Processes a single JSON-RPC 2.0 line. Returns `None` for notifications that expect no reply.
pub fn handle_line(ctx: &AgentContext, line: &str) -> Option<Value> {
    let raw: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => {
            return Some(error_response(
                Value::Null,
                PARSE_ERROR,
                format!("parse error: {e}"),
            ))
        }
    };

    let Some(obj) = raw.as_object() else {
        return Some(error_response(
            Value::Null,
            INVALID_REQUEST,
            "request must be a JSON object",
        ));
    };

    let id = obj.get("id").cloned();
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return id
            .map(|id_val| error_response(id_val, INVALID_REQUEST, "jsonrpc must be \"2.0\""))
            .or_else(|| {
                Some(error_response(
                    Value::Null,
                    INVALID_REQUEST,
                    "jsonrpc must be \"2.0\"",
                ))
            });
    }

    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        let reply_id = id.unwrap_or(Value::Null);
        return Some(error_response(
            reply_id,
            INVALID_REQUEST,
            "missing string method",
        ));
    };

    let params = obj.get("params");

    // Notifications (no `id` field) must not receive a JSON-RPC response.
    let req_id = id?;

    let resp = match method {
        "initialize" => {
            let protocol = negotiate_protocol(params);
            result_response(
                req_id,
                json!({
                    "protocolVersion": protocol,
                    "capabilities": {
                        "tools": {
                            "listChanged": false
                        }
                    },
                    "serverInfo": {
                        "name": "mistel-cli",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            )
        }
        "ping" => result_response(req_id, json!({})),
        "tools/list" => {
            let tools = list_tools();
            result_response(req_id, json!({ "tools": tools }))
        }
        "tools/call" => {
            let Some(params_obj) = params.and_then(Value::as_object) else {
                return Some(error_response(
                    req_id,
                    INVALID_PARAMS,
                    "tools/call requires an object params",
                ));
            };
            let Some(tool_name) = params_obj.get("name").and_then(Value::as_str) else {
                return Some(error_response(
                    req_id,
                    INVALID_PARAMS,
                    "tools/call requires string params.name",
                ));
            };
            let args = params_obj
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));

            match call_tool(ctx, tool_name, args) {
                Ok(val) => {
                    let text = serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string());
                    result_response(
                        req_id,
                        json!({
                            "content": [{ "type": "text", "text": text }],
                            "structuredContent": val,
                            "isError": false
                        }),
                    )
                }
                Err(ToolError::Execution(msg)) => result_response(
                    req_id,
                    json!({
                        "content": [{ "type": "text", "text": msg }],
                        "isError": true
                    }),
                ),
                Err(
                    ToolError::Forbidden(msg)
                    | ToolError::UnknownTool(msg)
                    | ToolError::InvalidArguments(msg),
                ) => error_response(req_id, INVALID_PARAMS, msg),
            }
        }
        _ => error_response(
            req_id,
            METHOD_NOT_FOUND,
            format!("method not found: {method}"),
        ),
    };

    Some(resp)
}

/// Runs the newline-delimited JSON-RPC 2.0 MCP loop until EOF.
pub fn serve_stdio<R: BufRead, W: Write>(
    ctx: &AgentContext,
    reader: R,
    mut writer: W,
) -> std::io::Result<()> {
    for line in reader.lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(reply) = handle_line(ctx, trimmed) {
            serde_json::to_writer(&mut writer, &reply)?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
    }
    Ok(())
}
