//! 3-tier trust evaluation and `kit.sig` verification (Ed25519 over SHA-256 of `kit.toml`).

use mncf::base64;
pub use mncf::signature::{key_id, public_key, read_trust_list, sign, verify, TrustList, PREFIX};
use mncf::SignatureResult;
use sha2::{Digest, Sha256};

use crate::error::PnkError;
use crate::manifest::Capabilities;

/// Trust tier assigned to a loaded `.pnk` kit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustTier {
    /// Signed by an official release key.
    Official,
    /// Signed by a key present in the user's `mncf-keys/1` trust list.
    TrustedCreator,
    /// Unsigned or signed by an unrecognized key.
    LocalUnsigned,
}

/// How the runtime handles a capability under the kit's trust tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityGate {
    /// Allowed without extra warnings on confirmation.
    AutoAllowed,
    /// Allowed, shown clearly in the Capability Sheet or with a creator notice.
    NoticeRequired,
    /// Disabled by default; requires explicit player opt-in.
    OptInOffByDefault,
    /// Not declared in `[capabilities]`.
    NotRequested,
}

/// Evaluated capability gates for UI display and runtime enforcement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityDecision {
    pub runtime_tuning: CapabilityGate,
    pub typed_patches: CapabilityGate,
    pub raw_code_cuts: CapabilityGate,
    pub content_recipes: CapabilityGate,
    pub native_screen_fill: CapabilityGate,
    pub custom_readers: CapabilityGate,
    pub anchors: CapabilityGate,
}

/// Evaluates runtime policy gates for declared capabilities at a given [`TrustTier`].
pub fn evaluate_capabilities(tier: TrustTier, caps: &Capabilities) -> CapabilityDecision {
    let gate = |enabled: bool, tier_1_2: CapabilityGate, tier_3: CapabilityGate| -> CapabilityGate {
        if !enabled {
            return CapabilityGate::NotRequested;
        }
        match tier {
            TrustTier::Official => CapabilityGate::AutoAllowed,
            TrustTier::TrustedCreator => tier_1_2,
            TrustTier::LocalUnsigned => tier_3,
        }
    };
    CapabilityDecision {
        runtime_tuning: gate(caps.runtime_tuning, CapabilityGate::AutoAllowed, CapabilityGate::NoticeRequired),
        typed_patches: gate(caps.typed_patches, CapabilityGate::AutoAllowed, CapabilityGate::NoticeRequired),
        raw_code_cuts: gate(caps.raw_code_cuts, CapabilityGate::NoticeRequired, CapabilityGate::OptInOffByDefault),
        content_recipes: gate(caps.content_recipes, CapabilityGate::AutoAllowed, CapabilityGate::AutoAllowed),
        native_screen_fill: gate(caps.native_screen_fill, CapabilityGate::AutoAllowed, CapabilityGate::AutoAllowed),
        custom_readers: gate(caps.custom_readers, CapabilityGate::NoticeRequired, CapabilityGate::OptInOffByDefault),
        anchors: gate(caps.anchors, CapabilityGate::AutoAllowed, CapabilityGate::NoticeRequired),
    }
}

/// Trust lists used when verifying `.pnk` signatures.
#[derive(Debug, Clone, Default)]
pub struct TrustPolicy {
    pub official: TrustList,
    pub trusted: TrustList,
}

impl TrustPolicy {
    pub fn new(official: TrustList, trusted: TrustList) -> TrustPolicy {
        TrustPolicy { official, trusted }
    }
}

/// Result of verifying `kit.sig` against `kit.toml`.
#[derive(Debug, Clone, PartialEq)]
pub struct KitVerification {
    pub tier: TrustTier,
    pub signature: SignatureResult,
}

/// Computes the canonical SHA-256 digest of `kit.toml` covered by `kit.sig`.
pub fn kit_toml_digest(kit_toml_bytes: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(kit_toml_bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Creates a `kit.sig` payload signing `SHA-256(kit_toml_bytes)` with `seed`.
pub fn sign_kit_toml(seed: &[u8; 32], kit_toml_bytes: &[u8]) -> Vec<u8> {
    let digest = kit_toml_digest(kit_toml_bytes);
    let public = public_key(seed);
    let sig = sign(seed, &digest);
    format!("# mncf-signature: ed25519 {} {}\n", key_id(&public), base64::encode(&sig)).into_bytes()
}

fn is_key_id(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn parse_ed25519_line(line: &[u8]) -> Option<(&str, &str)> {
    let rest = line.strip_prefix(PREFIX)?.strip_prefix(b"ed25519 ")?;
    let rest = std::str::from_utf8(rest).ok()?;
    let (kid, sig) = rest.split_once(' ')?;
    let sig_ok = sig.len() == 88
        && sig.ends_with("==")
        && sig[..86].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/');
    if is_key_id(kid) && sig_ok {
        Some((kid, sig))
    } else {
        None
    }
}

fn parse_algorithm(line: &[u8]) -> Option<&[u8]> {
    let rest = line.strip_prefix(PREFIX)?;
    let end = rest.iter().position(|&b| !(b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))?;
    if end > 0 && rest[end] == b' ' {
        Some(&rest[..end])
    } else {
        None
    }
}

/// Verifies `kit.sig` against `SHA-256(kit_toml_bytes)` and `policy`.
///
/// Rejects malformed, invalid, or revoked signatures with `Err(PnkError)`.
pub fn verify_kit_signature(
    kit_toml_bytes: &[u8],
    kit_sig_bytes: Option<&[u8]>,
    signers: &[[u8; 32]],
    policy: &TrustPolicy,
) -> Result<KitVerification, PnkError> {
    let Some(raw_sig) = kit_sig_bytes else {
        return Ok(KitVerification { tier: TrustTier::LocalUnsigned, signature: SignatureResult::plain("unsigned") });
    };

    let text = mncf::decode(raw_sig)
        .map_err(|e| PnkError::new("signature", format!("kit.sig encoding error: {}", e.message)))?;
    let trimmed = text.strip_suffix('\n').unwrap_or(&text);
    if trimmed.is_empty() {
        return Err(PnkError::new("signature", "kit.sig is empty"));
    }

    let digest = kit_toml_digest(kit_toml_bytes);
    let own: Vec<(String, [u8; 32])> = signers.iter().map(|k| (key_id(k), *k)).collect();

    let mut saw_invalid = false;
    let mut saw_revoked = false;
    let mut saw_official = false;
    let mut saw_trusted = false;
    let mut names = Vec::new();
    let mut kids = Vec::new();
    let mut verified: Vec<(String, [u8; 32])> = Vec::new();

    for line in trimmed.split('\n') {
        let lb = line.as_bytes();
        let Some((kid, sig64)) = parse_ed25519_line(lb) else {
            match parse_algorithm(lb) {
                Some(alg) if alg != b"ed25519" => continue,
                _ => {
                    saw_invalid = true;
                    continue;
                }
            }
        };
        kids.push(kid.to_string());
        let sig = base64::decode_canonical(sig64).and_then(|s| <[u8; 64]>::try_from(s).ok());
        let Some(sig) = sig else {
            saw_invalid = true;
            continue;
        };

        if policy.official.revoked.contains(kid) || policy.trusted.revoked.contains(kid) {
            saw_revoked = true;
            continue;
        }

        let official_keys = policy.official.keys(kid);
        let trusted_keys = policy.trusted.keys(kid);

        if !official_keys.is_empty() {
            let good: Vec<&(String, [u8; 32])> =
                official_keys.iter().filter(|(_, pubkey)| verify(pubkey, &digest, &sig)).collect();
            if good.is_empty() {
                saw_invalid = true;
            } else {
                saw_official = true;
                names.extend(good.iter().map(|(n, _)| n.clone()));
                if !verified.iter().any(|(k, _)| k == kid) {
                    verified.push((kid.to_string(), good[0].1));
                }
            }
        } else if !trusted_keys.is_empty() {
            let good: Vec<&(String, [u8; 32])> =
                trusted_keys.iter().filter(|(_, pubkey)| verify(pubkey, &digest, &sig)).collect();
            if good.is_empty() {
                saw_invalid = true;
            } else {
                saw_trusted = true;
                names.extend(good.iter().map(|(n, _)| n.clone()));
                if !verified.iter().any(|(k, _)| k == kid) {
                    verified.push((kid.to_string(), good[0].1));
                }
            }
        } else if let Some((_, pubkey)) = own.iter().find(|(k, _)| k == kid) {
            if verify(pubkey, &digest, &sig) {
                if !verified.iter().any(|(k, _)| k == kid) {
                    verified.push((kid.to_string(), *pubkey));
                }
            } else {
                saw_invalid = true;
            }
        }
    }

    if saw_invalid {
        return Err(PnkError::new("signature", "kit.sig verification failed (modified kit.toml or invalid signature)"));
    }
    if saw_revoked {
        return Err(PnkError::new("revoked", "kit.sig was signed by a revoked key"));
    }

    if saw_official {
        Ok(KitVerification {
            tier: TrustTier::Official,
            signature: SignatureResult { result: "verified".to_string(), signers: names, key_ids: kids, verified },
        })
    } else if saw_trusted {
        Ok(KitVerification {
            tier: TrustTier::TrustedCreator,
            signature: SignatureResult { result: "verified".to_string(), signers: names, key_ids: kids, verified },
        })
    } else {
        Ok(KitVerification {
            tier: TrustTier::LocalUnsigned,
            signature: SignatureResult {
                result: "unknown-key".to_string(),
                signers: Vec::new(),
                key_ids: kids,
                verified,
            },
        })
    }
}
