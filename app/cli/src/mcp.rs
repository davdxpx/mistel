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

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use mistel_core::agent::AgentContext;
    use mistel_core::lab::{AndroidAdbBackend, CommandOutput, CommandRunner, LabRegistry};
    use mncf::signature::sha256_hex;
    use serde_json::{json, Value};

    use super::serve_stdio;

    type RecordedCalls = Mutex<Vec<(Vec<String>, Option<Vec<u8>>)>>;

    struct FakeMcpRunner {
        art_sha: String,
        seed_sha: String,
        seed_bytes: Vec<u8>,
        calls: RecordedCalls,
    }

    impl CommandRunner for FakeMcpRunner {
        fn run(
            &self,
            _program: &Path,
            args: &[&str],
            stdin: Option<&[u8]>,
            _timeout: Duration,
        ) -> std::result::Result<CommandOutput, String> {
            self.calls.lock().unwrap().push((
                args.iter().map(|s| (*s).to_string()).collect(),
                stdin.map(|b| b.to_vec()),
            ));
            let joined = args.join(" ");
            if joined.contains("devices -l") {
                return Ok(CommandOutput {
                    ok: true,
                    stdout: b"List of devices attached\nSYNTH0001TEST device model:Test\n".to_vec(),
                    stderr: String::new(),
                });
            }
            if joined.contains("getprop") {
                return Ok(CommandOutput {
                    ok: true,
                    stdout: b"pkg=dev.nxnative.android.peanuts\npkgFlags=[ HAS_CODE ]\n\
                              pkg=dev.nxnative.android.test.peanuts\npkgFlags=[ DEBUGGABLE ]\n"
                        .to_vec(),
                    stderr: String::new(),
                });
            }
            if joined.contains("exec-in") {
                return Ok(CommandOutput {
                    ok: true,
                    stdout: Vec::new(),
                    stderr: String::new(),
                });
            }
            if joined.contains("sha256sum /data/local/tmp/mistel-stage-") {
                return Ok(CommandOutput {
                    ok: true,
                    stdout: format!("{}  stage\n", self.art_sha).into_bytes(),
                    stderr: String::new(),
                });
            }
            if joined.contains("files/incoming/mcp.mncf") {
                return Ok(CommandOutput {
                    ok: true,
                    stdout: b"@@written\n".to_vec(),
                    stderr: String::new(),
                });
            }
            if joined.contains("rm -f /data/local/tmp/mistel-stage-") {
                return Ok(CommandOutput {
                    ok: true,
                    stdout: Vec::new(),
                    stderr: String::new(),
                });
            }
            if joined.contains("ls -1") {
                return Ok(CommandOutput {
                    ok: true,
                    stdout: format!("{}  files/seeds/0100000000ABC000/pre.seed\n", self.seed_sha)
                        .into_bytes(),
                    stderr: String::new(),
                });
            }
            if joined.contains("cat files/seeds/0100000000ABC000/pre.seed") {
                return Ok(CommandOutput {
                    ok: true,
                    stdout: self.seed_bytes.clone(),
                    stderr: String::new(),
                });
            }
            Err(format!("unexpected adb call: {joined}"))
        }
    }

    #[test]
    fn piped_mcp_lab_push_and_pull_with_fake_runner() {
        let dir = std::env::temp_dir().join(format!("mistel-mcp-fake-lab-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mncf_path = dir.join("mcp.mncf");
        let mncf_bytes = b"format = \"mncf/1\"\nname = \"MCP Lab\"\n[game]\nplatform = \"switch\"\nid = \"0100000000ABC000\"\n[[cheat]]\nid = \"c\"\nname = \"C\"\n[[cheat.write]]\nat = { region = \"heap\", offset = 0x0 }\ntype = \"u32\"\nvalue = 1\n";
        std::fs::write(&mncf_path, mncf_bytes).unwrap();
        let art_sha = sha256_hex(mncf_bytes);

        let seed_bytes = b"MCP_SEED_V1".to_vec();
        let seed_sha = sha256_hex(&seed_bytes);
        let runner = Arc::new(FakeMcpRunner {
            art_sha: art_sha.clone(),
            seed_sha,
            seed_bytes: seed_bytes.clone(),
            calls: Mutex::new(Vec::new()),
        });

        let mut reg = LabRegistry::new();
        reg.register(Box::new(AndroidAdbBackend::with_runner(
            Some(PathBuf::from("adb")),
            Arc::clone(&runner) as Arc<dyn CommandRunner>,
        )));
        let ctx = AgentContext::with_lab(reg);
        let out_seeds = dir.join("seeds-out");

        let requests = [
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": "lab.push_artifact",
                    "arguments": {
                        "target": "android-adb:SYNTH0001TEST:dev.nxnative.android.peanuts",
                        "artifact": mncf_path.to_string_lossy()
                    }
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "lab.push_artifact",
                    "arguments": {
                        "target": "android-adb:SYNTH0001TEST:dev.nxnative.android.test.peanuts",
                        "artifact": mncf_path.to_string_lossy()
                    }
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "lab.pull_seeds",
                    "arguments": {
                        "target": "android-adb:SYNTH0001TEST:dev.nxnative.android.test.peanuts",
                        "title_id": "0100000000ABC000",
                        "out_dir": out_seeds.to_string_lossy()
                    }
                }
            }),
        ];
        let input = requests
            .iter()
            .map(|v| serde_json::to_string(v).unwrap())
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let mut output = Vec::new();
        serve_stdio(&ctx, Cursor::new(input.into_bytes()), &mut output).unwrap();

        let lines: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0]["result"]["isError"], true);
        assert!(lines[0]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("release build"));

        assert_eq!(lines[1]["result"]["isError"], false);
        assert_eq!(lines[1]["result"]["structuredContent"]["pushed"], true);
        assert_eq!(lines[1]["result"]["structuredContent"]["sha256"], art_sha);

        assert_eq!(lines[2]["result"]["isError"], false);
        assert_eq!(lines[2]["result"]["structuredContent"]["pulledCount"], 1);
        assert_eq!(
            std::fs::read(out_seeds.join("pre.seed")).unwrap(),
            seed_bytes
        );

        let calls = runner.calls.lock().unwrap();
        assert!(calls.iter().any(|(a, b)| a.iter().any(|s| s == "exec-in")
            && b.as_deref() == Some(mncf_bytes.as_slice())));

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
