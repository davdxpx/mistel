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
pub use pnk_format::guard;
pub use pnk_patchops::anchors;
pub use pnk_readers as readers;

pub use container::{
    build_pnk_zip_with_cert, canonical_module_digest, canonical_tree_digest, is_valid_entry_path, open_container,
    sha256_hex, write_container, write_container_with_cert, PnkContainer, MAX_ARCHIVE_BYTES, MAX_ENTRIES,
    MAX_MANIFEST_BYTES, MAX_UNPACKED_BYTES,
};
pub use diff::{diff_impact, diff_kits, ChangeKind, KitDiff, ModuleChange, UpdateDiff};
pub use error::PnkError;
pub use extra::{
    parse_anchors_with_capabilities, parse_content_recipe, parse_screen_config, AnchorEntry, AnchorKind,
    AnchorsManifest, ContentPatch, ContentRecipeFile, ReplayRule, ScreenConfig, ScreenFillGrade,
};
pub use kit::{load, PnkKit};
pub use manifest::{
    parse_compat_report, parse_kit_manifest, AbiSpec, BaselineCompatibility, BaselineWindow, BuildEntry, BuildStatus,
    Capabilities, CompatConfidence, CompatFeatures, CompatInfo, CompatReport, CompatStatus, DeviceReport, EngineHold,
    GameEngine, GameSpec, IssueSeverity, KitManifest, KnownIssue, ModuleDigest, OverallCompat, ShaderResolutionMode,
    UpdateImpact,
};
pub use patches::{
    parse_patches, parse_patches_with_capabilities, AspectFormula, PatchManifest, PatchSite, RawCut, TypedPatch,
    TypedPatchOp,
};
pub use pnk_content::{recipe_layers, validate_content_recipe, ContentLayer, ContentRecipeValidation};
pub use pnk_format::delegation;
pub use pnk_format::{is_forbidden_entry, validate_zero_game_data, validate_zero_game_data_entries};
pub use pnk_readers::{
    parse_reader_spec, parse_reader_spec_with_capabilities, ReaderCompression, ReaderContainerKind, ReaderEndian,
    ReaderRule, ReaderSpec,
};
pub use resolve::{resolve_build_in, BuildMatchKind, BuildResolution, BuildResolver, ResolvedBuild, ShaderPlan};
pub use runtime::{
    compile_profile_bin, is_valid_driver_backend, is_valid_engine_family, is_valid_mem_mode, parse_runtime_config,
    parse_runtime_toml, serialize_runtime_toml, verify_profile_bin, CompiledProfileHeader, ProfileBinError,
    RuntimeConfig, RuntimeMemory, RuntimeProfile, DRIVER_BACKENDS, ENGINE_FAMILIES, MEM_MODES,
};
pub use trust::{
    evaluate_capabilities, kit_toml_digest, sign_kit_toml, verify_kit_signature, verify_kit_signature_with_cert,
    CapabilityDecision, CapabilityGate, CapabilityGateState, KitVerification, SignatureState, TrustPolicy, TrustTier,
};

pub use mncf::{read_trust_list, TrustList};
