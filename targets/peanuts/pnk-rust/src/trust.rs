// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx igawa6

//! 3-tier trust, delegation (`kit.cert`), and `kit.sig` verification bridged over `pnk-format`.

use std::collections::{HashMap, HashSet};

pub use mncf::signature::{key_id, public_key, read_trust_list, sign, verify, TrustList, PREFIX};
use mncf::SignatureResult;
pub use pnk_format::trust::{
    evaluate_capabilities, kit_toml_digest, sign_kit_toml, CapabilityDecision, CapabilityGateState, SignatureState,
    TrustTier,
};

use crate::error::PnkError;

/// Alias for [`CapabilityGateState`].
pub type CapabilityGate = CapabilityGateState;

/// Trust lists and optional delegation roots used when verifying `.pnk` signatures.
#[derive(Debug, Clone, Default)]
pub struct TrustPolicy {
    pub official: TrustList,
    pub trusted: TrustList,
    pub root_keys: HashMap<String, [u8; 32]>,
    pub revoked_key_ids: HashSet<String>,
    pub now_utc_date: Option<String>,
}

impl TrustPolicy {
    pub fn new(official: TrustList, trusted: TrustList) -> TrustPolicy {
        TrustPolicy {
            official,
            trusted,
            root_keys: HashMap::new(),
            revoked_key_ids: HashSet::new(),
            now_utc_date: None,
        }
    }

    /// Converts Mistel's `mncf::TrustList`-backed policy into `pnk_format::TrustPolicy`.
    pub fn to_core_policy(&self) -> pnk_format::TrustPolicy {
        let mut official_keys = HashMap::new();
        for (kid, entries) in self.official.iter_keys() {
            if let Some((_, pk)) = entries.first() {
                official_keys.insert(kid.to_string(), *pk);
            }
        }
        let mut trusted_creator_keys = HashMap::new();
        for (kid, entries) in self.trusted.iter_keys() {
            if let Some((_, pk)) = entries.first() {
                trusted_creator_keys.insert(kid.to_string(), *pk);
            }
        }
        let mut revoked_key_ids = self.revoked_key_ids.clone();
        for kid in &self.official.revoked {
            revoked_key_ids.insert(kid.clone());
        }
        for kid in &self.trusted.revoked {
            revoked_key_ids.insert(kid.clone());
        }
        pnk_format::TrustPolicy {
            official_keys,
            trusted_creator_keys,
            root_keys: self.root_keys.clone(),
            revoked_key_ids,
            now_utc_date: self.now_utc_date.clone(),
        }
    }
}

/// Result of verifying `kit.sig` (and optional `kit.cert`) against `kit.toml`.
#[derive(Debug, Clone, PartialEq)]
pub struct KitVerification {
    pub tier: TrustTier,
    pub signature: SignatureResult,
    pub delegated_by_root: Option<String>,
    pub delegation_role: Option<String>,
}

fn state_str(state: SignatureState) -> &'static str {
    match state {
        SignatureState::Verified => "verified",
        SignatureState::Unsigned => "unsigned",
        SignatureState::UnknownKey => "unknown-key",
        SignatureState::Revoked => "revoked",
        SignatureState::Invalid => "invalid",
    }
}

fn extract_sig_key_ids(kit_sig_bytes: Option<&[u8]>) -> Vec<String> {
    let Some(raw) = kit_sig_bytes else {
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(raw) else {
        return Vec::new();
    };
    let mut kids = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("# mncf-signature: ") else {
            continue;
        };
        let mut parts = rest.split(' ');
        let _alg = parts.next();
        if let Some(kid) = parts.next() {
            if !kid.is_empty() {
                kids.push(kid.to_string());
            }
        }
    }
    kids
}

/// Verifies `kit.sig` (and optional inline `kit.cert`) over `SHA-256(kit_toml_bytes)` against `policy`.
pub fn verify_kit_signature_with_cert(
    kit_toml_bytes: &[u8],
    kit_sig_bytes: Option<&[u8]>,
    kit_cert_bytes: Option<&[u8]>,
    title_id: &str,
    signers: &[[u8; 32]],
    policy: &TrustPolicy,
) -> Result<KitVerification, PnkError> {
    let core_policy = policy.to_core_policy();
    let core_ver = pnk_format::verify_kit_signature_with_cert(
        kit_toml_bytes,
        kit_sig_bytes,
        kit_cert_bytes,
        title_id,
        signers,
        &core_policy,
    )?;

    let mut signer_names = Vec::new();
    let mut verified_pairs = Vec::new();
    if core_ver.state == SignatureState::Verified {
        for kid in &core_ver.verified_key_ids {
            let official = policy.official.keys(kid);
            if !official.is_empty() {
                signer_names.extend(official.iter().map(|(n, _)| n.clone()));
                verified_pairs.push((kid.clone(), official[0].1));
                continue;
            }
            let trusted = policy.trusted.keys(kid);
            if !trusted.is_empty() {
                signer_names.extend(trusted.iter().map(|(n, _)| n.clone()));
                verified_pairs.push((kid.clone(), trusted[0].1));
                continue;
            }
            if let Some(pk) = core_policy.official_keys.get(kid).or_else(|| core_policy.trusted_creator_keys.get(kid)) {
                verified_pairs.push((kid.clone(), *pk));
            }
        }
        if signer_names.is_empty() {
            if let Some(ref root_id) = core_ver.delegated_by_root {
                signer_names.push(format!("delegated:{root_id}"));
            }
        }
    }

    Ok(KitVerification {
        tier: core_ver.tier,
        signature: SignatureResult {
            result: state_str(core_ver.state).to_string(),
            signers: signer_names,
            key_ids: extract_sig_key_ids(kit_sig_bytes),
            verified: verified_pairs,
        },
        delegated_by_root: core_ver.delegated_by_root,
        delegation_role: core_ver.delegation_role,
    })
}

/// Verifies `kit.sig` over `SHA-256(kit_toml_bytes)` against `policy`.
pub fn verify_kit_signature(
    kit_toml_bytes: &[u8],
    kit_sig_bytes: Option<&[u8]>,
    signers: &[[u8; 32]],
    policy: &TrustPolicy,
) -> Result<KitVerification, PnkError> {
    verify_kit_signature_with_cert(kit_toml_bytes, kit_sig_bytes, None, "", signers, policy)
}
