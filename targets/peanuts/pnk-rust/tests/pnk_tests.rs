use std::collections::BTreeMap;

use miniz_oxide::deflate::compress_to_vec;
use mncf::base64;
use mncf::signature::{key_id, public_key};
use mncf::zip::crc32;
use pnk::{
    canonical_module_digest, diff_impact, diff_kits, load, parse_kit_manifest, read_trust_list, sign_kit_toml,
    AspectFormula, BuildMatchKind, BuildStatus, CapabilityGate, ChangeKind, CompatStatus, ShaderPlan,
    ShaderResolutionMode, TrustPolicy, TrustTier, TypedPatchOp, UpdateImpact,
};

fn seed_from_byte(b: u8) -> [u8; 32] {
    [b; 32]
}

/// Builds a synthetic `.pnk` ZIP in memory with configurable compression (`0` = store, `8` = deflate) and flags.
fn build_zip(entries: &[(&str, &[u8], u16, u16)], prefix_padding: &[u8]) -> Vec<u8> {
    let mut out = prefix_padding.to_vec();
    let mut central = Vec::new();
    for &(name, data, method, flags) in entries {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let payload = if method == 8 { compress_to_vec(data, 6) } else { data.to_vec() };
        let utf8_flags = flags | 0x0800;

        let mut local = Vec::new();
        local.extend_from_slice(b"PK\x03\x04");
        local.extend_from_slice(&20u16.to_le_bytes());
        local.extend_from_slice(&utf8_flags.to_le_bytes());
        local.extend_from_slice(&method.to_le_bytes());
        local.extend_from_slice(&[0, 0, 0x21, 0]);
        local.extend_from_slice(&crc.to_le_bytes());
        local.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        local.extend_from_slice(&(data.len() as u32).to_le_bytes());
        local.extend_from_slice(&(name.len() as u16).to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&local);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&payload);

        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&utf8_flags.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&[0, 0, 0x21, 0]);
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0u8; 12]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn compute_modules_toml(files: &[(&str, &[u8])]) -> String {
    let mut grouped: BTreeMap<&str, Vec<(&str, &[u8])>> = BTreeMap::new();
    for &(path, bytes) in files {
        let module = if path == "compat.toml" { "compat" } else { path.split_once('/').map(|(m, _)| m).unwrap() };
        grouped.entry(module).or_default().push((path, bytes));
    }
    let mut out = String::from("[modules]\n");
    for (module, mut list) in grouped {
        list.sort_by(|(a, _), (b, _)| a.as_bytes().cmp(b.as_bytes()));
        let digest = canonical_module_digest(&list);
        let impact = match module {
            "compat" => "meta",
            "seeds" | "presets" | "ux" => "play",
            "content" | "display" => "content",
            "shaders" => "shaders",
            _ => "code",
        };
        out.push_str(&format!("{} = {{ sha256 = \"{}\", impact = \"{}\" }}\n", module, digest, impact));
    }
    out
}

fn full_patches_toml(include_raw_cut: bool) -> String {
    let mut s = String::from(
        r#"format = "patch-ops/1"

[[op]]
id = "skip-intro"
op = "nop"
module = "main"
site = 0x1000
expect = "1F 20 03 D5 1F 20 03 D5"
count = 2

[[op]]
op = "ret_const"
site = 0x2000
expect = "FD 7B BF A9"
value = 1

[[op]]
op = "mov_imm"
site = 0x3000
expect = "08 00 80 52"
reg = "w8"
value = 60

[[op]]
op = "fmov_const"
site = 0x4000
expect = "00 10 2E 1E"
reg = "s0"
value = 1.5

[[op]]
op = "branch_skip"
site = 0x5000
expect = "05 00 00 54"
delta_insns = 4

[[op]]
op = "fps_interval"
site = { find = "E8 03 00 B9 ?? ?? ?? 94", offset = 4, section = "code" }
expect = "08 00 80 52"
mode = "from_target_fps"
when = "fps:60"

[[op]]
op = "fps_step"
step_kind = "step_word"
target_fps = 60
steps = [{ kind = "step_word", offset = 0x6000 }]

[[op]]
op = "aspect_float"
site = 0x7000
expect = "01 10 2E 1E"
formula = "ratio"
when = "screen_fill:active"

[[op]]
op = "drs_bound"
site = 0x8000
expect = "02 10 2E 1E"
min_scale = 0.75
max_scale = 1.0

[[op]]
op = "obs_anchor"
site = 0x9000
expect = "E0 03 1F AA"
name = "game.frame.present"

[[op]]
op = "engine_rule"
rule_name = "ue_malloc"
expected_count = 2
"#,
    );
    if include_raw_cut {
        s.push_str(
            r#"
[[raw_cut]]
id = "custom-dolly"
module = "main"
site = 0xA000
expect = "1F 20 03 D5"
bytes = "00 00 80 52"
reason = "Adjusts camera dolly scale for non-16:9 menus."
"#,
        );
    }
    s
}

fn sample_compat_toml() -> &'static [u8] {
    br#"format = "pnk-compat/1"

[overall]
status = "playable"
confidence = "device-verified"
tested_versions = ["1.0.2", "1.0.1"]
recommended_version = "1.0.2"
summary = "Runs at 60 fps with native screen fill."

[features]
native_screen_fill = "full"
fps_60 = "stable"
audio = "clean"
saves = "working"
dual_screen_companion = "supported"
online_local = "supported"

[[device_reports]]
device = "Handheld Device A"
soc = "SoC Example 1"
gpu = "Adreno 740"
driver = "Turnip 25.x"
game_version = "1.0.2"
kit_version = "1.0.0"
app_version = "0.3.0"
status = "playable"
fps_avg = 59.8
fps_p1 = 55.1
screen_shape = "20:9"
tested_on = "2026-12-14"
notes = "Smooth with prewarm seeds."

[[known_issues]]
id = "shadow-flicker"
severity = "minor"
drivers = ["qualcomm"]
summary = "Minor water flicker on stock drivers."
workaround = "Use Turnip driver."
"#
}

fn sample_anchors_toml() -> &'static [u8] {
    br#"format = "pnk-anchors/1"

[[anchor]]
name = "game.text.lookup"
kind = "code_hook"
module = "main"
build = "A1B2C3D4E5F6071899AABBCCDDEEFF00"
site = "0x1B4D0"
expect = "E0 03 1F AA"
pattern = "E0 03 1F AA ?? ?? ?? 94 60 02 00 34"
abi = "x0=table_ptr, w19=entry_id"
summary = "Lookup site for localized text tables."
"#
}

fn sample_screen_toml() -> &'static [u8] {
    br#"format = "pnk-display/1"

[support]
min_aspect = 1.0
max_aspect = 2.4
modes = ["native_fill", "16:9", "20:9", "4:3"]
grade = "full"
respect_safe_insets = true

[resolution]
strategy = "hor_plus_vert_plus"

[camera]
wider_fov_mode = "maintain_y_fov"
taller_fov_mode = "maintain_x_fov"

[ui]
mode = "reanchor"
engine_rules = "display/ui_ue.toml"
"#
}

fn sample_content_toml() -> &'static [u8] {
    br#"format = "mistel-content-patch/1"

[[patch]]
id = "online-labels"
when = "feature:peanuts_online"
kind = "msbt"
target = "romfs:UI/Message/*/Common.szs!Common.msbt"
expect_format = "msbt"

[patch.entries]
"1042" = { en = "Online Service" }
"#
}

fn build_full_kit_toml(raw_code_cuts: bool, typed_patches: bool, modules_section: &str) -> String {
    format!(
        r#"format = "pnk/1"
id = "peanuts/0100000000abc000"
title_id = "0100000000ABC000"
name = "Example Quest"
version = "1.0.0"
released = "2026-12-15"
authors = ["someone"]
license = "MIT"
summary = "Synthetic test kit."

[abi]
core_api = 2
min_app = "0.3.0"
profile_schema = 7
shader_chain = 1

[game]
program_id = "0100000000ABC000"
engine = "ue4"
category = "action"

[builds."1.0.2"]
main = "A1B2C3D4E5F6071899AABBCCDDEEFF00"
status = "verified"
shaders = "base+builds/A1B2C3D4E5F6071899AABBCCDDEEFF00"
seeds = "seeds/index.toml"

[builds."1.0.1"]
main = "00FFEEDDCCBBAA998877665544332211"
status = "supported"
shaders = "base"

[builds."1.0.0"]
main = "99887766554433221100FFEEDDCCBBAA"
status = "supported"
shaders = "standalone:builds/99887766554433221100FFEEDDCCBBAA"

[capabilities]
runtime_tuning = true
typed_patches = {typed_patches}
raw_code_cuts = {raw_code_cuts}
content_recipes = true
native_screen_fill = true
custom_readers = false
anchors = true

{modules_section}"#,
        typed_patches = typed_patches,
        raw_code_cuts = raw_code_cuts,
        modules_section = modules_section
    )
}

fn make_trust_policy(official_seed: [u8; 32], creator_seed: [u8; 32], revoked_kid: Option<&str>) -> TrustPolicy {
    let official_pub = public_key(&official_seed);
    let creator_pub = public_key(&creator_seed);

    let official_toml = format!(
        "format = \"mncf-keys/1\"\n\n[[key]]\nname = \"Peanuts Official\"\npublic = \"{}\"\nid = \"{}\"\n",
        base64::encode(&official_pub),
        key_id(&official_pub)
    );
    let mut trusted_toml = format!(
        "format = \"mncf-keys/1\"\n\n[[key]]\nname = \"Verified Creator\"\npublic = \"{}\"\nid = \"{}\"\n",
        base64::encode(&creator_pub),
        key_id(&creator_pub)
    );
    if let Some(kid) = revoked_kid {
        trusted_toml.push_str(&format!("\n[[revoked]]\nid = \"{}\"\n", kid));
    }

    let official = read_trust_list(&official_toml).unwrap();
    let trusted = read_trust_list(&trusted_toml).unwrap();
    TrustPolicy::new(official, trusted)
}

fn sample_payload_files(include_raw_cut: bool) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("compat.toml", sample_compat_toml().to_vec()),
        ("profile/game.tsv", b"key\tval\nheap_mb\t1024\n".to_vec()),
        ("profile/patches.toml", full_patches_toml(include_raw_cut).into_bytes()),
        ("profile/anchors.toml", sample_anchors_toml().to_vec()),
        ("shaders/base/shader_map.tsv", b"hash\tname\n0001\tvs_main\n".to_vec()),
        ("shaders/builds/A1B2C3D4E5F6071899AABBCCDDEEFF00/vk_delta.tsv", b"idx\tstage\n1\tfrag\n".to_vec()),
        ("shaders/builds/99887766554433221100FFEEDDCCBBAA/shader_map.tsv", b"hash\tname\n9999\tvs_old\n".to_vec()),
        ("seeds/index.toml", b"format = \"pnk-seeds/1\"\n".to_vec()),
        ("display/screen.toml", sample_screen_toml().to_vec()),
        ("content/labels.toml", sample_content_toml().to_vec()),
    ]
}

#[test]
fn signed_tier1_official_full_kit_with_deflate() {
    let official_seed = seed_from_byte(0x11);
    let creator_seed = seed_from_byte(0x22);
    let policy = make_trust_policy(official_seed, creator_seed, None);

    let payload = sample_payload_files(true);
    let refs: Vec<(&str, &[u8])> = payload.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let modules_toml = compute_modules_toml(&refs);
    let kit_toml = build_full_kit_toml(true, true, &modules_toml).into_bytes();
    let kit_sig = sign_kit_toml(&official_seed, &kit_toml);

    let mut entries: Vec<(&str, &[u8], u16, u16)> = vec![("kit.toml", &kit_toml, 0, 0), ("kit.sig", &kit_sig, 0, 0)];
    for (p, b) in &refs {
        entries.push((*p, *b, 8, 0)); // deflate every remaining entry
    }
    let archive = build_zip(&entries, &[]);

    let kit = load(&archive, &policy).expect("tier 1 official kit loads");
    assert_eq!(kit.verification.tier, TrustTier::Official);
    assert_eq!(kit.verification.signature.result, "verified");
    assert_eq!(kit.verification.signature.signers, ["Peanuts Official"]);
    assert_eq!(kit.capability_policy.raw_code_cuts, CapabilityGate::AutoAllowed);
    assert_eq!(kit.capability_policy.typed_patches, CapabilityGate::AutoAllowed);

    let compat = kit.compat.as_ref().unwrap();
    assert_eq!(compat.overall.status, CompatStatus::Playable);
    assert_eq!(compat.device_reports.len(), 1);
    assert_eq!(compat.known_issues.len(), 1);

    let patches = kit.patches.as_ref().unwrap();
    assert_eq!(patches.ops.len(), 11);
    assert_eq!(patches.raw_cuts.len(), 1);
    assert!(matches!(patches.ops[0].op, TypedPatchOp::Nop { count: 2 }));
    assert!(matches!(patches.ops[7].op, TypedPatchOp::AspectFloat { formula: AspectFormula::Ratio }));
    assert!(matches!(patches.ops[10].op, TypedPatchOp::EngineRule { expected_count: 2, .. }));

    assert_eq!(kit.anchors.as_ref().unwrap().anchors.len(), 1);
    assert_eq!(kit.screen.as_ref().unwrap().modes.len(), 4);
    assert_eq!(kit.content_recipes.len(), 1);
}

#[test]
fn signed_tier2_trusted_creator_and_tier3_local_unsigned() {
    let official_seed = seed_from_byte(0x11);
    let creator_seed = seed_from_byte(0x22);
    let unknown_seed = seed_from_byte(0x33);
    let policy = make_trust_policy(official_seed, creator_seed, None);

    let payload = sample_payload_files(true);
    let refs: Vec<(&str, &[u8])> = payload.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let modules_toml = compute_modules_toml(&refs);
    let kit_toml = build_full_kit_toml(true, true, &modules_toml).into_bytes();

    // Tier 2: Trusted Creator
    let creator_sig = sign_kit_toml(&creator_seed, &kit_toml);
    let mut entries2: Vec<(&str, &[u8], u16, u16)> =
        vec![("kit.toml", &kit_toml, 0, 0), ("kit.sig", &creator_sig, 0, 0)];
    for (p, b) in &refs {
        entries2.push((*p, *b, 0, 0));
    }
    let kit2 = load(&build_zip(&entries2, &[]), &policy).expect("tier 2 kit loads");
    assert_eq!(kit2.verification.tier, TrustTier::TrustedCreator);
    assert_eq!(kit2.verification.signature.signers, ["Verified Creator"]);
    assert_eq!(kit2.capability_policy.typed_patches, CapabilityGate::AutoAllowed);
    assert_eq!(kit2.capability_policy.raw_code_cuts, CapabilityGate::NoticeRequired);

    // Tier 3a: Completely unsigned (no kit.sig)
    let mut entries3a: Vec<(&str, &[u8], u16, u16)> = vec![("kit.toml", &kit_toml, 0, 0)];
    for (p, b) in &refs {
        entries3a.push((*p, *b, 0, 0));
    }
    let kit3a = load(&build_zip(&entries3a, &[]), &policy).expect("unsigned kit loads as Tier 3");
    assert_eq!(kit3a.verification.tier, TrustTier::LocalUnsigned);
    assert_eq!(kit3a.verification.signature.result, "unsigned");
    assert_eq!(kit3a.capability_policy.content_recipes, CapabilityGate::AutoAllowed);
    assert_eq!(kit3a.capability_policy.native_screen_fill, CapabilityGate::AutoAllowed);
    assert_eq!(kit3a.capability_policy.typed_patches, CapabilityGate::NoticeRequired);
    assert_eq!(kit3a.capability_policy.raw_code_cuts, CapabilityGate::OptInOffByDefault);

    // Tier 3b: Signed by unrecognized key -> still LocalUnsigned with unknown-key
    let unknown_sig = sign_kit_toml(&unknown_seed, &kit_toml);
    let mut entries3b: Vec<(&str, &[u8], u16, u16)> =
        vec![("kit.toml", &kit_toml, 0, 0), ("kit.sig", &unknown_sig, 0, 0)];
    for (p, b) in &refs {
        entries3b.push((*p, *b, 0, 0));
    }
    let kit3b = load(&build_zip(&entries3b, &[]), &policy).expect("unknown-key kit loads as Tier 3");
    assert_eq!(kit3b.verification.tier, TrustTier::LocalUnsigned);
    assert_eq!(kit3b.verification.signature.result, "unknown-key");
}

#[test]
fn tampered_module_modified_manifest_and_revoked_key_rejected() {
    let official_seed = seed_from_byte(0x11);
    let creator_seed = seed_from_byte(0x22);
    let creator_kid = key_id(&public_key(&creator_seed));
    let policy = make_trust_policy(official_seed, creator_seed, None);

    let payload = sample_payload_files(false);
    let refs: Vec<(&str, &[u8])> = payload.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let modules_toml = compute_modules_toml(&refs);
    let kit_toml = build_full_kit_toml(false, true, &modules_toml).into_bytes();
    let kit_sig = sign_kit_toml(&official_seed, &kit_toml);

    // 1. Tamper a module file while keeping kit.toml and kit.sig untouched
    let mut tampered_entries: Vec<(&str, &[u8], u16, u16)> =
        vec![("kit.toml", &kit_toml, 0, 0), ("kit.sig", &kit_sig, 0, 0)];
    for (p, b) in &refs {
        if *p == "profile/game.tsv" {
            tampered_entries.push((*p, b"key\tval\nheap_mb\t2048\n", 0, 0));
        } else {
            tampered_entries.push((*p, *b, 0, 0));
        }
    }
    let err = load(&build_zip(&tampered_entries, &[]), &policy).unwrap_err();
    assert_eq!(err.code, "digest");

    // 2. Modify kit.toml after signing
    let modified_kit_toml =
        String::from_utf8(kit_toml.clone()).unwrap().replace("Example Quest", "Tampered Quest").into_bytes();
    let mut mod_entries: Vec<(&str, &[u8], u16, u16)> =
        vec![("kit.toml", &modified_kit_toml, 0, 0), ("kit.sig", &kit_sig, 0, 0)];
    for (p, b) in &refs {
        mod_entries.push((*p, *b, 0, 0));
    }
    let err = load(&build_zip(&mod_entries, &[]), &policy).unwrap_err();
    assert_eq!(err.code, "signature");

    // 3. Revoked key rejected
    let revoked_policy = make_trust_policy(official_seed, creator_seed, Some(&creator_kid));
    let creator_sig = sign_kit_toml(&creator_seed, &kit_toml);
    let mut rev_entries: Vec<(&str, &[u8], u16, u16)> =
        vec![("kit.toml", &kit_toml, 0, 0), ("kit.sig", &creator_sig, 0, 0)];
    for (p, b) in &refs {
        rev_entries.push((*p, *b, 0, 0));
    }
    let err = load(&build_zip(&rev_entries, &[]), &revoked_policy).unwrap_err();
    assert_eq!(err.code, "revoked");
}

#[test]
fn undeclared_raw_cut_and_undeclared_typed_patches_rejected() {
    let policy = TrustPolicy::default();

    // Case A: raw_code_cuts = false, but profile/patches.toml contains [[raw_cut]]
    let payload_raw = sample_payload_files(true);
    let refs_raw: Vec<(&str, &[u8])> = payload_raw.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let kit_toml_no_raw = build_full_kit_toml(false, true, &compute_modules_toml(&refs_raw)).into_bytes();
    let mut entries_raw: Vec<(&str, &[u8], u16, u16)> = vec![("kit.toml", &kit_toml_no_raw, 0, 0)];
    for (p, b) in &refs_raw {
        entries_raw.push((*p, *b, 0, 0));
    }
    let err = load(&build_zip(&entries_raw, &[]), &policy).unwrap_err();
    assert_eq!(err.code, "capability");

    // Case B: typed_patches = false, but profile/patches.toml contains [[op]]
    let payload_typed = sample_payload_files(false);
    let refs_typed: Vec<(&str, &[u8])> = payload_typed.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let kit_toml_no_typed = build_full_kit_toml(false, false, &compute_modules_toml(&refs_typed)).into_bytes();
    let mut entries_typed: Vec<(&str, &[u8], u16, u16)> = vec![("kit.toml", &kit_toml_no_typed, 0, 0)];
    for (p, b) in &refs_typed {
        entries_typed.push((*p, *b, 0, 0));
    }
    let err = load(&build_zip(&entries_typed, &[]), &policy).unwrap_err();
    assert_eq!(err.code, "capability");

    // Case C: raw_code_cuts = true, [[raw_cut]] present -> allowed to load and gated by trust tier
    let kit_toml_with_raw = build_full_kit_toml(true, true, &compute_modules_toml(&refs_raw)).into_bytes();
    let mut entries_ok: Vec<(&str, &[u8], u16, u16)> = vec![("kit.toml", &kit_toml_with_raw, 0, 0)];
    for (p, b) in &refs_raw {
        entries_ok.push((*p, *b, 0, 0));
    }
    let kit = load(&build_zip(&entries_ok, &[]), &policy).unwrap();
    assert_eq!(kit.patches.unwrap().raw_cuts.len(), 1);
    assert_eq!(kit.capability_policy.raw_code_cuts, CapabilityGate::OptInOffByDefault);
}

#[test]
fn container_rejects_traversal_non_offset0_compressed_kit_and_encrypted_entries() {
    let policy = TrustPolicy::default();
    let game_tsv = b"key\tval\n";
    let mods = compute_modules_toml(&[("profile/game.tsv", game_tsv)]);
    let kit_toml = build_full_kit_toml(false, false, &mods).into_bytes();

    // 1. Non-offset-0 kit.toml (prepended garbage before PK header)
    let archive_prefixed = build_zip(&[("kit.toml", &kit_toml, 0, 0), ("profile/game.tsv", game_tsv, 0, 0)], b"JUNK");
    assert_eq!(load(&archive_prefixed, &policy).unwrap_err().code, "zip");

    // 2. kit.toml not the first entry
    let archive_reordered = build_zip(&[("profile/game.tsv", game_tsv, 0, 0), ("kit.toml", &kit_toml, 0, 0)], &[]);
    assert_eq!(load(&archive_reordered, &policy).unwrap_err().code, "zip");

    // 3. kit.toml deflated instead of stored
    let archive_deflated_manifest =
        build_zip(&[("kit.toml", &kit_toml, 8, 0), ("profile/game.tsv", game_tsv, 0, 0)], &[]);
    assert_eq!(load(&archive_deflated_manifest, &policy).unwrap_err().code, "zip");

    // 4. Path traversal variants
    for bad_path in ["../evil.txt", "profile/../../evil.txt", "profile\\game.tsv", "/profile/game.tsv"] {
        let z = build_zip(&[("kit.toml", &kit_toml, 0, 0), (bad_path, b"x", 0, 0)], &[]);
        assert_eq!(load(&z, &policy).unwrap_err().code, "path", "expected path error for {}", bad_path);
    }

    // 5. Encrypted entry rejected
    let encrypted = build_zip(&[("kit.toml", &kit_toml, 0, 0), ("profile/game.tsv", game_tsv, 0, 1)], &[]);
    assert_eq!(load(&encrypted, &policy).unwrap_err().code, "zip");
}

#[test]
fn multi_version_build_resolution_covers_all_modes_and_fallback() {
    let policy = TrustPolicy::default();
    let payload = sample_payload_files(false);
    let refs: Vec<(&str, &[u8])> = payload.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let kit_toml = build_full_kit_toml(false, true, &compute_modules_toml(&refs)).into_bytes();
    let mut entries: Vec<(&str, &[u8], u16, u16)> = vec![("kit.toml", &kit_toml, 0, 0)];
    for (p, b) in &refs {
        entries.push((*p, *b, 0, 0));
    }
    let kit = load(&build_zip(&entries, &[]), &policy).unwrap();

    // 1.0.2: base+<dir> (case-insensitive exact match)
    let r102 = kit.resolve_build("a1b2c3d4e5f6071899aabbccddeeff00");
    assert_eq!(r102.version.as_deref(), Some("1.0.2"));
    assert_eq!(r102.status, BuildStatus::Verified);
    assert_eq!(r102.match_kind, BuildMatchKind::Exact);
    assert_eq!(r102.shader_mode, ShaderResolutionMode::BasePlus("builds/A1B2C3D4E5F6071899AABBCCDDEEFF00".to_string()));
    assert_eq!(
        r102.shader_plan,
        ShaderPlan::Layered {
            base_dir: "shaders/base".to_string(),
            delta_dir: "shaders/builds/A1B2C3D4E5F6071899AABBCCDDEEFF00".to_string(),
            base_files: vec!["shaders/base/shader_map.tsv".to_string()],
            delta_files: vec!["shaders/builds/A1B2C3D4E5F6071899AABBCCDDEEFF00/vk_delta.tsv".to_string()],
        }
    );
    assert_eq!(r102.seeds_index.as_deref(), Some("seeds/index.toml"));

    // 1.0.1: base only via 16-hex Switch build ID prefix
    let r101 = kit.resolve_build("00ffeeddccbbaa99");
    assert_eq!(r101.version.as_deref(), Some("1.0.1"));
    assert_eq!(r101.match_kind, BuildMatchKind::Prefix);
    assert_eq!(
        r101.shader_plan,
        ShaderPlan::BaseOnly {
            base_dir: "shaders/base".to_string(),
            files: vec!["shaders/base/shader_map.tsv".to_string()],
        }
    );

    // 1.0.0: standalone:<dir>
    let r100 = kit.resolve_build("99887766554433221100FFEEDDCCBBAA");
    assert_eq!(r100.version.as_deref(), Some("1.0.0"));
    assert_eq!(
        r100.shader_plan,
        ShaderPlan::Standalone {
            dir: "shaders/builds/99887766554433221100FFEEDDCCBBAA".to_string(),
            files: vec!["shaders/builds/99887766554433221100FFEEDDCCBBAA/shader_map.tsv".to_string()],
        }
    );

    // Unlisted newer build -> UnlistedFallback using shaders/base/
    let r_unlisted = kit.resolve_build("DEADBEEFCAFEBABE0000111122223333");
    assert_eq!(r_unlisted.version, None);
    assert_eq!(r_unlisted.status, BuildStatus::Untested);
    assert_eq!(r_unlisted.match_kind, BuildMatchKind::UnlistedFallback);
    assert_eq!(r_unlisted.shader_plan.all_files(), ["shaders/base/shader_map.tsv"]);
}

#[test]
fn display_code_part_decides_its_impact() {
    let base_files = sample_payload_files(false);
    let base_refs: Vec<(&str, &[u8])> = base_files.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let base =
        parse_kit_manifest(build_full_kit_toml(false, true, &compute_modules_toml(&base_refs)).as_bytes()).unwrap();
    let with = |sha: char, code: Option<char>| {
        let mut mods = base_refs.clone();
        mods.retain(|(p, _)| !p.starts_with("display/"));
        let mut toml = build_full_kit_toml(false, true, &compute_modules_toml(&mods));
        let sha_str = sha.to_string().repeat(64);
        let code_part = match code {
            Some(c) => format!(", code_sha256 = \"{}\"", c.to_string().repeat(64)),
            None => String::new(),
        };
        toml.push_str(&format!("\ndisplay = {{ sha256 = \"{sha_str}\", impact = \"content\"{code_part} }}\n"));
        parse_kit_manifest(toml.as_bytes()).unwrap()
    };
    // Same code part, other UI rules: the declared content impact holds.
    assert_eq!(diff_impact(&with('a', Some('c')), &with('b', Some('c'))), UpdateImpact::Content);
    // The [resolution] / [camera] part changed: code.
    assert_eq!(diff_impact(&with('a', Some('c')), &with('b', Some('e'))), UpdateImpact::Code);
    // Only one side declares the part: the change cannot be ruled out, so code.
    assert_eq!(diff_impact(&with('a', None), &with('b', Some('c'))), UpdateImpact::Code);
    // Neither side declares it: the old behaviour, the declared impact.
    assert_eq!(diff_impact(&with('a', None), &with('b', None)), UpdateImpact::Content);
    // A newly added display module with a code part needs the rewriter.
    let mut without = base.clone();
    without.modules.remove("display");
    assert_eq!(diff_impact(&without, &with('b', Some('c'))), UpdateImpact::Code);

    // The manifest reader takes code_sha256 and refuses a malformed one.
    let toml = build_full_kit_toml(false, true, &compute_modules_toml(&base_refs));
    let line = toml.lines().find(|l| l.starts_with("display")).unwrap().to_string();
    let good = toml.replace(&line, &line.replace(" }", &format!(", code_sha256 = \"{}\" }}", "d".repeat(64))));
    assert_eq!(
        parse_kit_manifest(good.as_bytes()).unwrap().modules["display"].code_sha256.as_deref(),
        Some("d".repeat(64).as_str())
    );
    let bad = toml.replace(&line, &line.replace(" }", ", code_sha256 = \"XYZ\" }"));
    assert_eq!(parse_kit_manifest(bad.as_bytes()).unwrap_err().code, "schema:modules.code_sha256");
}

#[test]
fn granular_update_impact_diff_ordering() {
    let base_files = sample_payload_files(false);
    let base_refs: Vec<(&str, &[u8])> = base_files.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let old =
        parse_kit_manifest(build_full_kit_toml(false, true, &compute_modules_toml(&base_refs)).as_bytes()).unwrap();

    // Identical -> None
    assert_eq!(diff_impact(&old, &old), UpdateImpact::None);

    // Only compat changed -> Meta
    let mut compat_files = base_files.clone();
    compat_files[0].1 = sample_compat_toml().to_vec();
    compat_files[0].1.extend_from_slice(b"\n# note\n");
    let compat_refs: Vec<(&str, &[u8])> = compat_files.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let meta_new =
        parse_kit_manifest(build_full_kit_toml(false, true, &compute_modules_toml(&compat_refs)).as_bytes()).unwrap();
    assert_eq!(diff_impact(&old, &meta_new), UpdateImpact::Meta);

    // Seeds changed -> Play
    let mut play_files = compat_files.clone();
    play_files.iter_mut().find(|(p, _)| *p == "seeds/index.toml").unwrap().1 =
        b"format = \"pnk-seeds/1\"\n# v2\n".to_vec();
    let play_refs: Vec<(&str, &[u8])> = play_files.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let play_new =
        parse_kit_manifest(build_full_kit_toml(false, true, &compute_modules_toml(&play_refs)).as_bytes()).unwrap();
    assert_eq!(diff_impact(&old, &play_new), UpdateImpact::Play);

    // Content changed -> Content (beats Meta + Play)
    let mut content_files = play_files.clone();
    content_files.iter_mut().find(|(p, _)| *p == "content/labels.toml").unwrap().1.extend_from_slice(b"\n# edit\n");
    let content_refs: Vec<(&str, &[u8])> = content_files.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let content_new =
        parse_kit_manifest(build_full_kit_toml(false, true, &compute_modules_toml(&content_refs)).as_bytes()).unwrap();
    assert_eq!(diff_impact(&old, &content_new), UpdateImpact::Content);

    // Shaders changed -> Shaders (beats Meta + Play + Content)
    let mut shader_files = content_files.clone();
    shader_files
        .iter_mut()
        .find(|(p, _)| *p == "shaders/base/shader_map.tsv")
        .unwrap()
        .1
        .extend_from_slice(b"0002\tps_main\n");
    let shader_refs: Vec<(&str, &[u8])> = shader_files.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let shader_new =
        parse_kit_manifest(build_full_kit_toml(false, true, &compute_modules_toml(&shader_refs)).as_bytes()).unwrap();
    assert_eq!(diff_impact(&old, &shader_new), UpdateImpact::Shaders);

    // Profile changed -> Code (highest)
    let mut code_files = shader_files.clone();
    code_files.iter_mut().find(|(p, _)| *p == "profile/game.tsv").unwrap().1.extend_from_slice(b"extra\t1\n");
    let code_refs: Vec<(&str, &[u8])> = code_files.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let code_new =
        parse_kit_manifest(build_full_kit_toml(false, true, &compute_modules_toml(&code_refs)).as_bytes()).unwrap();
    let full_diff = diff_kits(&old, &code_new);
    assert_eq!(full_diff.impact, UpdateImpact::Code);
    assert!(full_diff.changes.iter().any(|c| c.module == "profile" && c.kind == ChangeKind::Modified));
}

#[test]
fn edge_cases_sig_position_unlisted_module_patch_bounds_and_size_limit() {
    let official_seed = seed_from_byte(0x11);
    let policy = TrustPolicy::default();
    let game_tsv = b"key\tval\n";
    let mods = compute_modules_toml(&[("profile/game.tsv", game_tsv)]);
    let kit_toml = build_full_kit_toml(false, false, &mods).into_bytes();
    let kit_sig = sign_kit_toml(&official_seed, &kit_toml);

    // 1. kit.sig as third entry -> rejected
    let sig_third = build_zip(
        &[("kit.toml", &kit_toml, 0, 0), ("profile/game.tsv", game_tsv, 0, 0), ("kit.sig", &kit_sig, 0, 0)],
        &[],
    );
    assert_eq!(load(&sig_third, &policy).unwrap_err().code, "zip");

    // 2. kit.sig deflated -> rejected
    let sig_deflated = build_zip(
        &[("kit.toml", &kit_toml, 0, 0), ("kit.sig", &kit_sig, 8, 0), ("profile/game.tsv", game_tsv, 0, 0)],
        &[],
    );
    assert_eq!(load(&sig_deflated, &policy).unwrap_err().code, "zip");

    // 3. Unlisted module file in archive -> rejected with digest error
    let unlisted = build_zip(
        &[("kit.toml", &kit_toml, 0, 0), ("profile/game.tsv", game_tsv, 0, 0), ("seeds/extra.seed", b"abc", 0, 0)],
        &[],
    );
    assert_eq!(load(&unlisted, &policy).unwrap_err().code, "digest");

    // 4. Declared capability false for present display/ directory -> rejected with capability error
    let disp_files = [("profile/game.tsv", game_tsv.as_slice()), ("display/screen.toml", sample_screen_toml())];
    let disp_kit_toml = format!(
        r#"format = "pnk/1"
id = "peanuts/0100000000abc000"
title_id = "0100000000ABC000"
name = "Example Quest"
version = "1.0.0"

[abi]
core_api = 2
min_app = "0.3.0"
profile_schema = 7
shader_chain = 1

[game]
program_id = "0100000000ABC000"
engine = "ue4"

[capabilities]
native_screen_fill = false

{}"#,
        compute_modules_toml(&disp_files)
    );
    let disp_zip = build_zip(
        &[
            ("kit.toml", disp_kit_toml.as_bytes(), 0, 0),
            ("profile/game.tsv", game_tsv, 0, 0),
            ("display/screen.toml", sample_screen_toml(), 0, 0),
        ],
        &[],
    );
    assert_eq!(load(&disp_zip, &policy).unwrap_err().code, "capability");

    // 5. Invalid patch-ops/1 bounds rejected
    for bad_patch in [
        "format = \"patch-ops/1\"\n[[op]]\nop = \"nop\"\nsite = 0x10\nexpect = \"1F 20 03 D5\"\ncount = 9\n",
        "format = \"patch-ops/1\"\n[[op]]\nop = \"branch_skip\"\nsite = 0x10\nexpect = \"1F 20 03 D5\"\ndelta_insns = 0\n",
        "format = \"patch-ops/1\"\n[[op]]\nop = \"mov_imm\"\nsite = 0x10\nexpect = \"1F 20 03 D5\"\nreg = \"w29\"\nvalue = 1\n",
        "format = \"patch-ops/1\"\n[[op]]\nop = \"drs_bound\"\nsite = 0x10\nexpect = \"1F 20 03 D5\"\nmin_scale = 1.2\nmax_scale = 0.8\n",
    ] {
        assert!(pnk::parse_patches(bad_patch.as_bytes()).is_err());
    }

    // 6. Manifest/TSV > 16 MiB rejected with size error
    let big_tsv = vec![b'a'; pnk::MAX_MANIFEST_BYTES + 1];
    let big_mods = compute_modules_toml(&[("profile/game.tsv", &big_tsv)]);
    let big_kit_toml = build_full_kit_toml(false, false, &big_mods).into_bytes();
    let big_zip = build_zip(&[("kit.toml", &big_kit_toml, 0, 0), ("profile/game.tsv", &big_tsv, 8, 0)], &[]);
    assert_eq!(load(&big_zip, &policy).unwrap_err().code, "size");
}

#[test]
fn baseline_runtime_and_telemetry_validate_cleanly() {
    let runtime_toml = br#"format = "pnk-runtime/1"

[engine]
family = "sead"
preset = "sead_lean_v1"

[memory]
app_pool_bytes = 3444572160
heap_size_bytes = 1073741824
stack_size_kb = 1024
mem_mode = "standard"

[policies.gpu]
tex_coherency = "gpu_only"
barrier_mode = "coalesced"

[policies.host]
thread_pacing = "power_save"
spin_budget_us = 25

[policies.power]
gpu_floor = "off"
target_profile = "cool_60"

[driver_overrides.mali_stock]
tex_residency = "aggressive_evict"
"#;
    let compat_toml = br#"format = "pnk-compat/1"

[overall]
status = "playable"
confidence = "device-verified"
tested_versions = ["1.0.2"]

[[device_reports]]
device = "AYN Thor"
game_version = "1.0.2"
status = "playable"
fps_avg = 59.8
fps_p1 = 54.2
temp_c_avg = 45.2
temp_c_peak = 47.6
power_w_avg = 3.8
cpu_frame_ms = 5.4
gpu_frame_ms = 11.2
ram_peak_mb = 2840.0
ram_drift_mb_per_min = 0.0
render_passes_avg = 18.0
"#;
    let mods = compute_modules_toml(&[("profile/runtime.toml", runtime_toml), ("compat.toml", compat_toml)]);
    let kit_toml = format!(
        r#"format = "pnk/1"
id = "peanuts/0100000000abc000"
title_id = "0100000000ABC000"
name = "Peanuts Demo"
version = "1.0.0"

[abi]
core_api = 2
min_app = "0.3.0"
profile_schema = 8
shader_chain = 2
engine_baseline = 14
engine_holds = [{{ gate = "gpu.tex_dead_sweep_v2", reason = "Flicker on area transition" }}]

[game]
program_id = "0100000000ABC000"
engine = "nintendo"

[capabilities]
runtime_tuning = true

{mods}"#
    );
    let zip = build_zip(
        &[
            ("kit.toml", kit_toml.as_bytes(), 0, 0),
            ("compat.toml", compat_toml, 0, 0),
            ("profile/runtime.toml", runtime_toml, 0, 0),
        ],
        &[],
    );
    let kit = load(&zip, &TrustPolicy::default()).unwrap();
    assert_eq!(kit.manifest.abi.engine_baseline, 14);
    assert_eq!(kit.manifest.abi.engine_holds.len(), 1);
    assert_eq!(
        kit.manifest.abi.check_baseline(pnk::BaselineWindow::new(12, 16)),
        pnk::BaselineCompatibility::InWindowWithHolds(1)
    );
    assert_eq!(
        kit.manifest.abi.check_baseline(pnk::BaselineWindow::new(15, 16)),
        pnk::BaselineCompatibility::BelowFloor { baseline: 14, floor: 15 }
    );

    let rt = kit.runtime.as_ref().unwrap();
    assert_eq!(rt.engine_family, "sead");
    assert_eq!(rt.engine_preset.as_deref(), Some("sead_lean_v1"));
    assert_eq!(rt.spin_budget_us, Some(25));
    assert_eq!(rt.driver_overrides["mali_stock"]["tex_residency"], "aggressive_evict");

    let dr = &kit.compat.as_ref().unwrap().device_reports[0];
    assert_eq!(dr.temp_c_avg, Some(45.2));
    assert_eq!(dr.power_w_avg, Some(3.8));
    assert_eq!(dr.ram_drift_mb_per_min, Some(0.0));
    assert_eq!(dr.render_passes_avg, Some(18.0));

    // Capability enforcement: runtime.toml with runtime_tuning = false must fail
    let kit_toml_no_rt = kit_toml.replace("runtime_tuning = true", "runtime_tuning = false");
    let zip_bad_cap = build_zip(
        &[
            ("kit.toml", kit_toml_no_rt.as_bytes(), 0, 0),
            ("compat.toml", compat_toml, 0, 0),
            ("profile/runtime.toml", runtime_toml, 0, 0),
        ],
        &[],
    );
    assert_eq!(load(&zip_bad_cap, &TrustPolicy::default()).unwrap_err().code, "capability");

    // Unknown driver backend rejected
    let bad_drv =
        b"format = \"pnk-runtime/1\"\n[engine]\nfamily = \"sead\"\n[driver_overrides.unknown_gpu]\ntex = \"x\"\n";
    assert_eq!(pnk::parse_runtime_config(bad_drv).unwrap_err().code, "schema:driver_overrides");

    // Negative power_w_avg rejected
    let bad_compat = b"format = \"pnk-compat/1\"\n[overall]\nstatus = \"playable\"\nconfidence = \"device-verified\"\n[[device_reports]]\ndevice = \"X\"\ngame_version = \"1.0\"\nstatus = \"playable\"\npower_w_avg = -1.0\n";
    assert_eq!(pnk::parse_compat_report(bad_compat).unwrap_err().code, "schema:device_reports.power_w_avg");
}

#[test]
fn pnk_crates_v1_supports_unity_modern_needs_tests_gpu_status_and_compat_dir() {
    let runtime_toml = br#"format = "pnk-runtime/1"

[engine]
family = "unity_modern"
preset = "unity_modern_v1"

[pacing]
fps_limit = 60
fps_limit_max = 120
fps_modes = [30, 60, 120]
present_interval = "display"
"#;
    assert!(pnk::is_valid_engine_family("unity_modern"));
    let rt = pnk::parse_runtime_config(runtime_toml).unwrap();
    assert_eq!(rt.engine_family, "unity_modern");
    let rp = pnk::parse_runtime_toml(runtime_toml).unwrap();
    assert_eq!(rp.pacing.fps_modes, vec![30, 60, 120]);

    let compat_toml = br#"format = "pnk-compat/1"

[overall]
status = "playable"
confidence = "device-verified"
tested_versions = ["1.0.0"]

[features]
native_screen_fill = "full"
fps_60 = "stable"
dual_screen_companion = "future-mode"
"#;
    let compat_tsv = b"kind\tkey\tvalue\n";
    let mods = compute_modules_toml(&[
        ("profile/runtime.toml", runtime_toml),
        ("compat.toml", compat_toml),
        ("compat/compat.tsv", compat_tsv),
    ]);
    let kit_toml = format!(
        r#"format = "pnk/1"
id = "peanuts/0100000000abc000"
title_id = "0100000000ABC000"
name = "Modern Test"
version = "1.0.0"

[abi]
core_api = 2
min_app = "0.3.0"
profile_schema = 8
shader_chain = 2
engine_baseline = 14
needs = ["runtime.unity_modern", "compat.fix_table"]

[game]
program_id = "0100000000ABC000"
engine = "unity"

[builds."1.0.0"]
main = "A1B2C3D4E5F6071899AABBCCDDEEFF00"
status = "broken"
shaders = "base"

[capabilities]
runtime_tuning = true

{mods}"#
    );
    let zip = build_zip(
        &[
            ("kit.toml", kit_toml.as_bytes(), 0, 0),
            ("compat.toml", compat_toml, 0, 0),
            ("compat/compat.tsv", compat_tsv, 0, 0),
            ("profile/runtime.toml", runtime_toml, 0, 0),
        ],
        &[],
    );
    let kit = load(&zip, &TrustPolicy::default()).unwrap();
    assert_eq!(kit.manifest.abi.needs, vec!["runtime.unity_modern", "compat.fix_table"]);
    assert_eq!(kit.manifest.builds["1.0.0"].status, BuildStatus::Broken);
    assert_eq!(kit.runtime_profile.as_ref().unwrap().engine.family, "unity_modern");
    assert!(kit.unknown_words.iter().any(|w| w.contains("future-mode")));
    assert_eq!(pnk::max_entry_bytes("shaders/base/shader_map.tsv"), pnk::MAX_TABLE_BYTES);
    assert_eq!(pnk::max_entry_bytes("kit.toml"), pnk::MAX_TOML_BYTES);

    let tests_toml = br#"format = "pnk-tests/1"

[[device_reports]]
device = "Synthetic Handheld"
soc = "Snapdragon 8 Gen 2"
gpu = "Adreno (TM) 740"
driver = "Turnip 25.0.0"
game_version = "1.0.0"
kit_version = "1.0.0"
app_version = "0.3.0"
status = "playable"
minutes = 15.0
log = "https://example.invalid/log/1"
tested_on = "2026-12-20"
"#;
    let reports = pnk::parse_test_reports(tests_toml).unwrap();
    assert_eq!(reports.len(), 1);
    let build = pnk::KitBuild::from_reports("1.0.0", "1.0.0", &reports);
    assert_eq!(build.status, BuildStatus::Verified);
    assert_eq!(build.gpus.len(), 1);
    assert_eq!(build.gpus[0].group, "adreno-7xx");
    assert_eq!(build.gpus[0].driver, "turnip");

    // Unknown word in a kit that declares [abi].needs becomes needs_newer_app
    let future_runtime = br#"format = "pnk-runtime/1"
[engine]
family = "quantum_future"
"#;
    let future_mods = compute_modules_toml(&[("profile/runtime.toml", future_runtime)]);
    let future_kit = format!(
        r#"format = "pnk/1"
id = "peanuts/0100000000abc000"
title_id = "0100000000ABC000"
name = "Future Kit"
version = "2.0.0"

[abi]
core_api = 2
min_app = "9.0.0"
profile_schema = 8
shader_chain = 2
needs = ["engine.quantum_future"]

[game]
program_id = "0100000000ABC000"
engine = "custom"

[capabilities]
runtime_tuning = true

{future_mods}"#
    );
    let future_zip =
        build_zip(&[("kit.toml", future_kit.as_bytes(), 0, 0), ("profile/runtime.toml", future_runtime, 0, 0)], &[]);
    let err = load(&future_zip, &TrustPolicy::default()).unwrap_err();
    assert!(err.code == pnk::NEEDS_NEWER_APP || err.code == "schema:engine.family", "unexpected err: {err}");
}
