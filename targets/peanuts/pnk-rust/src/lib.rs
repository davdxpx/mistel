//! Reads and verifies Peanuts Native Kit (`.pnk`) archives (`pnk/1`).
//!
//! Every reader in this crate takes untrusted bytes, avoids panics on malformed inputs, and enforces container,
//! signature, digest, and capability invariants before exposing parsed manifests or patch operations.

#![deny(unsafe_code)]

pub mod container;
pub mod diff;
pub mod error;
pub mod extra;
pub mod kit;
pub mod manifest;
pub mod patches;
pub mod resolve;
pub mod runtime;
pub mod trust;

pub use pnk_content as content;
pub use pnk_readers as readers;

/// Public delegation certificate and revocation helpers re-exported from `pnk-format`.
pub mod delegation {
    pub use pnk_format::{
        check_date_window, check_serial_not_rolled_back, format_delegations_toml, format_kit_cert_toml,
        format_revocations_toml, is_valid_utc_date, parse_and_verify_delegations, parse_and_verify_delegations_at,
        parse_and_verify_kit_cert, parse_and_verify_revocations, parse_ed25519_pubkey, parse_root_keys_bytes,
        sign_kit_cert, sign_signed_toml, verify_signed_toml, DelegationEntry, DelegationRole, DelegationsDoc, KitCert,
        RevocationEntry, RevocationsDoc,
    };
}

/// Public zero-game-data guard helpers re-exported from `pnk-format`.
pub mod guard {
    pub use pnk_format::{is_forbidden_entry, validate_zero_game_data, validate_zero_game_data_entries};
}

/// Public named-anchor helpers re-exported from `pnk-patchops`.
pub mod anchors {
    pub use pnk_patchops::{parse_anchors, parse_anchors_with_capabilities, AnchorEntry, AnchorKind, AnchorsManifest};
}

/// Public GPU/driver report normalization and `gpu-status` helpers re-exported from `pnk-crates`.
pub mod reports {
    pub use pnk_upstream::{
        compare_versions, driver_kind, driver_kind_of_id, gpu_name, report_status, GpuName, KitBuild, KitGpu,
        DRIVER_KINDS, GPU_GROUPS, VERIFIED_MINUTES,
    };
}

pub use container::{
    build_pnk_zip_with_cert, canonical_module_digest, canonical_tree_digest, is_compat_file, is_shader_table,
    is_valid_entry_path, max_entry_bytes, open_container, sha256_hex, write_container, write_container_with_cert,
    PnkContainer, KNOWN_MODULES, MAX_ARCHIVE_BYTES, MAX_ENTRIES, MAX_MANIFEST_BYTES, MAX_TABLE_BYTES, MAX_TOML_BYTES,
    MAX_UNPACKED_BYTES,
};
pub use diff::{diff_impact, diff_kits, ChangeKind, KitDiff, ModuleChange, UpdateDiff};
pub use error::{PnkError, NEEDS_NEWER_APP};
pub use extra::{
    parse_anchors_with_capabilities, parse_content_recipe, parse_screen_config, AnchorEntry, AnchorKind,
    AnchorsManifest, ContentPatch, ContentRecipeFile, ReplayRule, ScreenConfig, ScreenFillGrade,
};
pub use kit::{load, PnkKit};
pub use manifest::{
    check_needs, is_feature_name, parse_compat_report, parse_kit_manifest, parse_test_reports, unknown_words, AbiSpec,
    BaselineCompatibility, BaselineWindow, BuildEntry, BuildStatus, Capabilities, CompatConfidence, CompatFeatures,
    CompatInfo, CompatReport, CompatStatus, DeviceReport, EngineHold, GameEngine, GameSpec, IssueSeverity, KitManifest,
    KnownIssue, ModuleDigest, OverallCompat, ShaderResolutionMode, UpdateImpact, MAX_NEEDS,
};
pub use patches::{
    parse_byte_pattern, parse_hex_bytes, parse_patches, parse_patches_with_capabilities, AspectFormula, ObsActionKind,
    ObsLoadAdaptive, PatchManifest, PatchSite, RawCut, TypedPatch, TypedPatchOp,
};
pub use pnk_content::{
    format_port_tsv, parse_mod_manifest, parse_port_tsv, recipe_layers, validate_content_recipe,
    validate_content_recipe_with_scope, validate_romfs_only_path, ContentLayer, ContentRecipeValidation, CoopCompat,
    ModManifest, PortEntry, PortManifest, ScaleFloatAction, TargetScope,
};
pub use pnk_format::{is_forbidden_entry, validate_zero_game_data, validate_zero_game_data_entries};
pub use pnk_readers::{
    parse_reader_spec, parse_reader_spec_with_capabilities, ReaderCompression, ReaderContainerKind, ReaderEndian,
    ReaderRule, ReaderSpec,
};
pub use reports::{
    compare_versions, driver_kind, driver_kind_of_id, gpu_name, report_status, GpuName, KitBuild, KitGpu, DRIVER_KINDS,
    GPU_GROUPS, VERIFIED_MINUTES,
};
pub use resolve::{resolve_build_in, BuildMatchKind, BuildResolution, BuildResolver, ResolvedBuild, ShaderPlan};
pub use runtime::{
    compile_profile_bin, convert_game_tsv, is_valid_driver_backend, is_valid_engine_family, is_valid_mem_mode,
    parse_runtime_config, parse_runtime_toml, serialize_runtime_toml, verify_profile_bin, CodeDisplayMigrationData,
    CompiledProfileHeader, ContentMigrationData, ConvertError, ConvertedProfile, DisplayDefaults, DriverAction,
    DriverPredicate, DriverRule, EngineSpec, GameOption, GpuPolicies, HostPolicies, KeyBucket, MemorySpec,
    MeshPrepassCut, MeshVegetationCut, MetaMigrationData, NvnPolicies, PacingSpec, PoliciesSpec, PowerPolicies,
    ProfileBinError, ProfileMetadata, ResPresetFromSpec, ResPresetSpec, ResolutionPresetsSpec, RomfsSubstituteSpec,
    RuntimeConfig, RuntimeMemory, RuntimeProfile, SceneOutputSpec, SceneScalePaletteSpec, SceneScaleSpec, ShaderHints,
    ShaderMigrationData, DRIVER_BACKENDS, ENGINE_FAMILIES, MEM_MODES,
};
pub use trust::{
    evaluate_capabilities, kit_toml_digest, sign_kit_toml, verify_kit_signature, verify_kit_signature_with_cert,
    CapabilityDecision, CapabilityGate, CapabilityGateState, KitVerification, SignatureState, TrustPolicy, TrustTier,
};

pub use mncf::{read_trust_list, TrustList};
