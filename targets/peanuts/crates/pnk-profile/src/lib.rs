//! Runtime configuration (`pnk-runtime/1`), ABI specifications, and multi-version build resolution for `.pnk` kits.

#![deny(unsafe_code)]

pub mod resolve;
pub mod runtime;

pub use pnk_format::{AbiSpec, BuildEntry, BuildStatus, EngineHold, ShaderResolutionMode};
pub use resolve::{resolve_build_in, BuildMatchKind, BuildResolution, BuildResolver, ResolvedBuild, ShaderPlan};
pub use runtime::{
    is_valid_driver_backend, is_valid_engine_family, is_valid_mem_mode, parse_runtime_config, RuntimeConfig,
    RuntimeMemory, DRIVER_BACKENDS, ENGINE_FAMILIES, MEM_MODES,
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use pnk_format::parse_kit_manifest;

    use super::*;

    #[test]
    fn parses_all_five_driver_backends_and_policies() {
        let toml = br#"format = "pnk-runtime/1"

[engine]
family = "ue4"
preset = "ue4_lean_v1"

[memory]
app_pool_bytes = 2147483648
heap_size_bytes = 536870912
stack_size_kb = 1024
mem_mode = "large_pool"

[policies.gpu]
tex_coherency = "gpu_only"

[policies.nvn]
sync_mode = "relaxed"

[policies.host]
spin_budget_us = 25

[policies.power]
gpu_floor = "off"

[driver_overrides.turnip]
pso_prewarm = true

[driver_overrides.qualcomm_stock]
tex_residency = "safe"

[driver_overrides.mali_stock]
tex_residency = "aggressive_evict"

[driver_overrides.mali_panvk]
descriptor_mode = "pool"

[driver_overrides.xclipse]
msaa_resolve = "compute"
"#;
        let cfg = parse_runtime_config(toml).unwrap();
        assert_eq!(cfg.engine_family, "ue4");
        assert_eq!(cfg.engine_preset.as_deref(), Some("ue4_lean_v1"));
        assert_eq!(cfg.memory.mem_mode.as_deref(), Some("large_pool"));
        assert_eq!(cfg.spin_budget_us, Some(25));
        assert_eq!(cfg.policies_nvn["sync_mode"], "relaxed");
        assert_eq!(cfg.policies_power["gpu_floor"], "off");
        for backend in DRIVER_BACKENDS {
            assert!(cfg.driver_override(backend).is_some(), "missing override for {backend}");
        }
    }

    #[test]
    fn rejects_unknown_driver_backend_and_mem_mode() {
        let bad_backend =
            b"format = \"pnk-runtime/1\"\n[engine]\nfamily = \"sead\"\n[driver_overrides.unknown_gpu]\na = 1\n";
        assert_eq!(parse_runtime_config(bad_backend).unwrap_err().code, "schema:driver_overrides");

        let bad_mem = b"format = \"pnk-runtime/1\"\n[engine]\nfamily = \"sead\"\n[memory]\nmem_mode = \"huge\"\n";
        assert_eq!(parse_runtime_config(bad_mem).unwrap_err().code, "schema:memory.mem_mode");
    }

    #[test]
    fn build_resolver_and_abi_epoch_window() {
        let kit = format!(
            "format = \"pnk/1\"\nid = \"peanuts/0100000000abc000\"\ntitle_id = \"0100000000ABC000\"\n\
             name = \"Profile Test\"\nversion = \"1.0.0\"\n[abi]\ncore_api = 2\nmin_app = \"0.3.0\"\n\
             profile_schema = 8\nshader_chain = 2\nengine_baseline = 14\n\
             engine_holds = [{{ gate = \"audio_pacing\", reason = \"Hold for tick check\" }}]\n\
             [game]\nprogram_id = \"0100000000ABC000\"\nengine = \"ue4\"\n\
             [builds.\"1.0.2\"]\nmain = \"A1B2C3D4E5F6071899AABBCCDDEEFF00\"\nstatus = \"verified\"\n\
             shaders = \"base+builds/A1B2C3D4E5F6071899AABBCCDDEEFF00\"\n\
             [capabilities]\n[modules]\nprofile = {{ sha256 = \"{}\", impact = \"code\" }}\n",
            "0".repeat(64)
        );
        let manifest = parse_kit_manifest(kit.as_bytes()).unwrap();
        assert!(manifest.abi.within_epoch_window(12, 16));
        assert_eq!(manifest.abi.engine_holds.len(), 1);

        let mut entries = BTreeMap::new();
        entries.insert("shaders/base/shader_map.tsv".to_string(), b"hash\n".to_vec());
        entries.insert("shaders/builds/A1B2C3D4E5F6071899AABBCCDDEEFF00/vk_delta.tsv".to_string(), b"delta\n".to_vec());
        let res = BuildResolver::resolve(&manifest, &entries, "a1b2c3d4e5f60718");
        assert_eq!(res.match_kind, BuildMatchKind::Prefix);
        assert_eq!(res.shader_plan.all_files().len(), 2);

        let fallback = BuildResolver::resolve(&manifest, &entries, "0000000000000000");
        assert_eq!(fallback.match_kind, BuildMatchKind::UnlistedFallback);
        assert_eq!(fallback.shader_plan.all_files(), ["shaders/base/shader_map.tsv"]);
    }
}
