//! Integration tests for `mistel` subcommands and piped stdio MCP JSON-RPC 2.0 round-trips.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use mistel_core::content_patch::{
    compress_yaz0, BymlFile, BymlValue, Endian, MsbtFile, SarcArchive,
};
use mistel_core::kit_verify::compute_module_sha256;
use mncf::zip::write_stored;
use serde_json::{json, Value};

fn cli_bin() -> &'static str {
    env!("CARGO_BIN_EXE_mistel")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mistel-it-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn disable_host_adb<'a>(cmd: &'a mut Command, root: &Path) -> &'a mut Command {
    // An existing non-executable file stops adb::find at MISTEL_ADB instead of falling
    // through to ANDROID_HOME/PATH on CI runners where a cold adb daemon would inherit
    // Command::output() pipe handles on Windows.
    let stub = root.join("no-adb.txt");
    if !stub.exists() {
        write_file(&stub, b"");
    }
    cmd.env("MISTEL_ADB", stub)
        .env_remove("ANDROID_HOME")
        .env_remove("ANDROID_SDK_ROOT")
}

fn write_file(path: &Path, content: &[u8]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, content).unwrap();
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

fn create_synthetic_dump(root: &Path) -> PathBuf {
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

fn create_synthetic_project(project: &Path, version: &str) {
    let kit_toml = format!(
        "format = \"pnk/1\"\n\
         id = \"peanuts/0100000000abc000\"\n\
         title_id = \"0100000000ABC000\"\n\
         name = \"Example Quest\"\n\
         version = \"{version}\"\n\
         authors = [\"tester\"]\n\
         license = \"MIT\"\n\n\
         [abi]\n\
         core_api = 2\n\
         min_app = \"0.3.0\"\n\
         profile_schema = 8\n\
         shader_chain = 2\n\n\
         [game]\n\
         program_id = \"0100000000ABC000\"\n\
         engine = \"ue4\"\n\
         category = \"action\"\n\
         romfs_marker = \"Example/Content/Paks/Example-Switch.pak\"\n\n\
         [builds.\"1.0.2\"]\n\
         main = \"A1B2C3D4E5F6071899AABBCCDDEEFF00\"\n\
         status = \"verified\"\n\
         shaders = \"base+builds/A1B2C3D4E5F6071899AABBCCDDEEFF00\"\n\
         seeds = \"seeds/index.toml\"\n\n\
         [capabilities]\n\
         runtime_tuning = true\n\
         typed_patches = true\n\
         raw_code_cuts = false\n\
         content_recipes = true\n\
         native_screen_fill = true\n\
         custom_readers = false\n\
         anchors = false\n"
    );
    write_file(&project.join("kit.toml"), kit_toml.as_bytes());
    write_file(
        &project.join("compat.toml"),
        b"format = \"pnk-compat/1\"\n\n\
          [overall]\n\
          status = \"playable\"\n\
          confidence = \"device-verified\"\n\
          tested_versions = [\"1.0.2\"]\n\
          recommended_version = \"1.0.2\"\n\
          summary = \"Runs cleanly in synthetic test.\"\n",
    );
    write_file(
        &project.join("profile/game.tsv"),
        b"title\t0100000000ABC000\nengine\tue4\n",
    );
    write_file(
        &project.join("profile/patches.toml"),
        b"format = \"patch-ops/1\"\n\n\
          [[op]]\n\
          id = \"fps-interval\"\n\
          op = \"fps_interval\"\n\
          site = 0x1040\n\
          expect = \"1F 20 03 D5\"\n\
          mode = \"from_target_fps\"\n",
    );
    write_file(
        &project.join("shaders/base/shader_map.tsv"),
        b"hash\tname\n0123456789abcdef\tbase_vs\n",
    );
    write_file(
        &project.join("shaders/builds/A1B2C3D4E5F6071899AABBCCDDEEFF00/shader_map.tsv"),
        b"hash\tname\nfedcba9876543210\tdelta_ps\n",
    );
    write_file(
        &project.join("seeds/index.toml"),
        b"format = \"pnk-seeds/1\"\n",
    );
    write_file(&project.join("seeds/turnip.seed"), b"seed-v1");
    write_file(
        &project.join("display/screen.toml"),
        b"format = \"pnk-display/1\"\n\n\
          [support]\n\
          min_aspect = 1.0\n\
          max_aspect = 2.4\n\
          modes = [\"native_fill\", \"16:9\"]\n\
          grade = \"full\"\n",
    );
    write_file(
        &project.join("content/online.toml"),
        b"format = \"mistel-content-patch/1\"\n\n\
          [[patch]]\n\
          id = \"online-label\"\n\
          kind = \"msbt\"\n\
          target = \"romfs:UI/Common.msbt\"\n\
          expect_format = \"msbt\"\n",
    );
}

fn create_tampered_pnk() -> Vec<u8> {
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
         min_app = \"0.3.0\"\n\
         profile_schema = 8\n\
         shader_chain = 2\n\
         [game]\n\
         program_id = \"0100000000ABC000\"\n\
         engine = \"ue4\"\n\
         [capabilities]\n\
         runtime_tuning = true\n\
         [modules]\n\
         profile = {{ sha256 = \"{profile_sha}\", impact = \"code\" }}\n"
    );
    write_stored(&[
        ("kit.toml", kit_toml.as_bytes()),
        ("profile/game.tsv", b"tampered"),
    ])
}

fn create_universal_project(project: &Path, version: &str) {
    let mistel_toml = format!(
        "format = \"mistel-project/1\"\n\
         id = \"example/0100000000abc000\"\n\
         title_id = \"0100000000ABC000\"\n\
         name = \"Universal Quest\"\n\
         version = \"{version}\"\n\
         authors = [\"tester\"]\n\
         license = \"MIT\"\n\n\
         [game]\n\
         platform = \"switch\"\n\
         program_id = \"0100000000ABC000\"\n\
         engine = \"ue4\"\n\
         category = \"action\"\n\
         romfs_marker = \"Example/Content/Paks/Example-Switch.pak\"\n\n\
         [builds.\"1.0.2\"]\n\
         main = \"A1B2C3D4E5F6071899AABBCCDDEEFF00\"\n\
         status = \"verified\"\n\
         shaders = \"base+builds/A1B2C3D4E5F6071899AABBCCDDEEFF00\"\n\
         seeds = \"seeds/index.toml\"\n\n\
         [capabilities]\n\
         runtime_tuning = true\n\
         typed_patches = true\n\
         raw_code_cuts = false\n\
         content_recipes = true\n\
         native_screen_fill = true\n\
         custom_readers = false\n\
         anchors = false\n\n\
         [targets.peanuts]\n\
         core_api = 2\n\
         min_app = \"0.3.0\"\n\
         profile_schema = 8\n\
         shader_chain = 2\n\n\
         [targets.mnmf]\n\
         kinds = [\"ui\", \"text\"]\n\
         part_id = \"online-labels\"\n"
    );
    write_file(&project.join("mistel.toml"), mistel_toml.as_bytes());
    write_file(
        &project.join("compat.toml"),
        b"format = \"pnk-compat/1\"\n\n\
          [overall]\n\
          status = \"playable\"\n\
          confidence = \"device-verified\"\n\
          tested_versions = [\"1.0.2\"]\n\
          recommended_version = \"1.0.2\"\n\
          summary = \"Runs cleanly in synthetic test.\"\n",
    );
    write_file(
        &project.join("profile/game.tsv"),
        b"title\t0100000000ABC000\nengine\tue4\n",
    );
    write_file(
        &project.join("profile/patches.toml"),
        b"format = \"patch-ops/1\"\n\n\
          [[op]]\n\
          id = \"fps-interval\"\n\
          op = \"fps_interval\"\n\
          site = 0x1040\n\
          expect = \"1F 20 03 D5\"\n\
          mode = \"from_target_fps\"\n",
    );
    write_file(
        &project.join("shaders/base/shader_map.tsv"),
        b"hash\tname\n0123456789abcdef\tbase_vs\n",
    );
    write_file(
        &project.join("shaders/builds/A1B2C3D4E5F6071899AABBCCDDEEFF00/shader_map.tsv"),
        b"hash\tname\nfedcba9876543210\tdelta_ps\n",
    );
    write_file(
        &project.join("seeds/index.toml"),
        b"format = \"pnk-seeds/1\"\n",
    );
    write_file(&project.join("seeds/turnip.seed"), b"seed-v1");
    write_file(
        &project.join("display/screen.toml"),
        b"format = \"pnk-display/1\"\n\n\
          [support]\n\
          min_aspect = 1.0\n\
          max_aspect = 2.4\n\
          modes = [\"native_fill\", \"16:9\"]\n\
          grade = \"full\"\n",
    );
    write_file(
        &project.join("content/online.toml"),
        b"format = \"mistel-content-patch/1\"\n\n\
          [[patch]]\n\
          id = \"online-label\"\n\
          kind = \"msbt\"\n\
          target = \"romfs:UI/Common.msbt\"\n\
          expect_format = \"msbt\"\n",
    );
}

fn create_tampered_mnmf(src_mnmf: &Path) -> Vec<u8> {
    let raw = std::fs::read(src_mnmf).unwrap();
    let arch = mncf::zip::Archive::open(&raw).unwrap();
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for e in &arch.entries {
        let mut data = arch.read(e, 1024 * 1024).unwrap();
        if e.name == "content/online.toml" {
            data.extend_from_slice(b"\n# tampered\n");
        }
        entries.push((e.name.clone(), data));
    }
    let refs: Vec<(&str, &[u8])> = entries
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    write_stored(&refs)
}

fn create_synthetic_mncf(root: &Path) -> PathBuf {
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

fn create_synthetic_szs_and_recipes(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let msbt = MsbtFile::new_utf16(
        Endian::Little,
        19,
        &[
            ("1000", "Stock Title"),
            ("1042", "Online Play"),
            ("1043", "Wireless Play"),
            ("5000", "Stock Circuit"),
        ],
    )
    .serialize()
    .unwrap();
    let mut racing = BTreeMap::new();
    racing.insert("MaxSpeed".to_string(), BymlValue::Float(100.0));
    racing.insert("Enabled".to_string(), BymlValue::Bool(true));
    let mut items = BTreeMap::new();
    items.insert("Frequency".to_string(), BymlValue::Float(1.0));
    let mut byml_root = BTreeMap::new();
    byml_root.insert("Racing".to_string(), BymlValue::Hash(racing));
    byml_root.insert("Items".to_string(), BymlValue::Hash(items));
    let byml_bytes = BymlFile::new_hash(Endian::Little, 3, byml_root)
        .unwrap()
        .serialize()
        .unwrap();

    let mut sarc = SarcArchive::new(Endian::Little);
    sarc.add_entry("Common.msbt", msbt);
    sarc.add_entry("Params.byml", byml_bytes);
    sarc.add_entry("Untouched.bin", b"SYNTHETIC_BIN_DATA".to_vec());
    let szs = compress_yaz0(&sarc.serialize().unwrap(), 0x2000, 0).unwrap();

    let szs_path = root.join("dump").join("Common.szs");
    write_file(&szs_path, &szs);

    let r1_path = root.join("recipes").join("peanuts_online.toml");
    write_file(
        &r1_path,
        b"format = \"mistel-content-patch/1\"\n\
          layer = \"kit_content\"\n\n\
          [[patch]]\n\
          id = \"peanuts-online-labels\"\n\
          when = \"feature:peanuts_online\"\n\
          kind = \"msbt\"\n\
          target = \"romfs:UI/Message/*/Common.szs!Common.msbt\"\n\
          expect_format = \"msbt\"\n\n\
          [patch.entries]\n\
          \"1042\" = { en = \"Peanuts Online\", de = \"Peanuts Online\" }\n\
          \"1043\" = { en = \"Peanuts Local\", de = \"Peanuts Lokal\" }\n",
    );

    let r2_path = root.join("recipes").join("custom_tracks.toml");
    write_file(
        &r2_path,
        b"format = \"mistel-content-patch/1\"\n\
          layer = \"mod\"\n\n\
          [[patch]]\n\
          id = \"custom-tracks\"\n\
          kind = \"msbt\"\n\
          target = \"Common.szs!Common.msbt\"\n\
          expect_format = \"msbt\"\n\n\
          [patch.entries]\n\
          \"5000\" = \"Sunset Circuit\"\n",
    );

    (szs_path, r1_path, r2_path)
}

#[test]
fn mcp_stdio_roundtrip_and_guardrails() {
    let root = temp_dir("mcp");
    let dump = create_synthetic_dump(&root);
    let (szs_path, r1_path, r2_path) = create_synthetic_szs_and_recipes(&root);
    let szs_before = std::fs::read(&szs_path).unwrap();
    let project_v1 = root.join("project-v1");
    let project_v2 = root.join("project-v2");
    create_synthetic_project(&project_v1, "1.0.0");
    create_synthetic_project(&project_v2, "1.0.1");
    write_file(&project_v2.join("seeds/turnip.seed"), b"seed-v2");

    let exported_v1 = root.join("v1.pnk");
    let exported_v2 = root.join("v2.pnk");
    let tampered_pnk = root.join("tampered.pnk");
    std::fs::write(&tampered_pnk, create_tampered_pnk()).unwrap();

    let mut child_cmd = Command::new(cli_bin());
    child_cmd.arg("mcp");
    disable_host_adb(&mut child_cmd, &root);
    let mut child = child_cmd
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
        assert!(n > 0, "unexpected EOF from mistel mcp");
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
    assert_eq!(init_resp["result"]["serverInfo"]["name"], "mistel");

    // 2. notifications/initialized (must not emit any reply line)
    writeln!(
        stdin,
        "{}",
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })
    )
    .unwrap();
    stdin.flush().unwrap();

    // 3. tools/list (must expose safe tools including kit.verify, kit.export, kit.diff and ZERO signing/key tools)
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
        vec![
            "dump.inspect",
            "lab.targets",
            "lab.push_artifact",
            "lab.pull_seeds",
            "lab.run_smoke",
            "check.file",
            "kit.verify",
            "kit.export",
            "kit.diff",
            "targets.list",
            "project.init",
            "project.export",
            "artifact.verify",
            "display.plan",
            "content.list",
            "content.preview",
            "profile.check_patches",
            "recomp.engines",
            "recomp.connect_engine",
            "recomp.doctor",
            "recomp.build_importer",
            "recomp.probe",
            "recomp.ingest",
            "recomp.survey",
            "recomp.pack",
            "recomp.port_update",
            "recomp.diagnose",
            "recomp.next",
            "lab.pull_logs",
            "project.info",
            "project.validate",
            "project.compat_add_report",
            "profile.show",
            "profile.set",
            "patches.add_op",
            "kit.fps_preview",
            "kit.fps_save",
            "kit.options_preview",
            "kit.options_save",
            "kit.compat_features",
            "display.edit_preview",
            "display.edit_save",
            "display.aspect_patch_preview",
            "display.aspect_patch_save"
        ]
    );
    for name in &names {
        let lower = name.to_ascii_lowercase();
        assert!(
            !lower.contains("sign"),
            "forbidden signing tool exposed: {name}"
        );
        assert!(!lower.contains("key"), "forbidden key tool exposed: {name}");
        assert!(
            !lower.contains("apply"),
            "mutating content.apply must not be exposed over MCP: {name}"
        );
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

    // 5. tools/call kit.export (v1 and v2 unsigned .pnk archives)
    let exp1 = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "kit.export",
                "arguments": {
                    "project_dir": project_v1.to_string_lossy(),
                    "output_path": exported_v1.to_string_lossy()
                }
            }
        }),
    );
    assert_eq!(exp1["result"]["isError"], false);
    assert_eq!(exp1["result"]["structuredContent"]["ok"], true);
    assert_eq!(exp1["result"]["structuredContent"]["signed"], false);
    assert_eq!(exp1["result"]["structuredContent"]["written"], true);

    let exp2 = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "kit.export",
                "arguments": {
                    "project_dir": project_v2.to_string_lossy(),
                    "output_path": exported_v2.to_string_lossy()
                }
            }
        }),
    );
    assert_eq!(exp2["result"]["isError"], false);
    assert_eq!(exp2["result"]["structuredContent"]["ok"], true);

    // 6. tools/call kit.verify (valid with dump + build resolution, plus tampered rejection)
    let kit_ok = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "kit.verify",
                "arguments": {
                    "path": exported_v1.to_string_lossy(),
                    "dump": dump.to_string_lossy()
                }
            }
        }),
    );
    assert_eq!(kit_ok["result"]["isError"], false);
    assert_eq!(kit_ok["result"]["structuredContent"]["ok"], true);
    assert_eq!(
        kit_ok["result"]["structuredContent"]["trustTier"],
        "local_unsigned"
    );
    assert_eq!(
        kit_ok["result"]["structuredContent"]["dumpMatch"]["matchedBuildVersion"],
        "1.0.2"
    );
    assert_eq!(
        kit_ok["result"]["structuredContent"]["buildResolution"]["matchKind"],
        "exact"
    );
    assert_eq!(
        kit_ok["result"]["structuredContent"]["patches"]["typedOpCount"],
        1
    );

    let kit_bad = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "kit.verify",
                "arguments": { "path": tampered_pnk.to_string_lossy() }
            }
        }),
    );
    assert_eq!(kit_bad["result"]["structuredContent"]["ok"], false);

    // 7. tools/call kit.diff (play-only seeds change)
    let diff_resp = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "tools/call",
            "params": {
                "name": "kit.diff",
                "arguments": {
                    "old_path": exported_v1.to_string_lossy(),
                    "new_path": exported_v2.to_string_lossy()
                }
            }
        }),
    );
    assert_eq!(diff_resp["result"]["isError"], false);
    assert_eq!(diff_resp["result"]["structuredContent"]["impact"], "play");
    assert_eq!(
        diff_resp["result"]["structuredContent"]["modifiedModules"],
        json!(["seeds"])
    );

    // 8. tools/call lab.targets
    let lab_resp = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "tools/call",
            "params": {
                "name": "lab.targets",
                "arguments": {}
            }
        }),
    );
    assert_eq!(lab_resp["result"]["isError"], false);
    assert!(lab_resp["result"]["structuredContent"]["targets"].is_array());

    // 9. tools/call display.plan (20:9 with cutout insets and UI panes)
    let screen_toml = root.join("screen.toml");
    write_file(
        &screen_toml,
        b"format = \"pnk-display/1\"\n\n\
          [support]\n\
          min_aspect = 1.0\n\
          max_aspect = 2.4\n\
          modes = [\"native_fill\", \"16:9\", \"20:9\", \"4:3\"]\n\
          grade = \"full\"\n\
          respect_safe_insets = true\n\n\
          [resolution]\n\
          strategy = \"hor_plus_vert_plus\"\n\
          base_handheld = [1280, 720]\n\
          base_docked = [1920, 1080]\n\
          align = 8\n\n\
          [camera]\n\
          wider_fov_mode = \"maintain_y_fov\"\n\
          taller_fov_mode = \"maintain_x_fov\"\n\
          movies = \"aspect_fit\"\n\n\
          [ui]\n\
          mode = \"reanchor\"\n\
          safe_area_margin_pct = 1.5\n",
    );
    let panes_json = root.join("panes.json");
    write_file(
        &panes_json,
        br#"{
          "designWidth": 1920,
          "designHeight": 1080,
          "panes": [
            { "id": "bg", "x": 0, "y": 0, "w": 1920, "h": 1080, "role": "backdrop_cover" },
            { "id": "hp", "x": 40, "y": 30, "w": 420, "h": 64, "role": "auto" },
            { "id": "hp_badge", "x": 20, "y": 34, "w": 48, "h": 48, "role": "linked:hp" }
          ]
        }"#,
    );
    let disp_resp = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "display.plan",
                "arguments": {
                    "screen_toml_path": screen_toml.to_string_lossy(),
                    "aspect": "20:9",
                    "mode": "docked",
                    "insets": { "left": 0.05, "top": 0.0, "right": 0.02, "bottom": 0.02 },
                    "panes_json_path": panes_json.to_string_lossy()
                }
            }
        }),
    );
    assert_eq!(disp_resp["result"]["isError"], false);
    assert_eq!(disp_resp["result"]["structuredContent"]["ok"], true);
    assert_eq!(
        disp_resp["result"]["structuredContent"]["resolution"]["width"],
        2400
    );
    assert_eq!(
        disp_resp["result"]["structuredContent"]["resolution"]["height"],
        1080
    );
    assert_eq!(
        disp_resp["result"]["structuredContent"]["camera"]["fovMode"],
        "maintain_y_fov"
    );
    assert_eq!(
        disp_resp["result"]["structuredContent"]["ui"]["panes"][1]["safeAreaClamped"],
        true
    );

    // 10. tools/call content.list & content.preview (strictly read-only)
    let clist_resp = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "content.list",
                "arguments": {
                    "path": szs_path.to_string_lossy(),
                    "inner": "Common.msbt"
                }
            }
        }),
    );
    assert_eq!(clist_resp["result"]["isError"], false);
    assert_eq!(
        clist_resp["result"]["structuredContent"]["entries"]["1042"],
        "Online Play"
    );
    assert_eq!(
        clist_resp["result"]["structuredContent"]["entries"]["5000"],
        "Stock Circuit"
    );

    let cprev_resp = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "tools/call",
            "params": {
                "name": "content.preview",
                "arguments": {
                    "target": szs_path.to_string_lossy(),
                    "recipes": [r1_path.to_string_lossy(), r2_path.to_string_lossy()],
                    "features": ["peanuts_online"]
                }
            }
        }),
    );
    assert_eq!(cprev_resp["result"]["isError"], false);
    assert_eq!(cprev_resp["result"]["structuredContent"]["ok"], true);
    assert_eq!(cprev_resp["result"]["structuredContent"]["changed"], true);
    assert_eq!(
        cprev_resp["result"]["structuredContent"]["appliedRecipes"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(cprev_resp["result"]["structuredContent"]["conflicts"]
        .as_array()
        .unwrap()
        .is_empty());
    // Original file on disk must remain untouched after content.preview.
    assert_eq!(std::fs::read(&szs_path).unwrap(), szs_before);

    // 11. tools/call targets.list, project.export (peanuts + mnmf from one mistel.toml), and artifact.verify
    let tlist_resp = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 13,
            "method": "tools/call",
            "params": {
                "name": "targets.list",
                "arguments": {}
            }
        }),
    );
    assert_eq!(tlist_resp["result"]["isError"], false);
    let target_ids: Vec<&str> = tlist_resp["result"]["structuredContent"]["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(target_ids, vec!["peanuts", "mnmf", "mncf"]);

    let universal_proj = root.join("universal-proj");
    create_universal_project(&universal_proj, "1.0.0");
    let uni_pnk = root.join("uni.pnk");
    let uni_mnmf = root.join("uni.mnmf");
    let mncf_file = create_synthetic_mncf(&root);

    let exp_uni_pnk = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 14,
            "method": "tools/call",
            "params": {
                "name": "project.export",
                "arguments": {
                    "target": "peanuts",
                    "project_dir": universal_proj.to_string_lossy(),
                    "output_path": uni_pnk.to_string_lossy()
                }
            }
        }),
    );
    assert_eq!(exp_uni_pnk["result"]["isError"], false);
    assert_eq!(exp_uni_pnk["result"]["structuredContent"]["ok"], true);
    assert_eq!(
        exp_uni_pnk["result"]["structuredContent"]["targetId"],
        "peanuts"
    );

    let exp_uni_mnmf = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 15,
            "method": "tools/call",
            "params": {
                "name": "project.export",
                "arguments": {
                    "target": "mnmf",
                    "project_dir": universal_proj.to_string_lossy(),
                    "output_path": uni_mnmf.to_string_lossy()
                }
            }
        }),
    );
    assert_eq!(exp_uni_mnmf["result"]["isError"], false);
    assert_eq!(exp_uni_mnmf["result"]["structuredContent"]["ok"], true);
    assert_eq!(
        exp_uni_mnmf["result"]["structuredContent"]["targetId"],
        "mnmf"
    );

    for (req_id, art_path, expected_kind) in [
        (16, &uni_pnk, "pnk"),
        (17, &uni_mnmf, "mnmf"),
        (18, &mncf_file, "mncf"),
    ] {
        let ver_resp = send_and_recv(
            &mut stdin,
            &mut reader,
            json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "method": "tools/call",
                "params": {
                    "name": "artifact.verify",
                    "arguments": {
                        "path": art_path.to_string_lossy()
                    }
                }
            }),
        );
        assert_eq!(ver_resp["result"]["isError"], false);
        assert_eq!(ver_resp["result"]["structuredContent"]["ok"], true);
        assert_eq!(
            ver_resp["result"]["structuredContent"]["artifactKind"],
            expected_kind
        );
    }

    let tampered_mnmf = root.join("tampered.mnmf");
    std::fs::write(&tampered_mnmf, create_tampered_mnmf(&uni_mnmf)).unwrap();
    for (req_id, bad_path) in [(19, &tampered_pnk), (20, &tampered_mnmf)] {
        let bad_resp = send_and_recv(
            &mut stdin,
            &mut reader,
            json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "method": "tools/call",
                "params": {
                    "name": "artifact.verify",
                    "arguments": {
                        "path": bad_path.to_string_lossy()
                    }
                }
            }),
        );
        assert_eq!(bad_resp["result"]["structuredContent"]["ok"], false);
    }

    // 11b. tools/call project.init -> project.export (peanuts + mnmf) -> artifact.verify
    let mcp_init_dir = root.join("mcp-init-proj");
    let init_proj_resp = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 114,
            "method": "tools/call",
            "params": {
                "name": "project.init",
                "arguments": {
                    "dump_dir": dump.to_string_lossy(),
                    "output_dir": mcp_init_dir.to_string_lossy(),
                    "name": "MCP Scaffolded"
                }
            }
        }),
    );
    assert_eq!(init_proj_resp["result"]["isError"], false);
    assert_eq!(init_proj_resp["result"]["structuredContent"]["ok"], true);
    assert_eq!(
        init_proj_resp["result"]["structuredContent"]["titleId"],
        "0100000000ABC000"
    );

    let mcp_init_pnk = root.join("mcp-init.pnk");
    let mcp_init_mnmf = root.join("mcp-init.mnmf");
    for (req_id, tgt, out_p) in [
        (115, "peanuts", &mcp_init_pnk),
        (116, "mnmf", &mcp_init_mnmf),
    ] {
        let exp_r = send_and_recv(
            &mut stdin,
            &mut reader,
            json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "method": "tools/call",
                "params": {
                    "name": "project.export",
                    "arguments": {
                        "target": tgt,
                        "project_dir": mcp_init_dir.to_string_lossy(),
                        "output_path": out_p.to_string_lossy()
                    }
                }
            }),
        );
        assert_eq!(exp_r["result"]["isError"], false);
        assert_eq!(exp_r["result"]["structuredContent"]["ok"], true);
    }

    // 12. Forbidden signing tool call is rejected cleanly
    let sign_resp = send_and_recv(
        &mut stdin,
        &mut reader,
        json!({
            "jsonrpc": "2.0",
            "id": 21,
            "method": "tools/call",
            "params": {
                "name": "kit.sign",
                "arguments": {}
            }
        }),
    );
    assert!(sign_resp.get("error").is_some());

    // 13. Unconditional refusal of dev.nxnative.android.peanuts over MCP
    for (req_id, tool_name, args) in [
        (
            22,
            "lab.push_artifact",
            json!({
                "target": "dev.nxnative.android.peanuts",
                "artifact": uni_pnk.to_string_lossy()
            }),
        ),
        (
            23,
            "lab.pull_seeds",
            json!({
                "target": "android-adb:SYNTH0001TEST:dev.nxnative.android.peanuts",
                "title_id": "0100000000ABC000",
                "out_dir": root.join("refused-seeds").to_string_lossy()
            }),
        ),
        (
            24,
            "lab.run_smoke",
            json!({
                "target_id": "dev.nxnative.android.peanuts",
                "title_id": "0100000000ABC000",
                "dry_run": true
            }),
        ),
    ] {
        let ref_resp = send_and_recv(
            &mut stdin,
            &mut reader,
            json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "method": "tools/call",
                "params": {
                    "name": tool_name,
                    "arguments": args
                }
            }),
        );
        assert_eq!(ref_resp["result"]["isError"], true);
        assert!(ref_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("release build"));
    }

    // Clean EOF shutdown
    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success(), "mistel mcp exited with {status}");

    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn cli_subcommands_emit_expected_json() {
    let root = temp_dir("subcmds");
    let dump = create_synthetic_dump(&root);
    let project_v1 = root.join("proj-v1");
    let project_v2 = root.join("proj-v2");
    let project_bad = root.join("proj-bad");
    create_synthetic_project(&project_v1, "1.0.0");
    create_synthetic_project(&project_v2, "1.1.0");
    write_file(
        &project_v2.join("shaders/base/shader_map.tsv"),
        b"hash\tname\n0123456789abcdef\tbase_vs_v2\n",
    );
    create_synthetic_project(&project_bad, "1.0.0");
    write_file(&project_bad.join("profile/main.nso"), b"NSO0");

    let pnk_v1 = root.join("v1.pnk");
    let pnk_v2 = root.join("v2.pnk");
    let pnk_dry = root.join("dry.pnk");
    let pnk_bad = root.join("bad.pnk");
    let mncf_path = create_synthetic_mncf(&root);

    // export peanuts --dry-run
    let out = Command::new(cli_bin())
        .args([
            "export",
            "peanuts",
            &project_v1.to_string_lossy(),
            "-o",
            &pnk_dry.to_string_lossy(),
            "--dry-run",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let dry_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(dry_json["ok"], true);
    assert_eq!(dry_json["dryRun"], true);
    assert_eq!(dry_json["written"], false);
    assert!(!pnk_dry.exists());

    // export peanuts v1 & v2
    for (proj, dest) in [(&project_v1, &pnk_v1), (&project_v2, &pnk_v2)] {
        let out = Command::new(cli_bin())
            .args([
                "export",
                "peanuts",
                &proj.to_string_lossy(),
                "-o",
                &dest.to_string_lossy(),
                "--json",
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let exp_json: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(exp_json["ok"], true);
        assert_eq!(exp_json["signed"], false);
    }

    // export peanuts rejects zero-game-data violation (.nso)
    let out = Command::new(cli_bin())
        .args([
            "export",
            "peanuts",
            &project_bad.to_string_lossy(),
            "-o",
            &pnk_bad.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(!pnk_bad.exists());

    // dump inspect
    let out = Command::new(cli_bin())
        .args(["dump", "inspect", &dump.to_string_lossy(), "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let dump_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(dump_json["titleId"], "0100000000ABC000");

    // check .mncf
    let out = Command::new(cli_bin())
        .args(["check", &mncf_path.to_string_lossy(), "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let check_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(check_json["ok"], true);

    // verify-kit with --dump and --trust
    let trust_file = root.join("trusted.toml");
    write_file(&trust_file, b"format = \"mncf-keys/1\"\n");
    let out = Command::new(cli_bin())
        .args([
            "verify-kit",
            &pnk_v1.to_string_lossy(),
            "--dump",
            &dump.to_string_lossy(),
            "--trust",
            &trust_file.to_string_lossy(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let kit_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(kit_json["ok"], true);
    assert_eq!(kit_json["buildResolution"]["version"], "1.0.2");

    // diff-kit
    let out = Command::new(cli_bin())
        .args([
            "diff-kit",
            &pnk_v1.to_string_lossy(),
            &pnk_v2.to_string_lossy(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let diff_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(diff_json["impact"], "shaders");
    assert_eq!(diff_json["modifiedModules"], json!(["shaders"]));

    // lab targets
    let mut lab_cmd = Command::new(cli_bin());
    lab_cmd.args(["lab", "targets", "--json"]);
    disable_host_adb(&mut lab_cmd, &root);
    let out = lab_cmd.output().unwrap();
    assert!(out.status.success());
    let lab_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(lab_json["targets"].is_array());

    // display plan (CLI)
    let screen_toml = project_v1.join("display/screen.toml");
    let panes_json = root.join("cli-panes.json");
    write_file(
        &panes_json,
        br#"[
          { "id": "hud_tl", "x": 32, "y": 24, "w": 320, "h": 64 },
          { "id": "dialog", "x": 660, "y": 390, "w": 600, "h": 300, "role": "center" }
        ]"#,
    );
    let out = Command::new(cli_bin())
        .args([
            "display",
            "plan",
            &screen_toml.to_string_lossy(),
            "--aspect",
            "4:3",
            "--mode",
            "handheld",
            "--insets",
            "0.02,0.02,0.02,0.02",
            "--panes",
            &panes_json.to_string_lossy(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let disp_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(disp_json["ok"], true);
    assert_eq!(disp_json["resolution"]["width"], 1280);
    assert_eq!(disp_json["resolution"]["height"], 960);
    assert_eq!(disp_json["camera"]["fovMode"], "maintain_x_fov");
    assert_eq!(disp_json["camera"]["movie"]["fitKind"], "letterbox");
    assert_eq!(disp_json["ui"]["panes"][0]["anchor"], "top_left");
    assert_eq!(disp_json["ui"]["panes"][1]["anchor"], "center");

    // content list, preview, apply, and in-place refusal
    let (szs_path, r1_path, r2_path) = create_synthetic_szs_and_recipes(&root);
    let szs_orig = std::fs::read(&szs_path).unwrap();

    let out = Command::new(cli_bin())
        .args([
            "content",
            "list",
            &szs_path.to_string_lossy(),
            "--inner",
            "Common.msbt",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let clist: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(clist["entries"]["1000"], "Stock Title");
    assert_eq!(clist["entries"]["1042"], "Online Play");

    let out = Command::new(cli_bin())
        .args([
            "content",
            "preview",
            "--target",
            &szs_path.to_string_lossy(),
            "--recipe",
            &r1_path.to_string_lossy(),
            "--recipe",
            &r2_path.to_string_lossy(),
            "--feature",
            "peanuts_online",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let cprev: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(cprev["ok"], true);
    assert_eq!(cprev["appliedRecipes"].as_array().unwrap().len(), 2);
    assert_eq!(cprev["diffs"].as_array().unwrap().len(), 3);

    // Refuse --input == --output so original dump is never overwritten.
    let out = Command::new(cli_bin())
        .args([
            "content",
            "apply",
            "--input",
            &szs_path.to_string_lossy(),
            "--output",
            &szs_path.to_string_lossy(),
            "--recipe",
            &r1_path.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert_eq!(std::fs::read(&szs_path).unwrap(), szs_orig);

    // Apply to a separate overlay path and inspect merged output.
    let overlay_szs = root.join("overlay").join("Common.szs");
    let out = Command::new(cli_bin())
        .args([
            "content",
            "apply",
            "--input",
            &szs_path.to_string_lossy(),
            "--output",
            &overlay_szs.to_string_lossy(),
            "--recipe",
            &r1_path.to_string_lossy(),
            "--recipe",
            &r2_path.to_string_lossy(),
            "--feature",
            "peanuts_online",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let capply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(capply["written"], true);
    assert_eq!(capply["merge"]["outputSha256"], cprev["outputSha256"]);
    assert_eq!(std::fs::read(&szs_path).unwrap(), szs_orig);

    let out = Command::new(cli_bin())
        .args([
            "content",
            "list",
            &overlay_szs.to_string_lossy(),
            "--inner",
            "Common.msbt",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let merged_list: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(merged_list["entries"]["1000"], "Stock Title");
    assert_eq!(merged_list["entries"]["1042"], "Peanuts Online");
    assert_eq!(merged_list["entries"]["1043"], "Peanuts Local");
    assert_eq!(merged_list["entries"]["5000"], "Sunset Circuit");

    // Universal CLI: targets list, export --target <peanuts|mnmf>, and verify <.pnk|.mnmf|.mncf>
    let out = Command::new(cli_bin())
        .args(["targets", "list", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let targets_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(targets_json["targets"].as_array().unwrap().len(), 3);

    let uni_proj = root.join("cli-universal");
    create_universal_project(&uni_proj, "2.0.0");
    let cli_uni_pnk = root.join("cli-uni.pnk");
    let cli_uni_mnmf = root.join("cli-uni.mnmf");

    let out = Command::new(cli_bin())
        .args([
            "export",
            "--target",
            "peanuts",
            &uni_proj.to_string_lossy(),
            "-o",
            &cli_uni_pnk.to_string_lossy(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let exp_p: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(exp_p["ok"], true);
    assert_eq!(exp_p["targetId"], "peanuts");

    let out = Command::new(cli_bin())
        .args([
            "export",
            "--target",
            "mnmf",
            &uni_proj.to_string_lossy(),
            "-o",
            &cli_uni_mnmf.to_string_lossy(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let exp_m: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(exp_m["ok"], true);
    assert_eq!(exp_m["targetId"], "mnmf");

    for (artifact, expected_kind) in [
        (&cli_uni_pnk, "pnk"),
        (&cli_uni_mnmf, "mnmf"),
        (&mncf_path, "mncf"),
    ] {
        let out = Command::new(cli_bin())
            .args(["verify", &artifact.to_string_lossy(), "--json"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "verify failed for {}: {}",
            artifact.display(),
            String::from_utf8_lossy(&out.stderr)
        );
        let ver: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(ver["ok"], true);
        assert_eq!(ver["artifactKind"], expected_kind);
    }

    // export --target mnmf rejects zero-game-data violation (.keys)
    let uni_bad = root.join("cli-uni-bad");
    create_universal_project(&uni_bad, "1.0.0");
    write_file(&uni_bad.join("content/prod.keys"), b"secret");
    let out = Command::new(cli_bin())
        .args([
            "export",
            "--target",
            "mnmf",
            &uni_bad.to_string_lossy(),
            "-o",
            &root.join("bad.mnmf").to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(!root.join("bad.mnmf").exists());

    // BYML content list, conflict-free multi-recipe preview & apply inside .szs
    let byml_r1 = root.join("byml-r1.toml");
    write_file(
        &byml_r1,
        b"format = \"mistel-content-patch/1\"\n\
          layer = \"kit_content\"\n\n\
          [[patch]]\n\
          id = \"byml-speed\"\n\
          kind = \"byml\"\n\
          target = \"Common.szs!Params.byml\"\n\
          expect_format = \"byml\"\n\n\
          [patch.entries]\n\
          \"Racing/MaxSpeed\" = 125.0\n",
    );
    let byml_r2 = root.join("byml-r2.toml");
    write_file(
        &byml_r2,
        b"format = \"mistel-content-patch/1\"\n\
          layer = \"mod\"\n\n\
          [[patch]]\n\
          id = \"byml-items\"\n\
          kind = \"byml\"\n\
          target = \"Common.szs!Params.byml\"\n\
          expect_format = \"byml\"\n\n\
          [patch.entries]\n\
          \"Items/Frequency\" = 1.5\n",
    );
    let out = Command::new(cli_bin())
        .args([
            "content",
            "list",
            &szs_path.to_string_lossy(),
            "--inner",
            "Params.byml",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let byml_list: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(byml_list["format"], "byml");
    assert_eq!(byml_list["entries"]["Racing/MaxSpeed"], "100");

    let byml_overlay = root.join("overlay").join("CommonByml.szs");
    let out = Command::new(cli_bin())
        .args([
            "content",
            "apply",
            "--input",
            &szs_path.to_string_lossy(),
            "--output",
            &byml_overlay.to_string_lossy(),
            "--recipe",
            &byml_r1.to_string_lossy(),
            "--recipe",
            &byml_r2.to_string_lossy(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let byml_apply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(byml_apply["merge"]["conflicts"]
        .as_array()
        .unwrap()
        .is_empty());

    let out = Command::new(cli_bin())
        .args([
            "content",
            "list",
            &byml_overlay.to_string_lossy(),
            "--inner",
            "Params.byml",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let byml_after: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(byml_after["entries"]["Racing/MaxSpeed"], "125");
    assert_eq!(byml_after["entries"]["Items/Frequency"], "1.5");

    // BLYT layout extraction from .szs!layout.bflyt via `display plan --blyt`
    let build_flyt = || -> Vec<u8> {
        let mut secs: Vec<Vec<u8>> = Vec::new();
        let mut lyt1 = Vec::new();
        lyt1.extend_from_slice(b"lyt1");
        lyt1.extend_from_slice(&20u32.to_le_bytes());
        lyt1.push(1);
        lyt1.extend_from_slice(&[0u8; 3]);
        lyt1.extend_from_slice(&1280.0f32.to_le_bytes());
        lyt1.extend_from_slice(&720.0f32.to_le_bytes());
        secs.push(lyt1);

        let pan_like = |magic: &[u8; 4], name: &str, tx: f32, ty: f32, w: f32, h: f32| -> Vec<u8> {
            let mut b = Vec::with_capacity(0x54);
            b.extend_from_slice(magic);
            b.extend_from_slice(&0x54u32.to_le_bytes());
            b.extend_from_slice(&[1, 0, 255, 0]);
            let mut nb = [0u8; 24];
            nb[..name.len()].copy_from_slice(name.as_bytes());
            b.extend_from_slice(&nb);
            b.extend_from_slice(&[0u8; 8]);
            for f in [tx, ty, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, w, h] {
                b.extend_from_slice(&f.to_le_bytes());
            }
            b
        };
        secs.push(pan_like(b"pic1", "P_Bg", 0.0, 0.0, 1280.0, 720.0));
        secs.push(pan_like(b"pan1", "N_HudTL", -460.0, 300.0, 300.0, 60.0));

        let body: usize = secs.iter().map(Vec::len).sum();
        let mut out = Vec::with_capacity(20 + body);
        out.extend_from_slice(b"FLYT\xFF\xFE");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0x0502_0000u32.to_le_bytes());
        out.extend_from_slice(&((20 + body) as u32).to_le_bytes());
        out.extend_from_slice(&(secs.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        for s in secs {
            out.extend_from_slice(&s);
        }
        out
    };
    let mut hud_sarc = SarcArchive::new(Endian::Little);
    hud_sarc.add_entry("blyt/Hud.bflyt", build_flyt());
    let hud_szs = root.join("Hud.szs");
    write_file(
        &hud_szs,
        &compress_yaz0(&hud_sarc.serialize().unwrap(), 0x2000, 0).unwrap(),
    );
    let blyt_spec = format!("{}!blyt/Hud.bflyt", hud_szs.display());
    let out = Command::new(cli_bin())
        .args([
            "display",
            "plan",
            &screen_toml.to_string_lossy(),
            "--aspect",
            "20:9",
            "--insets",
            "0.05,0,0.02,0.02",
            "--blyt",
            &blyt_spec,
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let blyt_plan: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(blyt_plan["ui"]["panes"][0]["anchor"], "full_bleed_cover");
    assert_eq!(blyt_plan["ui"]["panes"][1]["anchor"], "top_left");
    assert_eq!(blyt_plan["ui"]["panes"][1]["safeAreaClamped"], true);

    // Lab push & pull-seeds via DesktopLocalBackend (MISTEL_DESKTOP_TARGETS) + release refusal
    let desktop_sandbox = root.join("pc-sandbox");
    let desktop_seeds = desktop_sandbox.join("seeds").join("0100000000ABC000");
    std::fs::create_dir_all(&desktop_seeds).unwrap();
    write_file(&desktop_seeds.join("boot.seed"), b"BOOT_SEED_V1");
    let desktop_exe = root.join("pc-test.bin");
    write_file(&desktop_exe, b"exe");
    let desktop_cfg = root.join("desktop-targets.json");
    write_file(
        &desktop_cfg,
        serde_json::to_vec(&json!([{
            "id": "pc-test",
            "label": "PC Test",
            "executable": desktop_exe,
            "saveSandboxDir": desktop_sandbox,
            "testOnly": true
        }]))
        .unwrap()
        .as_slice(),
    );

    let out = Command::new(cli_bin())
        .args([
            "lab",
            "push",
            &cli_uni_pnk.to_string_lossy(),
            "--target",
            "dev.nxnative.android.peanuts",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let out = Command::new(cli_bin())
        .args([
            "lab",
            "pull-seeds",
            "--target",
            "dev.nxnative.android.peanuts",
            "--title",
            "0100000000ABC000",
            "--out",
            &root.join("refused-out").to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());

    let out = Command::new(cli_bin())
        .args([
            "lab",
            "push",
            &cli_uni_pnk.to_string_lossy(),
            "--target",
            "desktop-local:pc-test",
            "--json",
        ])
        .env("MISTEL_DESKTOP_TARGETS", &desktop_cfg)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let push_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(push_json["pushed"], true);
    assert!(desktop_sandbox
        .join("incoming")
        .join("cli-uni.pnk")
        .is_file());

    let pulled_dir = root.join("cli-pulled-seeds");
    let out = Command::new(cli_bin())
        .args([
            "lab",
            "pull-seeds",
            "--target",
            "desktop-local:pc-test",
            "--title",
            "0100000000ABC000",
            "--out",
            &pulled_dir.to_string_lossy(),
            "--json",
        ])
        .env("MISTEL_DESKTOP_TARGETS", &desktop_cfg)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let pull_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(pull_json["pulledCount"], 1);
    assert_eq!(
        std::fs::read(pulled_dir.join("boot.seed")).unwrap(),
        b"BOOT_SEED_V1"
    );

    // mistel init + export to both peanuts and mnmf + refuse overwrite without --force
    let cli_init_proj = root.join("cli-init-proj");
    let out = Command::new(cli_bin())
        .args([
            "init",
            &dump.to_string_lossy(),
            "-o",
            &cli_init_proj.to_string_lossy(),
            "--name",
            "CLI Init Quest",
            "--targets",
            "peanuts,mnmf",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let init_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(init_json["ok"], true);
    assert_eq!(init_json["titleId"], "0100000000ABC000");

    // Refuses overwrite without --force
    let out = Command::new(cli_bin())
        .args([
            "init",
            &dump.to_string_lossy(),
            "-o",
            &cli_init_proj.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());

    // Accepts --force
    let out = Command::new(cli_bin())
        .args([
            "init",
            &dump.to_string_lossy(),
            "-o",
            &cli_init_proj.to_string_lossy(),
            "--force",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());

    // mistel lab smoke --dry-run + release refusal
    let out = Command::new(cli_bin())
        .args([
            "lab",
            "smoke",
            "--target",
            "dev.nxnative.android.peanuts",
            "--title",
            "0100000000ABC000",
            "--dry-run",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());

    let out = Command::new(cli_bin())
        .args([
            "lab",
            "smoke",
            "--target",
            "desktop-local:pc-test",
            "--title",
            "0100000000ABC000",
            "--aspect",
            "16:9,20:9",
            "--seconds",
            "15",
            "--out",
            &root.join("smoke-shots").to_string_lossy(),
            "--dry-run",
            "--json",
        ])
        .env("MISTEL_DESKTOP_TARGETS", &desktop_cfg)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let smoke_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(smoke_json["ok"], true);
    assert_eq!(smoke_json["dryRun"], true);
    assert_eq!(smoke_json["saveIsolated"], true);
    assert_eq!(smoke_json["runs"].as_array().unwrap().len(), 2);

    // mistel recomp build-importer --dry-run & recomp port-update --dry-run
    let fake_repo = root.join("fake-peanuts");
    write_file(
        &fake_repo.join("dm/peanuts/import/CMakeLists.txt"),
        b"# synthetic\n",
    );
    write_file(&fake_repo.join("dm/tools/nso.py"), b"# synthetic\n");
    write_file(&fake_repo.join("dm/tools/nso_fnmap.py"), b"# synthetic\n");
    let fake_py = root.join(if cfg!(windows) {
        "python.exe"
    } else {
        "python3"
    });
    write_file(&fake_py, b"");

    let out = Command::new(cli_bin())
        .args([
            "recomp",
            "build-importer",
            "--dry-run",
            "--repo",
            &fake_repo.to_string_lossy(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bld_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(bld_json["ok"], true);
    assert_eq!(bld_json["dryRun"], true);
    assert_eq!(bld_json["plannedCommands"].as_array().unwrap().len(), 2);

    let out = Command::new(cli_bin())
        .args([
            "recomp",
            "port-update",
            "--old",
            &dump.to_string_lossy(),
            "--new",
            &dump.to_string_lossy(),
            "--project",
            &cli_init_proj.to_string_lossy(),
            "--version",
            "1.0.4",
            "--dry-run",
            "--repo",
            &fake_repo.to_string_lossy(),
            "--python",
            &fake_py.to_string_lossy(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let port_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(port_json["ok"], true);
    assert_eq!(port_json["dryRun"], true);
    assert!(port_json["buildTomlSnippet"]
        .as_str()
        .unwrap()
        .contains("[builds.\"1.0.4\"]"));

    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn mcp_lab_run_smoke_dry_run_over_stdio() {
    let root = temp_dir("mcp-smoke");
    let sandbox = root.join("pc-sandbox");
    std::fs::create_dir_all(&sandbox).unwrap();
    let exe = root.join("pc-test.bin");
    write_file(&exe, b"exe");
    let desktop_cfg = root.join("desktop-targets.json");
    write_file(
        &desktop_cfg,
        serde_json::to_vec(&json!([{
            "id": "pc-test",
            "label": "PC Test",
            "executable": exe,
            "saveSandboxDir": sandbox,
            "testOnly": true
        }]))
        .unwrap()
        .as_slice(),
    );

    let mut child_cmd = Command::new(cli_bin());
    child_cmd.arg("mcp");
    disable_host_adb(&mut child_cmd, &root);
    let mut child = child_cmd
        .env("MISTEL_DESKTOP_TARGETS", &desktop_cfg)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());

    let req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "lab.run_smoke",
            "arguments": {
                "target_id": "desktop-local:pc-test",
                "title_id": "0100000000ABC000",
                "aspects": ["16:9", "20:9"],
                "seconds": 10,
                "dry_run": true
            }
        }
    });
    writeln!(stdin, "{}", serde_json::to_string(&req).unwrap()).unwrap();
    stdin.flush().unwrap();
    let mut line = String::new();
    let n = reader.read_line(&mut line).unwrap();
    assert!(n > 0);
    let resp: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(resp["result"]["isError"], false);
    assert_eq!(resp["result"]["structuredContent"]["ok"], true);
    assert_eq!(resp["result"]["structuredContent"]["dryRun"], true);
    assert_eq!(resp["result"]["structuredContent"]["saveIsolated"], true);
    assert_eq!(
        resp["result"]["structuredContent"]["runs"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // lab.pull_logs over MCP refuses release build & pulls sandbox log
    let bad_logs_req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": "lab.pull_logs",
            "arguments": {
                "target_id": "dev.nxnative.android.peanuts",
                "out_dir": root.join("refused-logs").to_string_lossy()
            }
        }
    });
    writeln!(stdin, "{}", serde_json::to_string(&bad_logs_req).unwrap()).unwrap();
    stdin.flush().unwrap();
    line.clear();
    assert!(reader.read_line(&mut line).unwrap() > 0);
    let bad_logs: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(bad_logs["result"]["isError"], true);

    let desk_logs = sandbox.join("logs");
    std::fs::create_dir_all(&desk_logs).unwrap();
    write_file(&desk_logs.join("run.log"), b"[stage] ok\n");
    let pulled_logs_dir = root.join("pulled-logs");
    let ok_logs_req = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": {
            "name": "lab.pull_logs",
            "arguments": {
                "target_id": "desktop-local:pc-test",
                "out_dir": pulled_logs_dir.to_string_lossy()
            }
        }
    });
    writeln!(stdin, "{}", serde_json::to_string(&ok_logs_req).unwrap()).unwrap();
    stdin.flush().unwrap();
    line.clear();
    assert!(reader.read_line(&mut line).unwrap() > 0);
    let ok_logs: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(ok_logs["result"]["isError"], false);
    assert_eq!(ok_logs["result"]["structuredContent"]["ok"], true);
    assert!(pulled_logs_dir.join("run.log").is_file());

    // project.init (blank) + project.info + profile.set + patches.add_op over MCP
    let mcp_proj = root.join("mcp-blank-proj");
    for (id, tool, arguments) in [
        (
            4,
            "project.init",
            json!({ "blank": true, "output_dir": mcp_proj.to_string_lossy(), "title_id": "0100000000ABC000", "name": "MCP Proj" }),
        ),
        (
            5,
            "project.info",
            json!({ "project_dir": mcp_proj.to_string_lossy() }),
        ),
        (
            6,
            "profile.set",
            json!({ "project_dir": mcp_proj.to_string_lossy(), "key": "memory.mem_mode", "value": "large_pool" }),
        ),
        (
            7,
            "patches.add_op",
            json!({ "project_dir": mcp_proj.to_string_lossy(), "name": "nop", "offset": "0x1000", "expect": "1F 20 03 D5", "bytes": "1F2003D5" }),
        ),
        (
            8,
            "project.validate",
            json!({ "project_dir": mcp_proj.to_string_lossy() }),
        ),
        (
            9,
            "kit.fps_save",
            json!({
                "project_dir": mcp_proj.to_string_lossy(),
                "config": {
                    "fpsLimit": 60,
                    "fpsLimitMax": 120,
                    "fpsLimitMin": 30,
                    "fpsTarget": 60,
                    "fpsModes": [30, 60, 120],
                    "presentInterval": "display",
                    "fpsLimitPresent": true,
                    "fpsHold": true,
                    "fpsDecouple": "delta",
                    "fpsOwnedDefault": false,
                    "fpsStepElapsed": true,
                    "audioClock": "wall",
                    "audioFeederRing": true,
                    "fpslockerPlan": [],
                    "patchDraft": null
                }
            }),
        ),
        (
            10,
            "kit.options_save",
            json!({
                "project_dir": mcp_proj.to_string_lossy(),
                "config": {
                    "options": [{
                        "id": "sharp_ui",
                        "label": "Sharp UI",
                        "description": "Enable sharp UI scaling",
                        "default": true,
                        "scope": "live",
                        "implies": null,
                        "needs": null,
                        "group": "visuals",
                        "bindPatchSet": null
                    }],
                    "driverRules": [],
                    "displayPolicies": {}
                }
            }),
        ),
        (
            11,
            "kit.compat_features",
            json!({ "project_dir": mcp_proj.to_string_lossy() }),
        ),
    ] {
        let req = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": tool, "arguments": arguments }
        });
        writeln!(stdin, "{}", serde_json::to_string(&req).unwrap()).unwrap();
        stdin.flush().unwrap();
        line.clear();
        assert!(reader.read_line(&mut line).unwrap() > 0);
        let resp: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(
            resp["result"]["isError"], false,
            "tool {tool} failed: {resp}"
        );
    }

    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn cli_recomp_engines_and_connect_dry_run_work() {
    let root = temp_dir("recomp-engines");
    let cfg_dir = root.join("cfg");
    let eng_dir = root.join("engines");

    let list_out = Command::new(cli_bin())
        .args(["recomp", "engines", "--json"])
        .env("MISTEL_CONFIG_DIR", &cfg_dir)
        .env("MISTEL_ENGINES_DIR", &eng_dir)
        .output()
        .unwrap();
    assert!(
        list_out.status.success(),
        "{}",
        String::from_utf8_lossy(&list_out.stderr)
    );
    let listed: Value = serde_json::from_slice(&list_out.stdout).unwrap();
    let arr = listed.as_array().unwrap();
    assert!(arr.iter().any(|e| e["id"] == "peanuts"));
    assert!(arr
        .iter()
        .any(|e| e["id"] == "pc-native" && e["status"] == "planned"));

    let dry_out = Command::new(cli_bin())
        .args(["recomp", "connect-engine", "peanuts", "--dry-run", "--json"])
        .env("MISTEL_CONFIG_DIR", &cfg_dir)
        .env("MISTEL_ENGINES_DIR", &eng_dir)
        .output()
        .unwrap();
    assert!(
        dry_out.status.success(),
        "{}",
        String::from_utf8_lossy(&dry_out.stderr)
    );
    let dry_rep: Value = serde_json::from_slice(&dry_out.stdout).unwrap();
    assert_eq!(dry_rep["ok"], true);
    assert_eq!(dry_rep["dryRun"], true);
    assert_eq!(dry_rep["engineId"], "peanuts");
    assert_eq!(dry_rep["action"], "cloned_repo");

    std::fs::remove_dir_all(&root).unwrap();
}
