//! Peanuts Native (`.pnk`, `pnk/1`) target adapter implementing [`TargetExporter`] and [`TargetVerifier`].

use std::path::Path;

use mncf::signature::TrustList;
use serde_json::json;

use crate::error::Result;
use crate::kit_export::{export_peanuts_kit, export_signed_peanuts_kit_with_cert, ExportOptions, KitExportReport};
use crate::kit_verify::{verify_kit_bytes, verify_kit_bytes_with_policy, KitVerifyReport};
use crate::project::validate_project_tree;
use crate::targets::{
    ArtifactIdentity, TargetExporter, TargetInfo, TargetVerifier, UniversalExportReport, UniversalVerifyReport,
};

/// Peanuts Native `.pnk` target adapter.
pub struct PeanutsTarget;

impl PeanutsTarget {
    pub fn target_info() -> TargetInfo {
        TargetInfo {
            id: "peanuts".to_string(),
            name: "Peanuts Native Kit".to_string(),
            extension: "pnk".to_string(),
            domain: "kit".to_string(),
            description: "Peanuts Native runtime kit archive (pnk/1)".to_string(),
            can_export: true,
            can_verify: true,
        }
    }

    /// Exports and signs a `.pnk` kit archive using one or more Ed25519 private seeds.
    pub fn export_signed(
        project_dir: &Path,
        output_path: &Path,
        dry_run: bool,
        seeds: &[[u8; 32]],
        trust: Option<&TrustList>,
    ) -> Result<UniversalExportReport> {
        Self::export_signed_with_cert(project_dir, output_path, dry_run, seeds, trust, None)
    }

    /// Exports and signs a `.pnk` kit archive with an optional inline `kit.cert` delegation certificate.
    pub fn export_signed_with_cert(
        project_dir: &Path,
        output_path: &Path,
        dry_run: bool,
        seeds: &[[u8; 32]],
        trust: Option<&TrustList>,
        cert_bytes: Option<&[u8]>,
    ) -> Result<UniversalExportReport> {
        let tree = validate_project_tree(project_dir)?;
        let project_format = tree.project.source_format.as_str().to_string();
        let rep = export_signed_peanuts_kit_with_cert(
            project_dir,
            output_path,
            ExportOptions { dry_run },
            seeds,
            trust,
            cert_bytes,
        )?;
        Ok(kit_export_to_universal(rep, project_format))
    }

    /// Verifies `.pnk` bytes using a full 3-tier [`pnk::TrustPolicy`] (including root keys, revocations, and date).
    pub fn verify_with_policy(
        bytes: &[u8],
        dump_dir: Option<&Path>,
        policy: &pnk::TrustPolicy,
    ) -> Result<UniversalVerifyReport> {
        let rep = verify_kit_bytes_with_policy(bytes, dump_dir, policy)?;
        Ok(kit_report_to_universal(&rep))
    }
}

fn kit_export_to_universal(rep: KitExportReport, project_format: String) -> UniversalExportReport {
    let verify_report = kit_report_to_universal(&rep.verification);
    UniversalExportReport {
        ok: rep.ok,
        target_id: "peanuts".to_string(),
        extension: "pnk".to_string(),
        project_format,
        project_dir: rep.project_dir,
        output_path: rep.output_path,
        dry_run: rep.dry_run,
        written: rep.written,
        signed: rep.signed,
        archive_bytes: rep.archive_bytes,
        entry_count: rep.entry_count,
        verify_report,
        details: json!({
            "modules": rep.modules,
        }),
    }
}

pub fn kit_report_to_universal(report: &KitVerifyReport) -> UniversalVerifyReport {
    UniversalVerifyReport {
        ok: report.ok,
        artifact_kind: "pnk".to_string(),
        target_id: "peanuts".to_string(),
        identity: ArtifactIdentity {
            format: report.identity.format.clone(),
            id: report.identity.id.clone(),
            title_id: report.identity.title_id.clone(),
            name: report.identity.name.clone(),
            version: report.identity.version.clone(),
            authors: report.identity.authors.clone(),
            license: report.identity.license.clone(),
            source: report.identity.source.clone(),
            summary: report.identity.summary.clone(),
        },
        trust_tier: report.trust_tier.clone(),
        capabilities: report.capabilities.clone(),
        details: json!({
            "container": report.container,
            "abi": report.abi,
            "game": report.game,
            "capabilityGates": report.capability_gates,
            "builds": report.builds,
            "modules": report.modules,
            "signature": report.signature,
            "compat": report.compat,
            "patches": report.patches,
            "dumpMatch": report.dump_match,
            "buildResolution": report.build_resolution,
        }),
        warnings: report.warnings.clone(),
        errors: report.errors.clone(),
    }
}

impl TargetExporter for PeanutsTarget {
    fn info(&self) -> TargetInfo {
        Self::target_info()
    }

    fn export(&self, project_dir: &Path, output_path: &Path, dry_run: bool) -> Result<UniversalExportReport> {
        let tree = validate_project_tree(project_dir)?;
        let project_format = tree.project.source_format.as_str().to_string();
        let rep = export_peanuts_kit(project_dir, output_path, ExportOptions { dry_run })?;
        Ok(kit_export_to_universal(rep, project_format))
    }
}

impl TargetVerifier for PeanutsTarget {
    fn info(&self) -> TargetInfo {
        Self::target_info()
    }

    fn can_verify_bytes(&self, path: &Path, _bytes: &[u8]) -> bool {
        path.extension().and_then(|e| e.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("pnk"))
    }

    fn verify_bytes(
        &self,
        bytes: &[u8],
        dump_dir: Option<&Path>,
        trust: Option<&TrustList>,
    ) -> Result<UniversalVerifyReport> {
        let rep = verify_kit_bytes(bytes, dump_dir, trust)?;
        Ok(kit_report_to_universal(&rep))
    }

    fn verify_bytes_with_policy(
        &self,
        bytes: &[u8],
        dump_dir: Option<&Path>,
        policy: &pnk::TrustPolicy,
    ) -> Result<UniversalVerifyReport> {
        Self::verify_with_policy(bytes, dump_dir, policy)
    }
}
