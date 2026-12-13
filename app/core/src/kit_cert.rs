//! Delegation certificate (`kit.cert`, `pnk-cert/1`), root public key, and revocation list helpers.
//!
//! Inspection and parsing are safe read-only operations. [`issue_kit_cert`] and [`read_secret_seed_file`]
//! are human-only CLI helpers and must never be wired into the agent/MCP tool registry.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use mncf::signature::key_id;
use mncf::value::Value;
pub use pnk::delegation::DelegationRole;
use pnk::delegation::{
    check_date_window, is_valid_utc_date, parse_and_verify_kit_cert, parse_and_verify_revocations,
    parse_ed25519_pubkey, parse_root_keys_bytes, sign_kit_cert,
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{io_error, read, Error, Result};
use crate::project::is_hex;
use crate::trust::{parse_keys, MAX_KEY_FILE};
use crate::Seed;

/// Maximum `kit.cert` or revocation file size read from disk (256 KiB).
pub const MAX_CERT_FILE: u64 = MAX_KEY_FILE;

const SIG_PREFIX: &str = "# mncf-signature: ";

/// Parsed metadata and verification status for an inline or standalone `kit.cert` (`pnk-cert/1`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CertificateInfo {
    pub present: bool,
    pub format: Option<String>,
    pub delegated_key_id: Option<String>,
    pub delegated_pubkey_hex: Option<String>,
    pub role: Option<String>,
    pub scope_title_ids: Vec<String>,
    pub valid_from: Option<String>,
    pub expires_at: Option<String>,
    pub signed_by_root_key_id: Option<String>,
    pub root_trusted: Option<bool>,
    pub revoked: bool,
    pub date_valid: Option<bool>,
    pub valid_at_date: Option<String>,
    pub errors: Vec<String>,
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn decode_hex_32(raw: &str) -> Result<Zeroizing<[u8; 32]>> {
    if !is_hex(raw, 64, 64, false) {
        return Err(Error::Key("expected 64 hexadecimal digits for 32-byte key".into()));
    }
    let mut out = Zeroizing::new([0u8; 32]);
    for (idx, chunk) in raw.as_bytes().chunks_exact(2).enumerate() {
        let hi = (chunk[0] as char).to_digit(16).ok_or_else(|| Error::Key("invalid hex digit".into()))?;
        let lo = (chunk[1] as char).to_digit(16).ok_or_else(|| Error::Key("invalid hex digit".into()))?;
        out[idx] = ((hi << 4) | lo) as u8;
    }
    Ok(out)
}

fn read_bounded_file(path: &Path, max_bytes: u64, label: &str) -> Result<Vec<u8>> {
    let meta = std::fs::metadata(path).map_err(|e| io_error(path, &e))?;
    if meta.len() > max_bytes {
        return Err(Error::Value(format!("{} exceeds the {} byte maximum {label} size", path.display(), max_bytes)));
    }
    read(path)
}

fn push_unique_error(errors: &mut Vec<String>, msg: String) {
    if !errors.iter().any(|existing| existing == &msg) {
        errors.push(msg);
    }
}

/// Parses one or more trusted Ed25519 root public keys from either an inline 64-hex / 32-byte base64
/// public key string or a file path (raw key, `root_keys.toml`, Mistel `.pub`, or `mncf-keys/1` list).
pub fn parse_root_keys_map(input: &str) -> Result<HashMap<String, [u8; 32]>> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(Error::Key("root key input cannot be empty".into()));
    }
    if let Ok(pk) = parse_ed25519_pubkey(trimmed, "root_key") {
        return Ok(HashMap::from([(key_id(&pk), pk)]));
    }

    let bytes = read_bounded_file(Path::new(trimmed), MAX_CERT_FILE, "root key")?;
    match parse_root_keys_bytes(&bytes) {
        Ok(map) => Ok(map),
        Err(pnk_err) => {
            if let Ok(text) = std::str::from_utf8(&bytes) {
                if !text.contains('\r') {
                    if let Ok(trusted) = parse_keys(text, Some("root")) {
                        let mut map = HashMap::new();
                        for k in &trusted.keys {
                            let pk = parse_ed25519_pubkey(&k.public, "root_keys")?;
                            map.insert(k.key_id.clone(), pk);
                        }
                        if !map.is_empty() {
                            return Ok(map);
                        }
                    }
                }
            }
            Err(Error::Pnk(pnk_err))
        }
    }
}

/// Parses a single Ed25519 root public key from either an inline 64-hex / 32-byte base64 string or a key file.
pub fn parse_root_key_input(input: &str) -> Result<[u8; 32]> {
    let map = parse_root_keys_map(input)?;
    let mut keys: Vec<(&String, &[u8; 32])> = map.iter().collect();
    keys.sort_by_key(|(a, _)| *a);
    keys.first().map(|(_, pk)| **pk).ok_or_else(|| Error::Key("no Ed25519 root public key found".into()))
}

/// Parses a single subject Ed25519 public key from inline hex/base64 or a `.pub` / raw key file.
pub fn parse_pubkey_input(input: &str) -> Result<[u8; 32]> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(Error::Key("public key input cannot be empty".into()));
    }
    if let Ok(pk) = parse_ed25519_pubkey(trimmed, "subject_pubkey") {
        return Ok(pk);
    }
    let map = parse_root_keys_map(trimmed)?;
    if map.len() > 1 {
        return Err(Error::Key(format!(
            "{trimmed:?} contains multiple public keys; pass a single key file or inline key"
        )));
    }
    map.into_values().next().ok_or_else(|| Error::Key("no Ed25519 public key found".into()))
}

/// Reads an Ed25519 secret seed from either a Mistel `.key` TOML file or a raw 64-hex / 32-byte base64 seed file.
pub fn read_secret_seed_file(path: &Path) -> Result<Seed> {
    let meta = std::fs::metadata(path).map_err(|e| io_error(path, &e))?;
    if meta.len() > crate::keys::MAX_KEY_FILE {
        return Err(Error::Key(format!("{} is too large for a secret key file", path.display())));
    }
    let raw = Zeroizing::new(read(path)?);
    let text = Zeroizing::new(
        std::str::from_utf8(&raw)
            .map_err(|_| Error::Key(format!("{} is not valid UTF-8", path.display())))?
            .to_string(),
    );
    let trimmed = text.trim();
    if is_hex(trimmed, 64, 64, false) {
        return decode_hex_32(trimmed);
    }
    if !trimmed.is_empty()
        && (!trimmed.contains(['=', '\n', '[']) || (trimmed.ends_with('=') && !trimmed.contains('\n')))
    {
        if let Some(decoded) = mncf::base64::decode_canonical(trimmed).map(Zeroizing::new) {
            if decoded.len() == 32 {
                let mut seed = Zeroizing::new([0u8; 32]);
                seed.copy_from_slice(&decoded);
                return Ok(seed);
            }
        }
    }
    crate::keys::read_secret(path).map(|(_, seed)| seed)
}

/// Parses a revocation list from either `pnk-revocations/1` (verified against `root_keys` when supplied,
/// or validated structurally when `root_keys` is `None`) or `mncf-keys/1`.
pub fn parse_revoked_input(path: &Path, root_keys: Option<&HashMap<String, [u8; 32]>>) -> Result<HashSet<String>> {
    let bytes = read_bounded_file(path, MAX_CERT_FILE, "revocations")?;
    let text = mncf::decode(&bytes)?;
    let doc = mncf::parse_toml(&text)?;

    match doc.get("format").and_then(Value::as_str) {
        Some("pnk-revocations/1") => {
            if let Some(rk) = root_keys {
                let verified = parse_and_verify_revocations(&bytes, rk, &HashSet::new())?;
                return Ok(verified.key_id_set());
            }
            if doc.first_key() != Some("format") {
                return Err(Error::Value(
                    "revocations.toml must have `format = \"pnk-revocations/1\"` as its first key".into(),
                ));
            }
            let items = match (doc.get("revocations"), doc.get("revocation")) {
                (Some(_), Some(_)) => {
                    return Err(Error::Value(
                        "revocations.toml cannot define both [[revocations]] and [[revocation]]".into(),
                    ))
                }
                (Some(v), None) | (None, Some(v)) => {
                    v.as_array().ok_or_else(|| Error::Value("revocations must be an array of tables".into()))?
                }
                (None, None) => &[][..],
            };
            let mut ids = HashSet::with_capacity(items.len());
            for (idx, item) in items.iter().enumerate() {
                let tbl = item.as_table().ok_or_else(|| Error::Value(format!("revocations[{idx}] must be a table")))?;
                let kid = tbl
                    .get("key_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| Error::Value(format!("revocations[{idx}].key_id must be a string")))?;
                if !is_hex(kid, 16, 16, true) {
                    return Err(Error::Value(format!("revocations[{idx}].key_id must be 16 lower-case hex digits")));
                }
                if !ids.insert(kid.to_string()) {
                    return Err(Error::Value(format!("duplicate revocation entry for key_id {kid}")));
                }
                if let Some(rev_on) = tbl.get("revoked_on") {
                    let s = rev_on
                        .as_str()
                        .ok_or_else(|| Error::Value(format!("revocations[{idx}].revoked_on must be a string")))?;
                    if !is_valid_utc_date(s) {
                        return Err(Error::Value(format!("revocations[{idx}].revoked_on must be YYYY-MM-DD")));
                    }
                }
                if let Some(reason) = tbl.get("reason") {
                    if reason.as_str().is_none() {
                        return Err(Error::Value(format!("revocations[{idx}].reason must be a string")));
                    }
                }
            }
            Ok(ids)
        }
        Some("mncf-keys/1") => {
            if let Ok(list) = pnk::read_trust_list(&text) {
                return Ok(list.revoked);
            }
            if doc.first_key() != Some("format") {
                return Err(Error::Value(
                    "mncf-keys/1 file must have `format = \"mncf-keys/1\"` as its first key".into(),
                ));
            }
            let Some(rev_val) = doc.get("revoked") else {
                return Ok(HashSet::new());
            };
            let arr =
                rev_val.as_array().ok_or_else(|| Error::Value("mncf-keys/1 `revoked` must be an array".into()))?;
            let mut ids = HashSet::with_capacity(arr.len());
            for (idx, item) in arr.iter().enumerate() {
                let kid = match item {
                    Value::Str(s) => s.as_str(),
                    Value::Table(t) => t
                        .get("id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| Error::Value(format!("revoked[{idx}].id must be a string")))?,
                    _ => return Err(Error::Value(format!("revoked[{idx}] has unsupported type"))),
                };
                if !is_hex(kid, 16, 16, true) {
                    return Err(Error::Value(format!(
                        "revoked[{idx}] key_id {kid:?} must be 16 lower-case hex digits"
                    )));
                }
                ids.insert(kid.to_string());
            }
            Ok(ids)
        }
        _ => {
            Err(Error::Value("revocations file must specify format = \"pnk-revocations/1\" or \"mncf-keys/1\"".into()))
        }
    }
}

fn split_sig_trailer(text: &str) -> (&str, Vec<&str>) {
    let scan = text.strip_suffix('\n').unwrap_or(text);
    let mut sig_start = scan.len();
    let mut sig_lines_rev = Vec::new();
    let mut pos = scan.len();
    loop {
        let line_start = match scan[..pos].rfind('\n') {
            Some(idx) => idx + 1,
            None => 0,
        };
        let line = &scan[line_start..pos];
        if line.starts_with(SIG_PREFIX) {
            sig_lines_rev.push(line);
            sig_start = line_start;
            if line_start == 0 {
                break;
            }
            pos = line_start - 1;
        } else {
            break;
        }
    }
    sig_lines_rev.reverse();
    (&text[..sig_start], sig_lines_rev)
}

fn extract_trailer_key_ids(sig_lines: &[&str], errors: &mut Vec<String>) -> Vec<String> {
    let mut kids = Vec::new();
    for &line in sig_lines {
        let Some(rest) = line.strip_prefix(SIG_PREFIX) else {
            continue;
        };
        let parts: Vec<&str> = rest.split(' ').collect();
        if parts.len() != 3 || parts[0].is_empty() || parts[2].is_empty() {
            push_unique_error(errors, format!("signature: invalid signature header: {line:?}"));
            continue;
        }
        if !is_hex(parts[1], 16, 16, true) {
            push_unique_error(errors, format!("signature: key_id must be 16 lower-case hex digits: {line:?}"));
            continue;
        }
        kids.push(parts[1].to_string());
    }
    kids
}

fn populate_cert_body(body: &str, trailer_kids: &[String], info: &mut CertificateInfo) -> Option<[u8; 32]> {
    let doc = match mncf::parse_toml(body) {
        Ok(d) => d,
        Err(e) => {
            push_unique_error(&mut info.errors, e.to_string());
            return None;
        }
    };
    let fmt = doc.get("format").and_then(Value::as_str).map(str::to_string);
    info.format = fmt.clone();
    if doc.first_key() != Some("format") || fmt.as_deref() != Some("pnk-cert/1") {
        push_unique_error(
            &mut info.errors,
            "format: kit.cert must have `format = \"pnk-cert/1\"` as its first key".into(),
        );
    }

    let mut delegated_pubkey = None;
    let declared_kid = doc.get("delegated_key_id").and_then(Value::as_str);
    if let Some(kid) = declared_kid {
        info.delegated_key_id = Some(kid.to_string());
        if !is_hex(kid, 16, 16, true) {
            push_unique_error(
                &mut info.errors,
                "schema:cert.delegated_key_id: must be 16 lower-case hex digits".into(),
            );
        }
    } else {
        push_unique_error(&mut info.errors, "schema:cert.delegated_key_id: missing required string".into());
    }

    if let Some(pk_raw) = doc.get("delegated_pubkey").and_then(Value::as_str) {
        match parse_ed25519_pubkey(pk_raw, "cert.delegated_pubkey") {
            Ok(pk) => {
                let derived = key_id(&pk);
                info.delegated_pubkey_hex = Some(hex_encode(&pk));
                if let Some(kid) = declared_kid {
                    if kid != derived {
                        push_unique_error(
                            &mut info.errors,
                            format!(
                                "schema:cert.delegated_key_id: ({kid}) does not match SHA-256(delegated_pubkey) ({derived})"
                            ),
                        );
                    }
                } else {
                    info.delegated_key_id = Some(derived);
                }
                delegated_pubkey = Some(pk);
            }
            Err(e) => push_unique_error(&mut info.errors, e.to_string()),
        }
    } else {
        push_unique_error(&mut info.errors, "schema:cert.delegated_pubkey: missing required Ed25519 public key".into());
    }

    match doc.get("role").and_then(Value::as_str) {
        Some(role_str) => {
            if let Some(role) = DelegationRole::parse(role_str) {
                info.role = Some(role.as_str().to_string());
            } else {
                info.role = Some(role_str.to_string());
                push_unique_error(&mut info.errors, format!("schema:cert.role: unknown delegation role {role_str:?}"));
            }
        }
        None => push_unique_error(&mut info.errors, "schema:cert.role: missing required role".into()),
    }

    if let Some(scope_val) = doc.get("scope_title_ids") {
        match scope_val.str_list() {
            Some(ids) => {
                for tid in &ids {
                    if !is_hex(tid, 16, 16, false) {
                        push_unique_error(
                            &mut info.errors,
                            format!("schema:cert.scope_title_ids: entry {tid:?} must be 16 hex digits"),
                        );
                    }
                }
                info.scope_title_ids = ids;
            }
            None => {
                push_unique_error(&mut info.errors, "schema:cert.scope_title_ids: must be an array of strings".into())
            }
        }
    }

    for (key, target) in [("valid_from", &mut info.valid_from), ("expires_at", &mut info.expires_at)] {
        if let Some(val) = doc.get(key) {
            match val.as_str() {
                Some(s) => {
                    *target = Some(s.to_string());
                    if !is_valid_utc_date(s) {
                        push_unique_error(
                            &mut info.errors,
                            format!("schema:cert.{key}: must be a valid YYYY-MM-DD UTC date, got {s:?}"),
                        );
                    }
                }
                None => push_unique_error(&mut info.errors, format!("schema:cert.{key}: must be a string")),
            }
        }
    }
    if let (Some(vf), Some(ea)) = (info.valid_from.as_deref(), info.expires_at.as_deref()) {
        if is_valid_utc_date(vf) && is_valid_utc_date(ea) && vf > ea {
            push_unique_error(
                &mut info.errors,
                format!("schema:cert.expires_at: valid_from ({vf}) cannot be after expires_at ({ea})"),
            );
        }
    }

    if let Some(root_val) = doc.get("signed_by_root_key_id") {
        match root_val.as_str() {
            Some(s) => {
                info.signed_by_root_key_id = Some(s.to_string());
                if !is_hex(s, 16, 16, true) {
                    push_unique_error(
                        &mut info.errors,
                        "schema:cert.signed_by_root_key_id: must be 16 lower-case hex digits".into(),
                    );
                }
            }
            None => push_unique_error(&mut info.errors, "schema:cert.signed_by_root_key_id: must be a string".into()),
        }
    } else if let Some(first_kid) = trailer_kids.first() {
        info.signed_by_root_key_id = Some(first_kid.clone());
    }

    delegated_pubkey
}

/// Inspects and optionally verifies `kit.cert` (`pnk-cert/1`) bytes without panicking on malformed inputs.
pub fn inspect_kit_cert_bytes(
    cert_bytes: &[u8],
    root_keys: Option<&HashMap<String, [u8; 32]>>,
    revoked_ids: Option<&HashSet<String>>,
    at_date: Option<&str>,
) -> CertificateInfo {
    let clean_date = at_date.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let mut info = CertificateInfo { present: true, valid_at_date: clean_date.clone(), ..CertificateInfo::default() };
    let empty_revoked = HashSet::new();
    let revoked = revoked_ids.unwrap_or(&empty_revoked);

    if cert_bytes.len() as u64 > MAX_CERT_FILE {
        info.errors.push(format!("kit.cert exceeds maximum size of {MAX_CERT_FILE} bytes"));
        return info;
    }

    let text = match mncf::decode(cert_bytes) {
        Ok(t) => t,
        Err(e) => {
            info.errors.push(e.to_string());
            return info;
        }
    };
    let (body, sig_lines) = split_sig_trailer(&text);
    let trailer_kids = extract_trailer_key_ids(&sig_lines, &mut info.errors);

    if let Some(rk) = root_keys {
        match parse_and_verify_kit_cert(cert_bytes, rk, revoked) {
            Ok(cert) => {
                info.format = Some("pnk-cert/1".to_string());
                info.delegated_key_id = Some(cert.delegated_key_id);
                info.delegated_pubkey_hex = Some(hex_encode(&cert.delegated_pubkey));
                info.role = Some(cert.role.as_str().to_string());
                info.scope_title_ids = cert.scope_title_ids;
                info.valid_from = cert.valid_from;
                info.expires_at = cert.expires_at;
                info.signed_by_root_key_id = Some(cert.signed_by_root_key_id);
                info.root_trusted = Some(true);
            }
            Err(e) => {
                info.root_trusted = Some(false);
                if e.code == "revoked" {
                    info.revoked = true;
                }
                push_unique_error(&mut info.errors, e.to_string());
                if !sig_lines.is_empty() {
                    let _ = populate_cert_body(body, &trailer_kids, &mut info);
                }
            }
        }
    } else {
        if sig_lines.is_empty() {
            push_unique_error(&mut info.errors, "signature: missing # mncf-signature trailer".into());
        }
        let _ = populate_cert_body(body, &trailer_kids, &mut info);
    }

    if let Some(ref kid) = info.delegated_key_id {
        if revoked.contains(kid) {
            info.revoked = true;
            push_unique_error(&mut info.errors, format!("revoked: kit.cert delegated key {kid} is revoked"));
        }
    }
    if trailer_kids.iter().any(|kid| revoked.contains(kid))
        || info.signed_by_root_key_id.as_ref().is_some_and(|kid| revoked.contains(kid))
    {
        info.revoked = true;
        push_unique_error(&mut info.errors, "revoked: kit.cert root signing key is revoked".into());
    }

    if let Some(date) = clean_date.as_deref() {
        match check_date_window(info.valid_from.as_deref(), info.expires_at.as_deref(), Some(date), "kit.cert") {
            Ok(()) => info.date_valid = Some(true),
            Err(e) => {
                info.date_valid = Some(false);
                push_unique_error(&mut info.errors, e.to_string());
            }
        }
    } else if info.valid_from.is_none() && info.expires_at.is_none() && info.format.as_deref() == Some("pnk-cert/1") {
        info.date_valid = Some(true);
    }

    info
}

/// Reads a `kit.cert` file (max [`MAX_CERT_FILE`]) and inspects it via [`inspect_kit_cert_bytes`].
pub fn inspect_kit_cert_file(
    path: &Path,
    root_keys: Option<&HashMap<String, [u8; 32]>>,
    revoked_ids: Option<&HashSet<String>>,
    at_date: Option<&str>,
) -> Result<CertificateInfo> {
    let bytes = read_bounded_file(path, MAX_CERT_FILE, "kit.cert")?;
    Ok(inspect_kit_cert_bytes(&bytes, root_keys, revoked_ids, at_date))
}

/// Issues a signed `kit.cert` (`pnk-cert/1`) using an offline Ed25519 root seed (human-only CLI helper).
pub fn issue_kit_cert(
    root_seed: &[u8; 32],
    delegated_pubkey: [u8; 32],
    role: DelegationRole,
    scope_title_ids: Vec<String>,
    valid_from: Option<&str>,
    expires_at: Option<&str>,
) -> Result<Vec<u8>> {
    let scope_refs: Vec<&str> = scope_title_ids.iter().map(String::as_str).collect();
    let bytes = sign_kit_cert(root_seed, &delegated_pubkey, role, &scope_refs, valid_from, expires_at)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mncf::signature::public_key;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "mistel-kit-cert-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn issue_and_inspect_kit_cert_roundtrips_with_root_dates_and_revocations() {
        let root_seed = [0x11u8; 32];
        let root_vk = public_key(&root_seed);
        let root_kid = key_id(&root_vk);

        let sub_seed = [0x22u8; 32];
        let sub_vk = public_key(&sub_seed);
        let sub_kid = key_id(&sub_vk);

        let cert_bytes = issue_kit_cert(
            &root_seed,
            sub_vk,
            DelegationRole::OfficialCatalog,
            vec!["0100000000ABC000".to_string()],
            Some("2026-01-01"),
            Some("2026-12-31"),
        )
        .unwrap();

        // Inspect without root key -> fields populated, root_trusted = None.
        let unverified = inspect_kit_cert_bytes(&cert_bytes, None, None, Some("2026-06-15"));
        assert!(unverified.present);
        assert!(unverified.errors.is_empty(), "errors: {:?}", unverified.errors);
        assert_eq!(unverified.format.as_deref(), Some("pnk-cert/1"));
        assert_eq!(unverified.delegated_key_id.as_deref(), Some(sub_kid.as_str()));
        assert_eq!(unverified.role.as_deref(), Some("official_catalog"));
        assert_eq!(unverified.scope_title_ids, vec!["0100000000ABC000"]);
        assert_eq!(unverified.signed_by_root_key_id.as_deref(), Some(root_kid.as_str()));
        assert_eq!(unverified.root_trusted, None);
        assert_eq!(unverified.date_valid, Some(true));
        assert!(!unverified.revoked);

        // Inspect with trusted root key at valid date -> root_trusted = Some(true).
        let root_map = parse_root_keys_map(&hex_encode(&root_vk)).unwrap();
        let trusted = inspect_kit_cert_bytes(&cert_bytes, Some(&root_map), None, Some("2026-06-15"));
        assert!(trusted.errors.is_empty(), "errors: {:?}", trusted.errors);
        assert_eq!(trusted.root_trusted, Some(true));
        assert_eq!(trusted.date_valid, Some(true));

        // Expired date fails date window.
        let expired = inspect_kit_cert_bytes(&cert_bytes, Some(&root_map), None, Some("2027-01-01"));
        assert_eq!(expired.date_valid, Some(false));
        assert!(expired.errors.iter().any(|e| e.contains("expired")));

        // Revoked delegated key is flagged.
        let revoked = HashSet::from([sub_kid.clone()]);
        let rev_rep = inspect_kit_cert_bytes(&cert_bytes, Some(&root_map), Some(&revoked), Some("2026-06-15"));
        assert!(rev_rep.revoked);
        assert_eq!(rev_rep.root_trusted, Some(false));
        assert!(rev_rep.errors.iter().any(|e| e.contains("revoked")));
    }

    #[test]
    fn root_key_revocations_and_secret_seed_file_parsers_cover_all_formats() {
        let dir = temp_dir("parsers");
        let root_seed = [0x33u8; 32];
        let root_vk = public_key(&root_seed);
        let root_kid = key_id(&root_vk);

        // Inline hex and base64 root keys
        let hex_rk = hex_encode(&root_vk);
        let b64_rk = mncf::base64::encode(&root_vk);
        assert_eq!(parse_root_key_input(&hex_rk).unwrap(), root_vk);
        assert_eq!(parse_root_key_input(&b64_rk).unwrap(), root_vk);

        // root_keys.toml with [root_keys] table
        let rk_toml = dir.join("root_keys.toml");
        std::fs::write(&rk_toml, format!("[root_keys]\n{root_kid} = \"{b64_rk}\"\n")).unwrap();
        let rk_map = parse_root_keys_map(rk_toml.to_str().unwrap()).unwrap();
        assert_eq!(rk_map.get(&root_kid), Some(&root_vk));

        // Signed pnk-revocations/1
        let rev_body = "format = \"pnk-revocations/1\"\n\n[[revocations]]\nkey_id = \"0123456789abcdef\"\nrevoked_on = \"2026-05-01\"\nreason = \"compromised\"\n";
        let signed_rev = pnk::delegation::sign_signed_toml(&root_seed, rev_body.as_bytes()).unwrap();
        let rev_path = dir.join("revocations.toml");
        std::fs::write(&rev_path, &signed_rev).unwrap();
        assert_eq!(
            parse_revoked_input(&rev_path, Some(&rk_map)).unwrap(),
            HashSet::from(["0123456789abcdef".to_string()])
        );
        assert_eq!(parse_revoked_input(&rev_path, None).unwrap(), HashSet::from(["0123456789abcdef".to_string()]));

        // mncf-keys/1 with [[revoked]] and with revoked = [...]
        let mncf_rev = dir.join("trusted.toml");
        std::fs::write(&mncf_rev, "format = \"mncf-keys/1\"\n\n[[revoked]]\nid = \"fedcba9876543210\"\n").unwrap();
        assert_eq!(parse_revoked_input(&mncf_rev, None).unwrap(), HashSet::from(["fedcba9876543210".to_string()]));
        let mncf_rev_arr = dir.join("rev_arr.toml");
        std::fs::write(&mncf_rev_arr, "format = \"mncf-keys/1\"\nrevoked = [\"0011223344556677\"]\n").unwrap();
        assert_eq!(parse_revoked_input(&mncf_rev_arr, None).unwrap(), HashSet::from(["0011223344556677".to_string()]));

        // Secret seed files: .key, raw 64-hex, raw 32-byte base64
        let key_path = dir.join("Root.key");
        let pub_path = dir.join("Root.pub");
        std::fs::write(
            &key_path,
            format!(
                "algorithm = \"ed25519\"\nname = \"Root\"\nkey_id = \"{root_kid}\"\nsecret = \"{}\"\n",
                mncf::base64::encode(&root_seed)
            ),
        )
        .unwrap();
        std::fs::write(&pub_path, crate::keys::public_text("Root", &root_vk)).unwrap();
        assert_eq!(*read_secret_seed_file(&key_path).unwrap(), root_seed);
        assert_eq!(parse_pubkey_input(pub_path.to_str().unwrap()).unwrap(), root_vk);

        let hex_seed_path = dir.join("root.hex");
        std::fs::write(&hex_seed_path, format!("{}\n", hex_encode(&root_seed))).unwrap();
        assert_eq!(*read_secret_seed_file(&hex_seed_path).unwrap(), root_seed);

        let b64_seed_path = dir.join("root.b64");
        std::fs::write(&b64_seed_path, format!("{}\n", mncf::base64::encode(&root_seed))).unwrap();
        assert_eq!(*read_secret_seed_file(&b64_seed_path).unwrap(), root_seed);

        // Malformed cert does not panic and records errors
        let bad = inspect_kit_cert_bytes(b"not a cert\r\n", Some(&rk_map), None, None);
        assert!(bad.present);
        assert!(!bad.errors.is_empty());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
