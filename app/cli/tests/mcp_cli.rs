//! Integration tests for `mistel-cli` subcommands and piped stdio MCP JSON-RPC 2.0 round-trips.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use mistel_core::kit_verify::compute_module_sha256;
use mncf::zip::write_stored;
use serde_json::{json, Value};

fn cli_bin() -> &'static str {
    env!("CARGO_BIN_EXE_mistel-cli")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mistel-cli-it-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn synthetic_nso(build_id: &[u8; 32]) -> Vec<u8> {
    let mut buf = vec![0u8; 0x120];
    buf[0..4].copy_from_slice(b"NSO0");
    buf[0x10..0x14].copy_from_slice(&0x100u32.to_le_bytes());
    buf[0x18..0x1C].copy_from_slice(&0x10u32.to_le_bytes());
    buf[0x20..0x24].copy_from_slice(&0x110u32.to_le_bytes());
    buf[0x24..0x28].copy_from_slice(&0x1000u32.to_le_bytes());
    buf[0x28..0x2C].copy_from_slice(&0x10u32.to_le_bytes());
    buf[0x30..0x34].copy_from_slice(&0x120u32.to_le_bytes());
    buf[0x34..0x38].copy_from_slice(&0x2000u32.to_le_bytes());
    buf[0x40..0x60].copy_from_slice(build_id);
    buf
}

fn create_synthetic_dump(root: &std::path::Path) -> PathBuf {
    let dump = root.join("0100000000ABC000");
    let exefs = dump.join("exefs");
    let romfs = dump
        .join("romfs")
        .join("Example")
        .join("Content")
        .join("Paks");
    std::fs::create_dir_all(&exefs).unwrap();
    std::fs::create_dir_all(&romfs).unwrap();

    let mut build_id = [0u8; 32];
    build_id[..16].copy_from_slice(&[
        0xA1, 0xB2, 0xC3, 0xD4, 0xE5, 0xF6, 0x07, 0x18, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF,
        0x00,
    ]);
    std::fs::write(exefs.join("main"), synthetic_nso(&build_id)).unwrap();
    std::fs::write(romfs.join("Example-Switch.pak"), b"synthetic pak").unwrap();
    dump
}

fn create_synthetic_pnk(tamper: bool) -> Vec<u8> {
    let profile_game = b"title\t0100000000ABC000\nengine\tue4\n";
    let profile_sha = compute_module_sha256([("profile/game.tsv", profile_game.as_slice())]);
    let kit_toml = format!(
        "format = \"pnk/1\"\n\
         id = \"peanuts/0100000000abc000\"\n\
         title_id = \"0100000000ABC000\"\n\
         name = \"Example Quest\"\n\
         version = \"1.0.0\"\n\
         [abi]\n\
         core_api = 2\n\
         [game]\n\
         program_id = \"0100000000ABC000\"\n\
         engine = \"ue4\"\n\
         romfs_marker = \"Example/Content/Paks/Example-Switch.pak\"\n\
         [builds.\"1.0.2\"]\n\
         main = \"A1B2C3D4E5F6071899AABBCCDDEEFF00\"\n\
         status = \"verified\"\n\
         [capabilities]\n\
         runtime_tuning = true\n\
         raw_code_cuts = false\n\
         [modules]\n\
         profile = {{ sha256 = \"{profile_sha}\", impact = \"code\" }}\n"
    );
    let actual_game: &[u8] = if tamper { b"tampered" } else { profile_game };
    write_stored(&[
        ("kit.toml", kit_toml.as_bytes()),
        ("profile/game.tsv", actual_game),
    ])
}

fn create_synthetic_mncf(root: &std::path::Path) -> PathBuf {
    let path = root.join("synthetic.mncf");
    let text = "\
format = \"mncf/1\"
name = \"Synthetic Cheats\"

[game]
platform = \"switch\"
id = \"0100000000ABC000\"

[builds.\"1.0.2\"]
modules = { main = \"A1B2C3D4E5F60718\" }

[[cheat]]
id = \"coins\"
name = \"Coins\"

[[cheat.write]]
at = { region = \"heap\", offset = 0x0 }
type = \"u32\"
value = 999
";
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn mcp_stdio_roundtrip_and_guardrails() {
    let root = temp_dir("mcp");
    let dump = create_synthetic_dump(&root);
    let valid_pnk = root.join("valid.pnk");
    let tampered_pnk = root.join("tampered.pnk");
    std::fs::write(&valid_pnk, create_synthetic_pnk(false)).unwrap();
    std::fs::write(&tampered_pnk, create_synthetic_pnk(true)).unwrap();

    let mut child = Command::new(cli_bin())
        .arg("mcp")
        .env("MISTEL_ADB", root.join("missing-adb"))
        .env_remove("MISTEL_DESKTOP_TARGETS")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());

    fn send_and_recv(stdin: &mut impl Write, reader: &mut impl BufRead, msg: Value) -> Value {
        let line = serde_json::to_string(&msg).unwrap();
        writeln!(stdin, "{line}").unwrap();
        stdin.flush().unwrap();
        let mut resp = String::new();
        let n = reader.read_line(&mut resp).unwrap();
        assert!(n > 0, "unexpected EOF from mistel-cli mcp");
        serde_json::from_str(&resp).unwrap()
    }

    // 1. initialize
    let init_resp = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "test-client", "version": "0.1" }
            }
        }),
    );
    assert_eq!(init_resp["id"], 1);
    assert_eq!(init_resp["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(init_resp["result"]["serverInfo"]["name"], "mistel-cli");

    // 2. notifications/initialized (must not emit any reply line)
    writeln!(
        stdin,
        "{}",
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })
    )
    .unwrap();
    stdin.flush().unwrap();

    // 3. tools/list (must expose safe tools and ZERO signing/key tools)
    let list_resp = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list",
            "params": {}
        }),
    );
    assert_eq!(list_resp["id"], 2);
    let tools = list_resp["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        vec!["dump.inspect", "lab.targets", "check.file", "kit.verify"]
    );
    for name in &names {
        let lower = name.to_ascii_lowercase();
        assert!(
            !lower.contains("sign"),
            "forbidden signing tool exposed: {name}"
        );
        assert!(!lower.contains("key"), "forbidden key tool exposed: {name}");
    }

    // 4. tools/call dump.inspect
    let dump_resp = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "dump.inspect",
                "arguments": { "dir": dump.to_string_lossy() }
            }
        }),
    );
    assert_eq!(dump_resp["result"]["isError"], false);
    assert_eq!(
        dump_resp["result"]["structuredContent"]["titleId"],
        "0100000000ABC000"
    );
    assert_eq!(
        dump_resp["result"]["structuredContent"]["mainBuildId16"],
        "A1B2C3D4E5F6071899AABBCCDDEEFF00"
    );

    // 5. tools/call kit.verify (valid with dump + tampered)
    let kit_ok = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "kit.verify",
                "arguments": {
                    "path": valid_pnk.to_string_lossy(),
                    "dump": dump.to_string_lossy()
                }
            }
        }),
    );
    assert_eq!(kit_ok["result"]["isError"], false);
    assert_eq!(kit_ok["result"]["structuredContent"]["ok"], true);
    assert_eq!(
        kit_ok["result"]["structuredContent"]["dumpMatch"]["matchedBuildVersion"],
        "1.0.2"
    );
    assert_eq!(
        kit_ok["result"]["structuredContent"]["dumpMatch"]["romfsMarkerFound"],
        true
    );

    let kit_bad = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "kit.verify",
                "arguments": { "path": tampered_pnk.to_string_lossy() }
            }
        }),
    );
    assert_eq!(kit_bad["result"]["structuredContent"]["ok"], false);

    // 6. tools/call lab.targets
    let lab_resp = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "lab.targets",
                "arguments": {}
            }
        }),
    );
    assert_eq!(lab_resp["result"]["isError"], false);
    assert!(lab_resp["result"]["structuredContent"]["targets"].is_array());

    // 7. Forbidden signing tool call is rejected cleanly
    let sign_resp = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "kit.sign",
                "arguments": {}
            }
        }),
    );
    assert!(sign_resp.get("error").is_some());

    // Clean EOF shutdown
    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success(), "mistel-cli mcp exited with {status}");

    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn cli_subcommands_emit_expected_json() {
    let root = temp_dir("subcmds");
    let dump = create_synthetic_dump(&root);
    let pnk = root.join("valid.pnk");
    std::fs::write(&pnk, create_synthetic_pnk(false)).unwrap();
    let mncf_path = create_synthetic_mncf(&root);

    let out = Command::new(cli_bin())
        .args(["dump", "inspect", &dump.to_string_lossy(), "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let dump_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(dump_json["titleId"], "0100000000ABC000");

    let out = Command::new(cli_bin())
        .args(["check", &mncf_path.to_string_lossy(), "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let check_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(check_json["ok"], true);

    let out = Command::new(cli_bin())
        .args([
            "verify-kit",
            &pnk.to_string_lossy(),
            "--dump",
            &dump.to_string_lossy(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let kit_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(kit_json["ok"], true);

    let out = Command::new(cli_bin())
        .args(["lab", "targets", "--json"])
        .env("MISTEL_ADB", root.join("missing-adb"))
        .output()
        .unwrap();
    assert!(out.status.success());
    let lab_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(lab_json["targets"].is_array());

    std::fs::remove_dir_all(&root).unwrap();
}
