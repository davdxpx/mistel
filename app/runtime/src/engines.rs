//! Universal recompilation engine catalog and status inspection.
//!
//! Mistel treats every target runtime or recompilation backend as a pluggable adapter rather than
//! hardcoding one runtime across the UI.

use std::path::Path;

use mistel_core::recomp::{list_engines as core_list_engines, load_recomp_env, EngineDescriptor};
use serde::{Deserialize, Serialize};

/// How a target engine runs test builds during the Device Lab phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LabKind {
    AndroidAdb,
    LocalProcess,
}

/// Availability status of a cataloged engine adapter in Mistel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EngineSupport {
    Ready,
    Preview,
}

/// High-level catalog entry for a supported or planned recompilation engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineEntry {
    pub id: String,
    pub name: String,
    pub source_platform: String,
    pub target_platform: String,
    pub artifact_format: String,
    pub input_formats: Vec<String>,
    pub lab_kind: LabKind,
    pub requires_keys: bool,
    pub support: EngineSupport,
    pub connected: bool,
    pub active: bool,
    pub local_path: Option<String>,
    pub summary: String,
}

/// Returns the universal engine catalog merged with current local connection state from
/// `recomp-env.toml`.
pub fn list_engines(config_dir: &Path) -> Vec<EngineEntry> {
    let env = load_recomp_env(config_dir).unwrap_or_default();
    let descriptors = core_list_engines(&env, &config_dir.join("engines"));
    let active_id = env.active_engine.as_deref();

    let peanuts_desc: Option<EngineDescriptor> =
        descriptors.into_iter().find(|e| e.id == "peanuts");

    let peanuts_connected = peanuts_desc.as_ref().is_some_and(|e| e.connected);
    let peanuts_path = peanuts_desc.and_then(|e| e.local_path);
    let peanuts_active = active_id == Some("peanuts");

    let custom_path = env.engines.get("generic-recomp").cloned();

    vec![
        EngineEntry {
            id: "peanuts".to_string(),
            name: "Peanuts Native".to_string(),
            source_platform: "Switch".to_string(),
            target_platform: "Android".to_string(),
            artifact_format: ".pnk".to_string(),
            input_formats: vec![
                ".nsp".into(),
                ".xci".into(),
                ".nsz".into(),
                ".xcz".into(),
                ".nup".into(),
            ],
            lab_kind: LabKind::AndroidAdb,
            requires_keys: true,
            support: EngineSupport::Ready,
            connected: peanuts_connected,
            active: peanuts_active,
            local_path: peanuts_path,
            summary:
                "Switch-to-Android native compatibility runtime with .pnk kits and ADB testing."
                    .to_string(),
        },
        EngineEntry {
            id: "n64recomp".to_string(),
            name: "N64Recomp".to_string(),
            source_platform: "Nintendo 64".to_string(),
            target_platform: "Windows / Linux".to_string(),
            artifact_format: ".mncf / .mnmf".to_string(),
            input_formats: vec![".z64".into(), ".n64".into(), ".toml".into()],
            lab_kind: LabKind::LocalProcess,
            requires_keys: false,
            support: EngineSupport::Preview,
            connected: env
                .engines
                .get("n64recomp")
                .is_some_and(|p| Path::new(p).is_dir()),
            active: active_id == Some("n64recomp"),
            local_path: env.engines.get("n64recomp").cloned(),
            summary: "Static N64-to-C recompilation target with local PC runner diagnostics."
                .to_string(),
        },
        EngineEntry {
            id: "xenonrecomp".to_string(),
            name: "XenonRecomp".to_string(),
            source_platform: "Xbox 360".to_string(),
            target_platform: "Windows / Linux".to_string(),
            artifact_format: ".mncf / .mnmf".to_string(),
            input_formats: vec![".xex".into(), ".iso".into(), ".toml".into()],
            lab_kind: LabKind::LocalProcess,
            requires_keys: false,
            support: EngineSupport::Preview,
            connected: env
                .engines
                .get("xenonrecomp")
                .is_some_and(|p| Path::new(p).is_dir()),
            active: active_id == Some("xenonrecomp"),
            local_path: env.engines.get("xenonrecomp").cloned(),
            summary: "PowerPC Xbox 360 recompilation target for native PC builds and patches."
                .to_string(),
        },
        EngineEntry {
            id: "generic-recomp".to_string(),
            name: "Custom Local Recomp".to_string(),
            source_platform: "Any".to_string(),
            target_platform: "PC / Handheld".to_string(),
            artifact_format: ".mncf / .mnmf".to_string(),
            input_formats: vec![
                "Folder".into(),
                ".elf".into(),
                ".exe".into(),
                ".mncf".into(),
            ],
            lab_kind: LabKind::LocalProcess,
            requires_keys: false,
            support: EngineSupport::Ready,
            connected: custom_path
                .as_deref()
                .is_some_and(|p| Path::new(p).is_dir()),
            active: active_id == Some("generic-recomp"),
            local_path: custom_path,
            summary:
                "Universal workspace for local PC recompilations, binary patches, and .mncf cheats."
                    .to_string(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_includes_universal_engines_with_clean_metadata() {
        let dir = std::env::temp_dir().join(format!("mistel-engines-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let engines = list_engines(&dir);
        assert!(engines.len() >= 4);
        assert!(engines.iter().any(|e| e.id == "peanuts" && e.requires_keys));
        assert!(engines
            .iter()
            .any(|e| e.id == "n64recomp" && !e.requires_keys));
        assert!(engines
            .iter()
            .any(|e| e.id == "xenonrecomp" && !e.requires_keys));
        assert!(engines.iter().any(|e| e.id == "generic-recomp"));
    }
}
