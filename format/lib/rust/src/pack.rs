//! Packs (section 13): a ZIP file `.mncp` with a manifest `pack.toml` at its root.

use std::collections::{HashMap, HashSet};

use crate::model::{MncfError, SignatureResult};
use crate::signature::{self, sha256_hex, TrustList};
use crate::update::{self, Release, Update};
use crate::value::Value;
use crate::zip::{Archive, Entry};
use crate::{decode, parse_toml, MAX_FILE};

const PACK_KEYS: [&str; 10] =
    ["format", "name", "id", "authors", "about", "file_version", "signers", "update", "changes", "file"];
/// Entries of a pack.
pub const MAX_ENTRIES: usize = 4096;
/// Bytes of all the entries a reader reads from one pack.
pub const MAX_TOTAL: usize = 256 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct PackFile {
    pub path: String,
    pub sha256: String,
    pub data: Option<Vec<u8>>,
    /// ok, hash (the bytes differ from the manifest) or missing.
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct Pack {
    pub name: String,
    pub signature: SignatureResult,
    pub files: Vec<PackFile>,
    pub authors: Vec<String>,
    pub about: Option<String>,
    pub file_version: Option<String>,
    /// The pack's identity across its versions (section 17.6).
    pub id: Option<String>,
    pub signers: Vec<[u8; 32]>,
    pub update: Option<Update>,
    /// Change entries, newest first; their lists name paths.
    pub changes: Vec<Release>,
    pub warnings: Vec<String>,
}

impl Pack {
    /// Whether a runtime may apply the pack's files at all: not when the manifest's signature is bad.
    pub fn usable(&self) -> bool {
        self.signature.result != "invalid" && self.signature.result != "revoked"
    }
}

pub fn valid_path(path: &str) -> bool {
    !path.is_empty() && !path.contains('\\') && path.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}

fn zip_err(e: impl std::fmt::Display) -> MncfError {
    MncfError::new("zip", e.to_string())
}

/// The bytes of one entry. Only stored and deflated entries are read, so that every reader reads the same packs,
/// and none larger than MAX_FILE, whatever its header claims.
fn entry(archive: &Archive, e: &Entry, budget: &mut usize) -> Result<Vec<u8>, MncfError> {
    if !e.readable() {
        return Err(MncfError::new("zip", format!("{}: neither stored nor deflated, or encrypted", e.name)));
    }
    if e.size > MAX_FILE as u64 {
        return Err(MncfError::new("size", format!("{}: more than {} bytes", e.name, MAX_FILE)));
    }
    let data = archive.read(e, MAX_FILE + 1).map_err(|z| zip_err(format!("{}: {}", e.name, z.0)))?;
    if data.len() > MAX_FILE {
        return Err(MncfError::new("size", format!("{}: more than {} bytes", e.name, MAX_FILE)));
    }
    *budget += data.len();
    if *budget > MAX_TOTAL {
        return Err(MncfError::new("size", format!("the pack holds more than {} bytes", MAX_TOTAL)));
    }
    Ok(data)
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Reads a pack's bytes. Fails with MncfError when the pack cannot be used at all.
pub fn read_pack(data: &[u8], trust: Option<&TrustList>) -> Result<Pack, MncfError> {
    let archive = Archive::open(data).map_err(|z| zip_err(format!("not a ZIP file ({})", z.0)))?;
    let infos: Vec<&Entry> = archive.entries.iter().filter(|e| !e.name.ends_with('/')).collect();
    if infos.len() > MAX_ENTRIES {
        return Err(MncfError::new("size", format!("the pack has more than {} entries", MAX_ENTRIES)));
    }
    let mut budget = 0usize;
    let mut by_name: HashMap<&str, &Entry> = HashMap::new();
    for e in &infos {
        if by_name.insert(e.name.as_str(), e).is_some() {
            return Err(MncfError::new("zip", "two entries have the same name"));
        }
    }
    let Some(manifest) = by_name.get("pack.toml") else {
        return Err(MncfError::new("manifest", "there is no pack.toml at the root"));
    };
    let raw = entry(&archive, manifest, &mut budget)?;
    let text = decode(&raw).map_err(|e| MncfError::new("manifest", e.message))?;
    let doc = parse_toml(&text).map_err(|e| MncfError::new("manifest", e.message))?;
    if doc.first_key() != Some("format") || doc.get("format").and_then(Value::as_str) != Some("mncf-pack/1") {
        return Err(MncfError::new("format", "`format = \"mncf-pack/1\"` must be the first key of pack.toml"));
    }
    let mut warnings: Vec<String> =
        doc.keys().filter(|k| !PACK_KEYS.contains(k)).map(|k| format!("unknown-key:{}", k)).collect();
    let Some(name) = doc.get("name").and_then(Value::as_str) else {
        return Err(MncfError::new("schema:name", "`name` must be a string"));
    };
    let opt = |key: &str| -> Result<Option<String>, MncfError> {
        match doc.get(key) {
            None => Ok(None),
            Some(Value::Str(s)) => Ok(Some(s.clone())),
            Some(_) => Err(MncfError::new(format!("schema:{}", key), format!("`{}` must be a string", key))),
        }
    };
    let about = opt("about")?;
    let file_version = opt("file_version")?;
    let authors = match doc.get("authors") {
        None => Vec::new(),
        Some(v) => {
            v.str_list().ok_or_else(|| MncfError::new("schema:authors", "`authors` must be an array of strings"))?
        }
    };
    let signers = update::read_signers(&doc, &mut warnings);
    let keys = update::read_keys(&doc, &mut warnings, &|x: &Value| {
        x.as_str().is_some_and(|s| valid_path(s) && s != "pack.toml")
    });
    let sig = signature::check(&raw, trust, &signers);
    let entries = match doc.get("file") {
        Some(Value::Array(a)) if !a.is_empty() && a.iter().all(Value::is_table) => a,
        _ => return Err(MncfError::new("schema:file", "the manifest needs at least one [[file]]")),
    };
    let mut files = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for e in entries {
        let e = e.as_table().expect("checked");
        let Some(path) = e.get("path").and_then(Value::as_str) else {
            return Err(MncfError::new("schema:file.path", "`path` must be a string"));
        };
        if !valid_path(path) || path == "pack.toml" || seen.contains(path) {
            return Err(MncfError::new(format!("path:{}", path), format!("{:?} is not a usable path in a pack", path)));
        }
        let digest = match e.get("sha256").and_then(Value::as_str) {
            Some(d) if is_sha256(d) => d,
            _ => {
                return Err(MncfError::new(
                    "schema:file.sha256",
                    format!("{}: `sha256` must be 64 lower-case hexadecimal digits", path),
                ))
            }
        };
        for k in e.keys() {
            if k != "path" && k != "sha256" {
                warnings.push(format!("unknown-key:file.{}", k));
            }
        }
        seen.insert(path.to_string());
        let mut item = PackFile { path: path.to_string(), sha256: digest.to_string(), data: None, status: "ok".into() };
        match by_name.get(path) {
            None => item.status = "missing".into(),
            Some(found) => {
                let bytes = entry(&archive, found, &mut budget)?;
                if sha256_hex(&bytes) != digest {
                    item.status = "hash".into();
                } else {
                    item.data = Some(bytes);
                }
            }
        }
        files.push(item);
    }
    Ok(Pack {
        name: name.to_string(),
        signature: sig,
        files,
        authors,
        about,
        file_version,
        id: keys.id,
        signers,
        update: keys.update,
        changes: keys.changes,
        warnings,
    })
}
