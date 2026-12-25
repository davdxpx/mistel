// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx igawa6

//! Top-level `.pnk` loader enforcing container rules, signatures, `kit.cert`, module digests, and capabilities.

use crate::container::{open_container, PnkContainer};
use crate::error::PnkError;
use crate::extra::{
    parse_anchors_with_capabilities, parse_content_recipe, parse_screen_config, AnchorsManifest, ContentRecipeFile,
    ScreenConfig,
};
use crate::manifest::{parse_compat_report, parse_kit_manifest, unknown_words, CompatReport, KitManifest};
use crate::patches::{parse_patches_with_capabilities, PatchManifest};
use crate::readers::parse_reader_spec_with_capabilities;
use crate::resolve::{resolve_build_in, ResolvedBuild};
use crate::runtime::{parse_runtime_config, parse_runtime_toml, RuntimeConfig, RuntimeProfile};
use crate::trust::{
    evaluate_capabilities, verify_kit_signature_with_cert, CapabilityDecision, KitVerification, TrustPolicy, TrustTier,
};

/// A fully verified and loaded `.pnk` kit.
#[derive(Debug, Clone)]
pub struct PnkKit {
    pub container: PnkContainer,
    pub manifest: KitManifest,
    pub verification: KitVerification,
    pub capability_policy: CapabilityDecision,
    pub compat: Option<CompatReport>,
    pub runtime: Option<RuntimeConfig>,
    pub runtime_profile: Option<RuntimeProfile>,
    pub patches: Option<PatchManifest>,
    pub anchors: Option<AnchorsManifest>,
    pub screen: Option<ScreenConfig>,
    pub content_recipes: Vec<ContentRecipeFile>,
    pub unknown_words: Vec<String>,
}

impl PnkKit {
    /// Resolves shader layers, build status, and seeds for a dumped `main` build ID.
    pub fn resolve_build(&self, build_id: &str) -> ResolvedBuild {
        resolve_build_in(&self.manifest, &self.container.entries, build_id)
    }
}

fn verify_modules(container: &PnkContainer, manifest: &KitManifest) -> Result<(), PnkError> {
    let actual = container.module_digests()?;
    for (module, expected) in &manifest.modules {
        let Some(got) = actual.get(module) else {
            return Err(PnkError::new(
                "digest",
                format!("module {:?} is declared in [modules] but has no files in the archive", module),
            ));
        };
        if got != &expected.sha256 {
            return Err(PnkError::new(
                "digest",
                format!("module {:?} SHA-256 mismatch (expected {}, got {})", module, expected.sha256, got),
            ));
        }
    }
    for module in actual.keys() {
        if !manifest.modules.contains_key(module) {
            return Err(PnkError::new(
                "digest",
                format!("archive contains files for module {:?} which is missing from [modules]", module),
            ));
        }
    }
    Ok(())
}

fn enforce_module_capabilities(
    container: &PnkContainer,
    manifest: &KitManifest,
    tier: TrustTier,
) -> Result<(), PnkError> {
    let caps = &manifest.capabilities;
    if !caps.content_recipes && container.entries.keys().any(|k| k.starts_with("content/")) {
        return Err(PnkError::new("capability", "archive contains content/ but capabilities.content_recipes is false"));
    }
    if !caps.native_screen_fill && container.entries.keys().any(|k| k.starts_with("display/")) {
        return Err(PnkError::new(
            "capability",
            "archive contains display/ but capabilities.native_screen_fill is false",
        ));
    }
    if !caps.custom_readers && container.entries.keys().any(|k| k.starts_with("readers/")) {
        return Err(PnkError::new("capability", "archive contains readers/ but capabilities.custom_readers is false"));
    }
    if !caps.anchors && container.get("profile/anchors.toml").is_some() {
        return Err(PnkError::new(
            "capability",
            "archive contains profile/anchors.toml but capabilities.anchors is false",
        ));
    }
    if tier != TrustTier::Official
        && container.entries.keys().any(|k| k.starts_with("readers/") && k.to_ascii_lowercase().ends_with(".wasm"))
    {
        return Err(PnkError::new("capability", "readers/*.wasm requires TrustTier::Official signature"));
    }
    Ok(())
}

/// Reads and verifies an untrusted `.pnk` byte slice against `policy`.
pub fn load(data: &[u8], policy: &TrustPolicy) -> Result<PnkKit, PnkError> {
    let container = open_container(data)?;
    let manifest = parse_kit_manifest(container.kit_toml())?;
    let verification = verify_kit_signature_with_cert(
        container.kit_toml(),
        container.kit_sig(),
        container.kit_cert(),
        &manifest.title_id,
        &manifest.signers,
        policy,
    )?;
    verify_modules(&container, &manifest)?;
    enforce_module_capabilities(&container, &manifest, verification.tier)?;

    let newer = |e: PnkError| e.in_kit(&manifest.abi);

    let compat = match container.compat_toml() {
        Some(bytes) => Some(parse_compat_report(bytes).map_err(newer)?),
        None => None,
    };

    let (runtime, runtime_profile) = match container.get("profile/runtime.toml") {
        Some(bytes) => {
            if !manifest.capabilities.runtime_tuning {
                return Err(PnkError::new(
                    "capability",
                    "archive contains profile/runtime.toml but capabilities.runtime_tuning is false",
                ));
            }
            let cfg = parse_runtime_config(bytes).map_err(newer)?;
            let prof = parse_runtime_toml(bytes).map_err(newer)?;
            (Some(cfg), Some(prof))
        }
        None => (None, None),
    };

    let patches = match container.get("profile/patches.toml") {
        Some(bytes) => Some(parse_patches_with_capabilities(bytes, &manifest.capabilities).map_err(newer)?),
        None => None,
    };

    let anchors = match container.get("profile/anchors.toml") {
        Some(bytes) => Some(parse_anchors_with_capabilities(bytes, &manifest.capabilities).map_err(newer)?),
        None => None,
    };

    let screen = match container.get("display/screen.toml") {
        Some(bytes) => Some(parse_screen_config(bytes).map_err(newer)?),
        None => None,
    };

    let mut content_recipes = Vec::new();
    for (path, bytes) in &container.entries {
        if path.starts_with("content/") && path.ends_with(".toml") {
            content_recipes.push(parse_content_recipe(path, bytes).map_err(newer)?);
        }
        if path.starts_with("readers/") && path.ends_with(".toml") {
            let _ = parse_reader_spec_with_capabilities(bytes, &manifest.capabilities).map_err(newer)?;
        }
    }

    let capability_policy = evaluate_capabilities(verification.tier, &manifest.capabilities);
    let unknown = unknown_words(container.kit_toml(), container.compat_toml());

    Ok(PnkKit {
        container,
        manifest,
        verification,
        capability_policy,
        compat,
        runtime,
        runtime_profile,
        patches,
        anchors,
        screen,
        content_recipes,
        unknown_words: unknown,
    })
}
