// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx igawa6

//! Re-exported `kit.toml`, `compat.toml`, and `tests.toml` manifest parsers from `pnk-format`.

pub use pnk_format::{
    check_needs, is_feature_name, parse_compat_report, parse_kit_manifest, parse_test_reports, unknown_words, AbiSpec,
    BaselineCompatibility, BaselineWindow, BuildEntry, BuildStatus, Capabilities, CompatConfidence, CompatFeatures,
    CompatReport, CompatStatus, DeviceReport, EngineHold, GameEngine, GameSpec, IssueSeverity, KitManifest, KnownIssue,
    ModuleDigest, OverallCompat, ShaderResolutionMode, UpdateImpact, MAX_NEEDS,
};

/// Compatibility and telemetry summary alias for [`CompatReport`].
pub type CompatInfo = CompatReport;
