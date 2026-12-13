//! Core `.pnk` container, manifest, digest, compatibility, diff, and Ed25519 trust primitives (`pnk/1`).

#![deny(unsafe_code)]

pub mod container;
pub mod diff;
pub mod error;
pub mod guard;
pub mod manifest;
pub mod toml;
pub mod trust;

pub use container::{
    canonical_module_digest, canonical_tree_digest, is_valid_entry_path, module_for_path, open_container, sha256_hex,
    write_container, PnkContainer, KNOWN_MODULES, MAX_ARCHIVE_BYTES, MAX_ENTRIES, MAX_MANIFEST_BYTES, MAX_PATH_BYTES,
    MAX_UNPACKED_BYTES,
};
pub use diff::{default_module_impact, diff_impact, diff_kits, ChangeKind, KitDiff, ModuleChange, UpdateDiff};
pub use error::PnkError;
pub use guard::{is_forbidden_entry, validate_zero_game_data, validate_zero_game_data_entries};
pub use manifest::{
    parse_compat_report, parse_kit_manifest, AbiSpec, BuildEntry, BuildStatus, Capabilities, CompatConfidence,
    CompatFeatures, CompatInfo, CompatReport, CompatStatus, DeviceReport, EngineHold, GameEngine, GameSpec,
    IssueSeverity, KitManifest, KnownIssue, ModuleDigest, OverallCompat, ShaderResolutionMode, UpdateImpact,
};
pub use mncf::{read_trust_list, TrustList};
pub use trust::{
    evaluate_capabilities, kit_toml_digest, sign_kit_toml, verify_kit_signature, CapabilityDecision, CapabilityGate,
    KitVerification, TrustPolicy, TrustTier,
};

#[cfg(test)]
mod tests {
    use mncf::base64;
    use mncf::signature::{key_id, public_key};

    use super::*;

    #[test]
    fn write_and_open_container_enforces_offset0_and_second_sig() {
        let seed = [0x11u8; 32];
        let profile = b"key\tval\nheap_mb\t1024\n";
        let compat = br#"format = "pnk-compat/1"

[overall]
status = "playable"
confidence = "device-verified"
"#;
        let tree =
            canonical_tree_digest(&[("compat.toml", compat.as_slice()), ("profile/game.tsv", profile.as_slice())])
                .unwrap();
        let kit_toml = format!(
            "format = \"pnk/1\"\nid = \"peanuts/0100000000abc000\"\ntitle_id = \"0100000000ABC000\"\n\
             name = \"Format Test\"\nversion = \"1.0.0\"\n[abi]\ncore_api = 2\nmin_app = \"0.3.0\"\n\
             profile_schema = 7\nshader_chain = 1\n[game]\nprogram_id = \"0100000000ABC000\"\nengine = \"ue4\"\n\
             [capabilities]\n[modules]\ncompat = {{ sha256 = \"{}\", impact = \"meta\" }}\n\
             profile = {{ sha256 = \"{}\", impact = \"code\" }}\n",
            tree["compat"], tree["profile"]
        );
        let kit_sig = sign_kit_toml(&seed, kit_toml.as_bytes());

        let zip = write_container(kit_toml.as_bytes(), Some(&kit_sig), Some(compat), &[("profile/game.tsv", profile)])
            .unwrap();
        let container = open_container(&zip).unwrap();
        assert_eq!(container.kit_toml(), kit_toml.as_bytes());
        assert_eq!(container.kit_sig(), Some(kit_sig.as_slice()));
        assert_eq!(container.compat_toml(), Some(compat.as_slice()));
        assert_eq!(container.module_digests().unwrap(), tree);
    }

    #[test]
    fn zero_game_data_rejects_keys_and_containers() {
        for bad in ["profile/prod.keys", "mods/game.nsp", "readers/main.nso", "ux/cert.pem", "profile/title.keys"] {
            assert!(is_forbidden_entry(bad), "expected forbidden: {bad}");
            assert_eq!(validate_zero_game_data(bad).unwrap_err().code, "forbidden");
        }
        assert!(!is_forbidden_entry("profile/game.tsv"));
        assert!(validate_zero_game_data("display/screen.toml").is_ok());

        let err =
            write_container(b"format = \"pnk/1\"\n", None, None, &[("profile/prod.keys", b"secret")]).unwrap_err();
        assert_eq!(err.code, "forbidden");
    }

    #[test]
    fn trust_signing_verification_and_revocation() {
        let seed = [0x42u8; 32];
        let pubkey = public_key(&seed);
        let kid = key_id(&pubkey);
        let trust_toml = format!(
            "format = \"mncf-keys/1\"\n[[key]]\nname = \"Official\"\npublic = \"{}\"\nid = \"{}\"\n",
            base64::encode(&pubkey),
            kid
        );
        let official = read_trust_list(&trust_toml).unwrap();
        let policy = TrustPolicy::new(official, TrustList::default());

        let kit_toml = b"format = \"pnk/1\"\n";
        let sig = sign_kit_toml(&seed, kit_toml);
        let ver = verify_kit_signature(kit_toml, Some(&sig), &[], &policy).unwrap();
        assert_eq!(ver.tier, TrustTier::Official);
        assert_eq!(ver.signature.signers, ["Official"]);

        let mut revoked = TrustList::default();
        revoked.revoke(&kid);
        let revoked_policy = TrustPolicy::new(TrustList::default(), revoked);
        let err = verify_kit_signature(kit_toml, Some(&sig), &[], &revoked_policy).unwrap_err();
        assert_eq!(err.code, "revoked");
    }

    #[test]
    fn compat_info_telemetry_and_update_diff() {
        let compat_bytes = br#"format = "pnk-compat/1"
[overall]
status = "playable"
confidence = "device-verified"
[[device_reports]]
device = "Handheld"
game_version = "1.0.0"
status = "playable"
fps_avg = 60.0
temp_c_avg = 44.5
power_w_avg = 4.2
"#;
        let info: CompatInfo = parse_compat_report(compat_bytes).unwrap();
        assert_eq!(info.device_reports[0].power_w_avg, Some(4.2));

        let make_manifest = |sha_char: char| {
            let kit = format!(
                "format = \"pnk/1\"\nid = \"peanuts/0100000000abc000\"\ntitle_id = \"0100000000ABC000\"\n\
                 name = \"Diff Test\"\nversion = \"1.0.0\"\n[abi]\ncore_api = 2\nmin_app = \"0.3.0\"\n\
                 profile_schema = 7\nshader_chain = 1\n[game]\nprogram_id = \"0100000000ABC000\"\nengine = \"ue4\"\n\
                 [capabilities]\n[modules]\nprofile = {{ sha256 = \"{}\", impact = \"code\" }}\n\
                 seeds = {{ sha256 = \"{}\", impact = \"play\" }}\n",
                "0".repeat(64),
                sha_char.to_string().repeat(64),
            );
            parse_kit_manifest(kit.as_bytes()).unwrap()
        };
        let old = make_manifest('a');
        let new = make_manifest('b');
        let diff: UpdateDiff = diff_kits(&old, &new);
        assert_eq!(diff.impact, UpdateImpact::Play);
        assert_eq!(diff.changes.len(), 1);
    }
}
