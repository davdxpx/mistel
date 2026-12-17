//! Pluggable target exporter and verifier registry for Mistel (`peanuts`, `mnmf`, `mncf`).

pub mod mnmf;
pub mod peanuts;

use std::collections::BTreeMap;
use std::path::Path;

use mncf::signature::TrustList;
use mncf::value::Value;
use mncf::zip::Archive;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::dump::inspect_dump;
use crate::error::{read, Error, Result};
use crate::project::MAX_ARCHIVE_BYTES;

/// Metadata describing a registered Mistel target adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetInfo {
    pub id: String,
    pub name: String,
    pub extension: String,
    /// Ecosystem domain: `"kit"` (game profiles), `"mod"` (`.mnmf`), or `"cheat"` (`.mncf`).
    pub domain: String,
    pub description: String,
    pub can_export: bool,
    pub can_verify: bool,
}

/// Unified artifact identity across `.pnk`, `.mnmf`, and `.mncf`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactIdentity {
    pub format: Option<String>,
    pub id: Option<String>,
    pub title_id: Option<String>,
    pub name: Option<String>,
    pub version: Option<String>,
    pub authors: Vec<String>,
    pub license: Option<String>,
    pub source: Option<String>,
    pub summary: Option<String>,
}

/// Unified verification result returned by every [`TargetVerifier`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalVerifyReport {
    pub ok: bool,
    pub artifact_kind: String,
    pub target_id: String,
    pub identity: ArtifactIdentity,
    pub trust_tier: String,
    pub capabilities: BTreeMap<String, bool>,
    pub details: serde_json::Value,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

/// Unified export result returned by every [`TargetExporter`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniversalExportReport {
    pub ok: bool,
    pub target_id: String,
    pub extension: String,
    pub project_format: String,
    pub project_dir: String,
    pub output_path: String,
    pub dry_run: bool,
    pub written: bool,
    pub signed: bool,
    pub archive_bytes: usize,
    pub entry_count: usize,
    pub verify_report: UniversalVerifyReport,
    pub details: serde_json::Value,
}

/// Adapter trait for exporting a `MistelProject` into a target artifact.
pub trait TargetExporter: Send + Sync {
    fn info(&self) -> TargetInfo;
    fn export(&self, project_dir: &Path, output_path: &Path, dry_run: bool) -> Result<UniversalExportReport>;
}

/// Adapter trait for verifying an untrusted target artifact.
pub trait TargetVerifier: Send + Sync {
    fn info(&self) -> TargetInfo;
    fn can_verify_bytes(&self, path: &Path, bytes: &[u8]) -> bool;
    fn verify_bytes(
        &self,
        bytes: &[u8],
        dump_dir: Option<&Path>,
        trust: Option<&TrustList>,
    ) -> Result<UniversalVerifyReport>;

    /// Verifies artifact bytes using a full 3-tier [`pnk::TrustPolicy`] (including root keys, revocations, and date).
    fn verify_bytes_with_policy(
        &self,
        bytes: &[u8],
        dump_dir: Option<&Path>,
        policy: &pnk::TrustPolicy,
    ) -> Result<UniversalVerifyReport> {
        self.verify_bytes(bytes, dump_dir, Some(&policy.trusted))
    }
}

/// Built-in verifier for universal `.mncf` (`mncf/1`) cheat files.
pub struct MncfVerifier;

impl MncfVerifier {
    pub fn target_info() -> TargetInfo {
        TargetInfo {
            id: "mncf".to_string(),
            name: "Mistel Native Cheat Format".to_string(),
            extension: "mncf".to_string(),
            domain: "cheat".to_string(),
            description: "Universal runtime-agnostic cheat files (mncf/1)".to_string(),
            can_export: false,
            can_verify: true,
        }
    }
}

fn looks_like_mncf_toml(bytes: &[u8]) -> bool {
    let Ok(text) = mncf::decode(bytes) else {
        return false;
    };
    let Ok(doc) = mncf::parse_toml(&text) else {
        return false;
    };
    doc.first_key() == Some("format") && doc.get("format").and_then(Value::as_str) == Some("mncf/1")
}

impl TargetVerifier for MncfVerifier {
    fn info(&self) -> TargetInfo {
        Self::target_info()
    }

    fn can_verify_bytes(&self, path: &Path, bytes: &[u8]) -> bool {
        if bytes.starts_with(b"PK\x03\x04") {
            return false;
        }
        looks_like_mncf_toml(bytes)
            || path.extension().and_then(|e| e.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("mncf"))
    }

    fn verify_bytes(
        &self,
        bytes: &[u8],
        dump_dir: Option<&Path>,
        trust: Option<&TrustList>,
    ) -> Result<UniversalVerifyReport> {
        let parsed = match mncf::load(bytes, trust) {
            Ok(f) => f,
            Err(e) => {
                return Ok(UniversalVerifyReport {
                    ok: false,
                    artifact_kind: "mncf".to_string(),
                    target_id: "mncf".to_string(),
                    identity: ArtifactIdentity::default(),
                    trust_tier: "invalid".to_string(),
                    capabilities: BTreeMap::new(),
                    details: json!({ "bytes": bytes.len() }),
                    warnings: Vec::new(),
                    errors: vec![e.to_string()],
                });
            }
        };

        let mut errors = Vec::new();
        let mut warnings = parsed.warnings.clone();
        for cheat in &parsed.cheats {
            if let Some(problem) = &cheat.problem {
                errors.push(format!("{}: {problem}", cheat.id));
            }
        }

        let trust_tier = match parsed.signature.result.as_str() {
            "verified" => "trusted_creator".to_string(),
            "unsigned" => "local_unsigned".to_string(),
            other => other.to_string(),
        };

        let mut dump_match = serde_json::Value::Null;
        if let Some(dump_path) = dump_dir {
            let dump = inspect_dump(dump_path)?;
            let title_id_matches = dump.title_id.as_deref().map(|tid| tid.eq_ignore_ascii_case(&parsed.game_id));
            if title_id_matches == Some(false) {
                errors.push(format!(
                    "dump title ID {} does not match .mncf game.id {}",
                    dump.title_id.as_deref().unwrap_or("unknown"),
                    parsed.game_id
                ));
            }
            if dump.main_build_id_16.is_none() && !parsed.builds.is_empty() {
                warnings.push("dump has no readable main NSO build ID to compare against [builds]".to_string());
            }
            dump_match = json!({
                "dumpPath": dump_path.display().to_string(),
                "dumpTitleId": dump.title_id,
                "titleIdMatches": title_id_matches,
                "dumpMainBuildId": dump.main_build_id_16.or(dump.main_build_id_32),
            });
        }

        Ok(UniversalVerifyReport {
            ok: errors.is_empty(),
            artifact_kind: "mncf".to_string(),
            target_id: "mncf".to_string(),
            identity: ArtifactIdentity {
                format: Some("mncf/1".to_string()),
                id: parsed.id.clone(),
                title_id: Some(parsed.game_id.to_uppercase()),
                name: Some(parsed.name.clone()),
                version: parsed.file_version.clone(),
                authors: parsed.authors.clone(),
                license: None,
                source: None,
                summary: parsed.about.clone(),
            },
            trust_tier,
            capabilities: BTreeMap::new(),
            details: json!({
                "bytes": bytes.len(),
                "platform": parsed.platform.name,
                "cheatCount": parsed.cheats.len(),
                "buildCount": parsed.builds.len(),
                "presetCount": parsed.presets.len(),
                "signature": {
                    "result": parsed.signature.result,
                    "signers": parsed.signature.signers,
                },
                "dumpMatch": dump_match,
            }),
            warnings,
            errors,
        })
    }
}

/// Registry of Mistel target exporters and verifiers.
pub struct TargetRegistry {
    exporters: Vec<Box<dyn TargetExporter>>,
    verifiers: Vec<Box<dyn TargetVerifier>>,
}

impl Default for TargetRegistry {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl TargetRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self { exporters: Vec::new(), verifiers: Vec::new() }
    }

    /// Creates the default Mistel registry with `peanuts`, `mnmf`, and `mncf`.
    pub fn with_defaults() -> Self {
        let mut reg = Self::new();
        reg.register_exporter(Box::new(peanuts::PeanutsTarget));
        reg.register_verifier(Box::new(peanuts::PeanutsTarget));
        reg.register_exporter(Box::new(mnmf::MnmfTarget));
        reg.register_verifier(Box::new(mnmf::MnmfTarget));
        reg.register_verifier(Box::new(MncfVerifier));
        reg
    }

    pub fn register_exporter(&mut self, exporter: Box<dyn TargetExporter>) {
        self.exporters.push(exporter);
    }

    pub fn register_verifier(&mut self, verifier: Box<dyn TargetVerifier>) {
        self.verifiers.push(verifier);
    }

    /// Lists all registered targets with export and verification capabilities.
    pub fn list_targets(&self) -> Vec<TargetInfo> {
        let mut by_id: BTreeMap<String, TargetInfo> = BTreeMap::new();
        let mut order: Vec<String> = Vec::new();

        for exp in &self.exporters {
            let info = exp.info();
            if !by_id.contains_key(&info.id) {
                order.push(info.id.clone());
            }
            by_id.insert(info.id.clone(), info);
        }
        for ver in &self.verifiers {
            let info = ver.info();
            if let Some(existing) = by_id.get_mut(&info.id) {
                existing.can_verify |= info.can_verify;
                existing.can_export |= info.can_export;
            } else {
                order.push(info.id.clone());
                by_id.insert(info.id.clone(), info);
            }
        }

        order.into_iter().filter_map(|id| by_id.remove(&id)).collect()
    }

    /// Exports a Mistel project directory to the named target (`peanuts`, `mnmf`, ...).
    pub fn export(
        &self,
        target_id: &str,
        project_dir: &Path,
        output_path: &Path,
        dry_run: bool,
    ) -> Result<UniversalExportReport> {
        let norm = target_id.trim().to_ascii_lowercase();
        let exporter = self
            .exporters
            .iter()
            .find(|e| e.info().id == norm)
            .ok_or_else(|| Error::Value(format!("unknown export target {target_id:?}")))?;
        exporter.export(project_dir, output_path, dry_run)
    }

    fn read_checked_artifact(path: &Path) -> Result<Vec<u8>> {
        let meta = std::fs::metadata(path).map_err(|e| crate::error::io_error(path, &e))?;
        if meta.len() > MAX_ARCHIVE_BYTES as u64 {
            return Err(Error::Value(format!(
                "{} exceeds the {} byte maximum artifact size",
                path.display(),
                MAX_ARCHIVE_BYTES
            )));
        }
        read(path)
    }

    fn select_verifier(&self, path_hint: &Path, bytes: &[u8]) -> Result<&dyn TargetVerifier> {
        // Inspect ZIP entry layout first so renamed archives still route by manifest entry.
        if bytes.starts_with(b"PK\x03\x04") {
            if let Ok(arch) = Archive::open(bytes) {
                if let Some(first) = arch.entries.first() {
                    if first.name == "kit.toml" {
                        if let Some(v) = self.verifiers.iter().find(|v| v.info().id == "peanuts") {
                            return Ok(v.as_ref());
                        }
                    } else if first.name == "mod.toml" {
                        if let Some(v) = self.verifiers.iter().find(|v| v.info().id == "mnmf") {
                            return Ok(v.as_ref());
                        }
                    }
                }
                if arch.entries.iter().any(|e| e.name == "kit.toml") {
                    if let Some(v) = self.verifiers.iter().find(|v| v.info().id == "peanuts") {
                        return Ok(v.as_ref());
                    }
                }
                if arch.entries.iter().any(|e| e.name == "mod.toml") {
                    if let Some(v) = self.verifiers.iter().find(|v| v.info().id == "mnmf") {
                        return Ok(v.as_ref());
                    }
                }
            }
        }

        if let Some(verifier) = self.verifiers.iter().find(|v| v.can_verify_bytes(path_hint, bytes)) {
            return Ok(verifier.as_ref());
        }

        Err(Error::Value(format!(
            "unrecognized Mistel artifact format for {} (expected .pnk, .mnmf, or .mncf)",
            path_hint.display()
        )))
    }

    /// Inspects an artifact file on disk, selects the matching verifier, and verifies it.
    pub fn verify_artifact(
        &self,
        path: &Path,
        dump_dir: Option<&Path>,
        trust: Option<&TrustList>,
    ) -> Result<UniversalVerifyReport> {
        let bytes = Self::read_checked_artifact(path)?;
        self.verify_artifact_bytes(path, &bytes, dump_dir, trust)
    }

    /// Inspects an artifact file on disk and verifies it using a full [`pnk::TrustPolicy`].
    pub fn verify_artifact_with_policy(
        &self,
        path: &Path,
        dump_dir: Option<&Path>,
        policy: &pnk::TrustPolicy,
    ) -> Result<UniversalVerifyReport> {
        let bytes = Self::read_checked_artifact(path)?;
        self.verify_artifact_bytes_with_policy(path, &bytes, dump_dir, policy)
    }

    /// Inspects artifact bytes in memory, selects the matching verifier, and verifies them.
    pub fn verify_artifact_bytes(
        &self,
        path_hint: &Path,
        bytes: &[u8],
        dump_dir: Option<&Path>,
        trust: Option<&TrustList>,
    ) -> Result<UniversalVerifyReport> {
        self.select_verifier(path_hint, bytes)?.verify_bytes(bytes, dump_dir, trust)
    }

    /// Inspects artifact bytes in memory and verifies them using a full [`pnk::TrustPolicy`].
    pub fn verify_artifact_bytes_with_policy(
        &self,
        path_hint: &Path,
        bytes: &[u8],
        dump_dir: Option<&Path>,
        policy: &pnk::TrustPolicy,
    ) -> Result<UniversalVerifyReport> {
        self.select_verifier(path_hint, bytes)?.verify_bytes_with_policy(bytes, dump_dir, policy)
    }
}

/// Verifies an artifact (`.pnk`, `.mnmf`, or `.mncf`) using the default [`TargetRegistry`].
pub fn verify_artifact(
    path: &Path,
    dump_dir: Option<&Path>,
    trust: Option<&TrustList>,
) -> Result<UniversalVerifyReport> {
    TargetRegistry::with_defaults().verify_artifact(path, dump_dir, trust)
}

/// Verifies an artifact (`.pnk`, `.mnmf`, or `.mncf`) using the default [`TargetRegistry`] and a [`pnk::TrustPolicy`].
pub fn verify_artifact_with_policy(
    path: &Path,
    dump_dir: Option<&Path>,
    policy: &pnk::TrustPolicy,
) -> Result<UniversalVerifyReport> {
    TargetRegistry::with_defaults().verify_artifact_with_policy(path, dump_dir, policy)
}

/// Verifies an artifact (`.pnk`, `.mnmf`, or `.mncf`) using [`crate::kit_verify::VerifyOptions`].
pub fn verify_artifact_with_options(
    path: &Path,
    opts: &crate::kit_verify::VerifyOptions<'_>,
) -> Result<UniversalVerifyReport> {
    let policy = crate::kit_verify::build_trust_policy(opts);
    verify_artifact_with_policy(path, opts.dump_dir, &policy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "mistel-targets-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write_file(path: &Path, content: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }

    fn create_universal_project(project: &Path) {
        write_file(
            &project.join("mistel.toml"),
            br#"format = "mistel-project/1"
id = "example/0100000000abc000"
title_id = "0100000000ABC000"
name = "Universal Quest"
version = "1.0.0"
authors = ["tester"]
license = "MIT"
summary = "Single universal project exported to multiple targets."

[game]
platform = "switch"
program_id = "0100000000ABC000"
engine = "ue4"
category = "action"
romfs_marker = "Example/Content/Paks/Example-Switch.pak"

[builds."1.0.2"]
main = "A1B2C3D4E5F6071899AABBCCDDEEFF00"
status = "verified"
shaders = "base"

[capabilities]
runtime_tuning = true
typed_patches = true
raw_code_cuts = false
content_recipes = true
native_screen_fill = true
custom_readers = false
anchors = false

[targets.peanuts]
core_api = 2
min_app = "0.3.0"
profile_schema = 8
shader_chain = 2

[targets.mnmf]
kinds = ["ui", "text"]
part_id = "online-labels"
part_name = "Online Labels"
"#,
        );
        write_file(
            &project.join("compat.toml"),
            br#"format = "pnk-compat/1"

[overall]
status = "playable"
confidence = "device-verified"
tested_versions = ["1.0.2"]
recommended_version = "1.0.2"
summary = "Runs cleanly in synthetic test."
"#,
        );
        write_file(&project.join("profile/game.tsv"), b"title\t0100000000ABC000\nengine\tue4\n");
        write_file(
            &project.join("profile/patches.toml"),
            br#"format = "patch-ops/1"

[[op]]
id = "fps-interval"
op = "fps_interval"
site = 0x1040
expect = "1F 20 03 D5"
mode = "from_target_fps"
"#,
        );
        write_file(&project.join("shaders/base/shader_map.tsv"), b"hash\tname\n0123456789abcdef\tbase_vs\n");
        write_file(
            &project.join("display/screen.toml"),
            br#"format = "pnk-display/1"

[support]
min_aspect = 1.0
max_aspect = 2.4
modes = ["native_fill", "16:9"]
grade = "full"
"#,
        );
        write_file(
            &project.join("content/online.toml"),
            br#"format = "mistel-content-patch/1"

[[patch]]
id = "online-label"
kind = "msbt"
target = "romfs:UI/Common.msbt"
expect_format = "msbt"

[patch.entries]
"1042" = { en = "Community Online" }
"#,
        );
    }

    #[test]
    fn single_universal_project_exports_to_peanuts_and_mnmf_and_verifies_all_formats() {
        let root = temp_dir("multi-target");
        let project = root.join("universal-project");
        create_universal_project(&project);

        let reg = TargetRegistry::with_defaults();
        let listed = reg.list_targets();
        let ids: Vec<&str> = listed.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["peanuts", "mnmf", "mncf"]);

        let pnk_out = root.join("universal.pnk");
        let mnmf_out = root.join("universal.mnmf");

        let pnk_exp = reg.export("peanuts", &project, &pnk_out, false).unwrap();
        assert!(pnk_exp.ok && pnk_exp.written && !pnk_exp.signed);
        assert_eq!(pnk_exp.target_id, "peanuts");
        assert_eq!(pnk_exp.project_format, "mistel-project/1");

        let mnmf_exp = reg.export("mnmf", &project, &mnmf_out, false).unwrap();
        assert!(mnmf_exp.ok && mnmf_exp.written && !mnmf_exp.signed);
        assert_eq!(mnmf_exp.target_id, "mnmf");
        assert_eq!(mnmf_exp.project_format, "mistel-project/1");

        // Verify .pnk, .mnmf, and .mncf through verify_artifact
        let v_pnk = verify_artifact(&pnk_out, None, None).unwrap();
        assert!(v_pnk.ok, "pnk errors: {:?}", v_pnk.errors);
        assert_eq!(v_pnk.artifact_kind, "pnk");
        assert_eq!(v_pnk.identity.title_id.as_deref(), Some("0100000000ABC000"));

        let v_mnmf = verify_artifact(&mnmf_out, None, None).unwrap();
        assert!(v_mnmf.ok, "mnmf errors: {:?}", v_mnmf.errors);
        assert_eq!(v_mnmf.artifact_kind, "mnmf");
        assert_eq!(v_mnmf.identity.format.as_deref(), Some("mnmf/1"));
        assert_eq!(v_mnmf.identity.title_id.as_deref(), Some("0100000000ABC000"));
        assert_eq!(v_mnmf.details["container"]["modTomlOffsetZero"], true);
        assert_eq!(v_mnmf.details["kinds"], json!(["ui", "text"]));

        let mncf_path = root.join("universal.mncf");
        write_file(
            &mncf_path,
            br#"format = "mncf/1"
name = "Synthetic Cheats"

[game]
platform = "switch"
id = "0100000000ABC000"

[[cheat]]
id = "coins"
name = "Coins"

[[cheat.write]]
at = { region = "heap", offset = 0x0 }
type = "u32"
value = 999
"#,
        );
        let v_mncf = verify_artifact(&mncf_path, None, None).unwrap();
        assert!(v_mncf.ok, "mncf errors: {:?}", v_mncf.errors);
        assert_eq!(v_mncf.artifact_kind, "mncf");
        assert_eq!(v_mncf.identity.title_id.as_deref(), Some("0100000000ABC000"));

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn mnmf_export_does_not_require_peanuts_profile_or_shaders() {
        let root = temp_dir("mnmf-only");
        let project = root.join("mod-project");
        write_file(
            &project.join("mistel.toml"),
            br#"format = "mistel-project/1"
id = "example/mod-only"
title_id = "0100000000ABC000"
name = "Mod Only"
version = "0.2.0"

[game]
platform = "switch"
engine = "custom"

[capabilities]
content_recipes = true

[targets.mnmf]
kinds = ["text"]
"#,
        );
        write_file(
            &project.join("content/text.toml"),
            br#"format = "mistel-content-patch/1"

[[patch]]
id = "label"
kind = "msbt"
target = "romfs:UI/Common.msbt"
expect_format = "msbt"
"#,
        );

        let out_mnmf = root.join("mod-only.mnmf");
        let reg = TargetRegistry::with_defaults();
        let exp = reg.export("mnmf", &project, &out_mnmf, false).unwrap();
        assert!(exp.ok);
        let ver = verify_artifact(&out_mnmf, None, None).unwrap();
        assert!(ver.ok, "errors: {:?}", ver.errors);

        // Peanuts export rejects missing profile/ cleanly.
        assert!(reg.export("peanuts", &project, &root.join("fail.pnk"), true).is_err());

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rejects_tampered_mnmf_and_zero_game_data_across_targets() {
        let root = temp_dir("tamper-and-zero");
        let project = root.join("proj");
        create_universal_project(&project);

        let reg = TargetRegistry::with_defaults();
        let mnmf_out = root.join("clean.mnmf");
        reg.export("mnmf", &project, &mnmf_out, false).unwrap();

        // Tamper content/online.toml inside .mnmf without updating files.tsv
        let raw = std::fs::read(&mnmf_out).unwrap();
        let arch = Archive::open(&raw).unwrap();
        let mut modified_entries: Vec<(String, Vec<u8>)> = Vec::new();
        for e in &arch.entries {
            let mut data = arch.read(e, MAX_ARCHIVE_BYTES).unwrap();
            if e.name == "content/online.toml" {
                data.extend_from_slice(b"\n# tampered\n");
            }
            modified_entries.push((e.name.clone(), data));
        }
        let refs: Vec<(&str, &[u8])> = modified_entries.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        let tampered_bytes = mncf::zip::write_stored(&refs);
        let tampered_mnmf = root.join("tampered.mnmf");
        write_file(&tampered_mnmf, &tampered_bytes);

        let bad_rep = verify_artifact(&tampered_mnmf, None, None).unwrap();
        assert!(!bad_rep.ok);
        assert!(bad_rep.errors.iter().any(|e| e.contains("SHA-256 mismatch")));

        // Zero-game-data refuses .nso / .keys across both peanuts and mnmf
        for bad in ["content/main.nso", "content/prod.keys"] {
            let bad_proj = root.join("bad-proj");
            let _ = std::fs::remove_dir_all(&bad_proj);
            create_universal_project(&bad_proj);
            write_file(&bad_proj.join(bad), b"forbidden");
            for target in ["peanuts", "mnmf"] {
                let err = reg.export(target, &bad_proj, &root.join(format!("out.{target}")), false).unwrap_err();
                assert!(err.to_string().contains("forbidden"), "target={target}: {err}");
            }
        }

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn target_domains_separate_kits_mods_and_cheats_and_mnmf_excludes_kit_layers() {
        let reg = TargetRegistry::with_defaults();
        let listed = reg.list_targets();
        let domains: BTreeMap<&str, &str> = listed.iter().map(|t| (t.id.as_str(), t.domain.as_str())).collect();
        assert_eq!(domains.get("peanuts"), Some(&"kit"));
        assert_eq!(domains.get("mnmf"), Some(&"mod"));
        assert_eq!(domains.get("mncf"), Some(&"cheat"));

        let root = temp_dir("domain-sep");
        let project = root.join("proj");
        write_file(
            &project.join("mistel.toml"),
            br#"format = "mistel-project/1"
id = "peanuts/0100000000abc000"
title_id = "0100000000ABC000"
name = "Domain Separation Demo"
version = "1.0.0"

[game]
platform = "switch"
engine = "ue4"

[capabilities]
typed_patches = true
content_recipes = true
"#,
        );
        write_file(&project.join("profile/game.tsv"), b"title\t0100000000ABC000\nengine\tue4\n");
        write_file(
            &project.join("content/kit_only.toml"),
            br#"format = "mistel-content-patch/1"
layer = "kit_content"

[[patch]]
id = "kit-only-label"
kind = "msbt"
target = "romfs:UI/Common.msbt"
expect_format = "msbt"
"#,
        );
        write_file(
            &project.join("content/mod_custom.toml"),
            br#"format = "mistel-content-patch/1"
layer = "mod"

[[patch]]
id = "mod-label"
kind = "msbt"
target = "romfs:UI/Common.msbt"
expect_format = "msbt"
"#,
        );

        let mnmf_out = root.join("mod.mnmf");
        let exp = reg.export("mnmf", &project, &mnmf_out, false).unwrap();
        assert!(exp.ok);
        let rep = verify_artifact(&mnmf_out, None, None).unwrap();
        assert_eq!(rep.identity.id.as_deref(), Some("mod/0100000000abc000"));
        assert!(rep.capabilities.is_empty(), "kit capabilities must not leak into mod.toml");
        let raw = std::fs::read(&mnmf_out).unwrap();
        let arch = Archive::open(&raw).unwrap();
        let names: Vec<&str> = arch.entries.iter().map(|e| e.name.as_str()).collect();
        assert!(!names.contains(&"content/kit_only.toml"));
        assert!(names.contains(&"content/mod_custom.toml"));

        std::fs::remove_dir_all(&root).unwrap();
    }
}
