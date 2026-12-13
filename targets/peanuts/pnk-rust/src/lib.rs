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

pub use container::{
    canonical_module_digest, is_valid_entry_path, open_container, PnkContainer, MAX_ARCHIVE_BYTES, MAX_ENTRIES,
    MAX_MANIFEST_BYTES, MAX_UNPACKED_BYTES,
};
pub use diff::{diff_impact, diff_kits, ChangeKind, KitDiff, ModuleChange};
pub use error::PnkError;
pub use extra::{
    parse_anchors_with_capabilities, parse_content_recipe, parse_screen_config, AnchorEntry, AnchorKind,
    AnchorsManifest, ContentPatch, ContentRecipeFile, ReplayRule, ScreenConfig, ScreenFillGrade,
};
pub use kit::{load, PnkKit};
pub use manifest::{
    parse_compat_report, parse_kit_manifest, AbiSpec, BuildEntry, BuildStatus, Capabilities, CompatConfidence,
    CompatFeatures, CompatReport, CompatStatus, DeviceReport, EngineHold, GameEngine, GameSpec, IssueSeverity,
    KitManifest, KnownIssue, ModuleDigest, OverallCompat, ShaderResolutionMode, UpdateImpact,
};
pub use patches::{
    parse_patches, parse_patches_with_capabilities, AspectFormula, PatchManifest, PatchSite, RawCut, TypedPatch,
    TypedPatchOp,
};
pub use resolve::{resolve_build_in, BuildMatchKind, ResolvedBuild, ShaderPlan};
pub use runtime::{parse_runtime_config, RuntimeConfig, RuntimeMemory};
pub use trust::{
    evaluate_capabilities, kit_toml_digest, sign_kit_toml, verify_kit_signature, CapabilityDecision, CapabilityGate,
    KitVerification, TrustPolicy, TrustTier,
};

pub use mncf::{read_trust_list, TrustList};
