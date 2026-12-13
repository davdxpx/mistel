//! Signature lines and trust (section 12), with Ed25519 (RFC 8032) and SHA-256.

use std::collections::{HashMap, HashSet};

use ed25519_dalek::{Signer, Verifier};
use sha2::{Digest, Sha256};

use crate::base64;
use crate::model::{MncfError, SignatureResult};
use crate::value::Value;

pub const PREFIX: &[u8] = b"# mncf-signature: ";

/// The SHA-256 hash of the data, in lower-case hexadecimal.
pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{:02x}", b)).collect()
}

/// The key id of a 32-byte public key: the first 16 hexadecimal digits of its SHA-256 hash, in lower case.
pub fn key_id(public: &[u8; 32]) -> String {
    sha256_hex(public)[..16].to_string()
}

/// Whether the encoding of a point is canonical where the curve library would accept a non-canonical one: y below
/// 2^255 - 19, and no sign bit on x = 0 (y = 1 or y = -1). RFC 8032 refuses both, and so does the reference.
fn canonical_point(b: &[u8; 32]) -> bool {
    let mut y = *b;
    y[31] &= 0x7F;
    let sign = b[31] >> 7 == 1;
    let p_or_more = y[31] == 0x7F && y[1..31].iter().all(|&x| x == 0xFF) && y[0] >= 0xED;
    if p_or_more {
        return false;
    }
    let one = y[0] == 1 && y[1..].iter().all(|&x| x == 0);
    let minus_one = y[0] == 0xEC && y[1..31].iter().all(|&x| x == 0xFF) && y[31] == 0x7F;
    !(sign && (one || minus_one))
}

/// Whether `signature` is a valid Ed25519 signature of `message` by the 32-byte public key: [S]B = R + [k]A without
/// the cofactor, S below L, and canonical encodings of points on the curve.
pub fn verify(public: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    if !canonical_point(public) {
        return false;
    }
    let Ok(key) = ed25519_dalek::VerifyingKey::from_bytes(public) else { return false };
    let sig = ed25519_dalek::Signature::from_bytes(signature);
    key.verify(message, &sig).is_ok()
}

/// The 32-byte public key of a 32-byte secret key.
pub fn public_key(seed: &[u8; 32]) -> [u8; 32] {
    ed25519_dalek::SigningKey::from_bytes(seed).verifying_key().to_bytes()
}

/// The 64-byte signature of a message.
pub fn sign(seed: &[u8; 32], message: &[u8]) -> [u8; 64] {
    ed25519_dalek::SigningKey::from_bytes(seed).sign(message).to_bytes()
}

/// The signature line, with its line end, for these signed bytes.
pub fn sign_line(seed: &[u8; 32], signed: &[u8]) -> Vec<u8> {
    let public = public_key(seed);
    format!("# mncf-signature: ed25519 {} {}\n", key_id(&public), base64::encode(&sign(seed, signed))).into_bytes()
}

/// The keys a reader trusts, by name, and the key ids it no longer trusts.
#[derive(Debug, Clone, Default)]
pub struct TrustList {
    keys: HashMap<String, Vec<(String, [u8; 32])>>,
    pub revoked: HashSet<String>,
}

impl TrustList {
    pub fn new() -> TrustList {
        TrustList::default()
    }
    pub fn trust(&mut self, name: &str, public: [u8; 32]) {
        self.keys.entry(key_id(&public)).or_default().push((name.to_string(), public));
    }
    pub fn revoke(&mut self, kid: &str) {
        self.revoked.insert(kid.to_lowercase());
    }
    pub fn keys(&self, kid: &str) -> &[(String, [u8; 32])] {
        self.keys.get(kid).map_or(&[], Vec::as_slice)
    }
    pub fn iter_keys(&self) -> impl Iterator<Item = (&str, &[(String, [u8; 32])])> {
        self.keys.iter().map(|(k, v)| (k.as_str(), v.as_slice()))
    }
}

fn is_key_id(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A TrustList from the text of a trust list file (`format = "mncf-keys/1"`, spec section 12).
pub fn read_trust_list(text: &str) -> Result<TrustList, MncfError> {
    let doc = crate::parse_toml(text)?;
    if doc.first_key() != Some("format") || doc.get("format").and_then(Value::as_str) != Some("mncf-keys/1") {
        return Err(MncfError::new("format", "`format = \"mncf-keys/1\"` must be the first key of a trust list"));
    }
    let mut trust = TrustList::new();
    let empty = Value::Array(Vec::new());
    let keys = doc.get("key").unwrap_or(&empty).as_array().filter(|a| a.iter().all(Value::is_table));
    let Some(keys) = keys else { return Err(MncfError::new("schema:key", "`key` must be an array of tables")) };
    for k in keys {
        let k = k.as_table().expect("checked");
        let name = k.get("name").and_then(Value::as_str).filter(|n| !n.is_empty());
        let public = k.get("public").and_then(Value::as_str).and_then(base64::decode_canonical);
        let (Some(name), Some(Ok(public))) = (name, public.map(<[u8; 32]>::try_from)) else {
            return Err(MncfError::new("schema:key", "a key needs a `name` and a `public` key of 32 bytes in base64"));
        };
        if let Some(id) = k.get("id") {
            if id.as_str() != Some(key_id(&public).as_str()) {
                return Err(MncfError::new(
                    "schema:key",
                    format!("the key id of {:?} is {}, not the one given", name, key_id(&public)),
                ));
            }
        }
        trust.trust(name, public);
    }
    let revoked = doc.get("revoked").unwrap_or(&empty).as_array().filter(|a| a.iter().all(Value::is_table));
    let Some(revoked) = revoked else {
        return Err(MncfError::new("schema:revoked", "`revoked` must be an array of tables"));
    };
    for r in revoked {
        match r.as_table().and_then(|t| t.get("id")).and_then(Value::as_str) {
            Some(kid) if is_key_id(kid) => trust.revoke(kid),
            _ => {
                return Err(MncfError::new(
                    "schema:revoked",
                    "a revoked key needs an `id` of 16 lower-case hexadecimal digits",
                ))
            }
        }
    }
    Ok(trust)
}

/// (signed bytes, signature lines, whether only signature lines follow the first one).
pub fn split(data: &[u8]) -> (&[u8], Vec<&[u8]>, bool) {
    let start = if data.starts_with(PREFIX) {
        0
    } else {
        let mut needle = b"\n".to_vec();
        needle.extend_from_slice(PREFIX);
        match data.windows(needle.len()).position(|w| w == needle.as_slice()) {
            Some(at) => at + 1,
            None => return (data, Vec::new(), true),
        }
    };
    let mut lines: Vec<&[u8]> = data[start..].split(|&b| b == b'\n').collect();
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let clean = lines.iter().all(|l| l.starts_with(PREFIX));
    (&data[..start], lines, clean)
}

/// The key id and base64 signature of a well-formed Ed25519 signature line.
fn ed25519_line(line: &[u8]) -> Option<(&str, &str)> {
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

/// The algorithm of a line that looks like a signature line, `# mncf-signature: <algorithm> `.
fn line_algorithm(line: &[u8]) -> Option<&[u8]> {
    let rest = line.strip_prefix(PREFIX)?;
    let end = rest.iter().position(|&b| !(b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))?;
    if end > 0 && rest[end] == b' ' {
        Some(&rest[..end])
    } else {
        None
    }
}

/// The signature result of a file's bytes. `signers` are the public keys of the file's `signers` key, which check a
/// line whose key is not trusted (section 12).
pub fn check(data: &[u8], trust: Option<&TrustList>, signers: &[[u8; 32]]) -> SignatureResult {
    let empty = TrustList::new();
    let trust = trust.unwrap_or(&empty);
    let own: Vec<(String, [u8; 32])> = signers.iter().map(|k| (key_id(k), *k)).collect();
    let (signed, lines, clean) = split(data);
    if lines.is_empty() {
        return SignatureResult::plain("unsigned");
    }
    if !clean {
        return SignatureResult::plain("invalid");
    }
    let mut results: Vec<&str> = Vec::new();
    let mut names = Vec::new();
    let mut kids = Vec::new();
    let mut verified: Vec<(String, [u8; 32])> = Vec::new();
    let add_verified = |kid: &str, key: [u8; 32], verified: &mut Vec<(String, [u8; 32])>| {
        if !verified.iter().any(|(k, _)| k == kid) {
            verified.push((kid.to_string(), key));
        }
    };
    for line in lines {
        let Some((kid, sig64)) = ed25519_line(line) else {
            match line_algorithm(line) {
                Some(alg) if alg != b"ed25519" => results.push("unknown-key"),
                _ => results.push("invalid"),
            }
            continue;
        };
        kids.push(kid.to_string());
        let sig = base64::decode_canonical(sig64).and_then(|s| <[u8; 64]>::try_from(s).ok());
        let Some(sig) = sig else {
            results.push("invalid");
            continue;
        };
        if trust.revoked.contains(kid) {
            results.push("revoked");
        } else if !trust.keys(kid).is_empty() {
            let good: Vec<&(String, [u8; 32])> =
                trust.keys(kid).iter().filter(|(_, public)| verify(public, signed, &sig)).collect();
            results.push(if good.is_empty() { "invalid" } else { "verified" });
            names.extend(good.iter().map(|(n, _)| n.clone()));
            if let Some((_, public)) = good.first() {
                add_verified(kid, *public, &mut verified);
            }
        } else if let Some((_, public)) = own.iter().find(|(k, _)| k == kid) {
            let ok = verify(public, signed, &sig);
            results.push(if ok { "unknown-key" } else { "invalid" });
            if ok {
                add_verified(kid, *public, &mut verified);
            }
        } else {
            results.push("unknown-key");
        }
    }
    for result in ["invalid", "revoked", "verified", "unknown-key"] {
        if results.contains(&result) {
            return SignatureResult {
                result: result.to_string(),
                signers: if result == "verified" { names } else { Vec::new() },
                key_ids: kids,
                verified,
            };
        }
    }
    SignatureResult::plain("unsigned")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc8032_test_one() {
        let seed: [u8; 32] = core::array::from_fn(|i| {
            u8::from_str_radix(
                &"9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60"[2 * i..2 * i + 2],
                16,
            )
            .unwrap()
        });
        let public = public_key(&seed);
        assert_eq!(base64::encode(&public), "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=");
        assert_eq!(key_id(&public), "21fe31dfa154a261");
        let sig = sign(&seed, b"");
        assert!(verify(&public, b"", &sig));
        assert!(!verify(&public, b"x", &sig));
        let mut data = b"format = \"mncf/1\"\n".to_vec();
        let line = sign_line(&seed, &data);
        data.extend_from_slice(&line);
        let mut trust = TrustList::new();
        trust.trust("Test key one", public);
        let r = check(&data, Some(&trust), &[]);
        assert_eq!(r.result, "verified");
        assert_eq!(r.signers, ["Test key one"]);
    }
}
