//! Strict untrusted `.pnk` ZIP container reader and canonical module digest calculator.

use std::collections::{BTreeMap, HashSet};

use mncf::signature::sha256_hex;
use mncf::zip::{Archive, Entry};

use crate::error::PnkError;

/// Maximum compressed `.pnk` archive size (64 MiB).
pub const MAX_ARCHIVE_BYTES: usize = 64 * 1024 * 1024;
/// Maximum total unpacked bytes across all archive entries (256 MiB).
pub const MAX_UNPACKED_BYTES: usize = 256 * 1024 * 1024;
/// Maximum unpacked bytes for any single manifest, TOML, signature, or TSV entry (16 MiB).
pub const MAX_MANIFEST_BYTES: usize = 16 * 1024 * 1024;
/// Maximum non-directory entries in a `.pnk` archive.
pub const MAX_ENTRIES: usize = 4096;
/// Maximum UTF-8 byte length of any archive entry path.
pub const MAX_PATH_BYTES: usize = 512;

/// Recognized top-level module names in a `.pnk` archive.
pub const KNOWN_MODULES: [&str; 10] =
    ["profile", "shaders", "seeds", "display", "presets", "ux", "content", "compat", "mods", "readers"];

/// Unpacked and structurally validated `.pnk` container.
#[derive(Debug, Clone)]
pub struct PnkContainer {
    pub entries: BTreeMap<String, Vec<u8>>,
}

impl PnkContainer {
    /// Raw bytes of `kit.toml`.
    pub fn kit_toml(&self) -> &[u8] {
        self.entries.get("kit.toml").map(Vec::as_slice).expect("validated container always has kit.toml")
    }

    /// Raw bytes of `kit.sig`, if present.
    pub fn kit_sig(&self) -> Option<&[u8]> {
        self.entries.get("kit.sig").map(Vec::as_slice)
    }

    /// Raw bytes of `compat.toml`, if present.
    pub fn compat_toml(&self) -> Option<&[u8]> {
        self.entries.get("compat.toml").map(Vec::as_slice)
    }

    /// Returns an entry by exact archive path.
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.entries.get(path).map(Vec::as_slice)
    }

    /// Maps each module present in the archive to its canonical SHA-256 digest.
    pub fn module_digests(&self) -> Result<BTreeMap<String, String>, PnkError> {
        let mut grouped: BTreeMap<String, Vec<(&str, &[u8])>> = BTreeMap::new();
        for (path, bytes) in &self.entries {
            if path == "kit.toml" || path == "kit.sig" {
                continue;
            }
            let module = module_for_path(path).ok_or_else(|| {
                PnkError::new("path", format!("{:?} does not belong to a recognized .pnk module", path))
            })?;
            grouped.entry(module.to_string()).or_default().push((path.as_str(), bytes.as_slice()));
        }
        let mut digests = BTreeMap::new();
        for (module, mut files) in grouped {
            files.sort_by(|(a, _), (b, _)| a.as_bytes().cmp(b.as_bytes()));
            digests.insert(module, canonical_module_digest(&files));
        }
        Ok(digests)
    }
}

/// Computes the canonical SHA-256 hex digest of a sorted `(path, bytes)` list for one module.
pub fn canonical_module_digest(sorted_files: &[(&str, &[u8])]) -> String {
    let mut manifest = Vec::new();
    for &(path, bytes) in sorted_files {
        let hex = sha256_hex(bytes);
        manifest.extend_from_slice(hex.as_bytes());
        manifest.extend_from_slice(b"  ");
        manifest.extend_from_slice(path.as_bytes());
        manifest.push(b'\n');
    }
    sha256_hex(&manifest)
}

/// Maps an archive file path (other than `kit.toml` and `kit.sig`) to its owning module name.
pub fn module_for_path(path: &str) -> Option<&'static str> {
    if path == "compat.toml" {
        return Some("compat");
    }
    let (head, rest) = path.split_once('/')?;
    if rest.is_empty() {
        return None;
    }
    KNOWN_MODULES.iter().copied().find(|&m| m != "compat" && m == head)
}

/// Validates a `.pnk` archive entry path (forbids traversal, backslashes, leading slashes, control chars).
pub fn is_valid_entry_path(path: &str, allow_dir_slash: bool) -> bool {
    if path.is_empty() || path.len() > MAX_PATH_BYTES {
        return false;
    }
    if path.contains('\\') || path.starts_with('/') {
        return false;
    }
    if path.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return false;
    }
    let trimmed = if allow_dir_slash { path.strip_suffix('/').unwrap_or(path) } else { path };
    if trimmed.is_empty() {
        return false;
    }
    trimmed.split('/').all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

fn is_manifest_or_tsv(path: &str) -> bool {
    path == "kit.sig" || path.ends_with(".toml") || path.ends_with(".tsv")
}

fn read_checked_entry(archive: &Archive<'_>, entry: &Entry, total_unpacked: &mut usize) -> Result<Vec<u8>, PnkError> {
    if !entry.readable() {
        return Err(PnkError::new("zip", format!("{}: unsupported compression method or encrypted entry", entry.name)));
    }
    if entry.method == 0 && entry.compressed_size != entry.size {
        return Err(PnkError::new("zip", format!("{}: stored entry size mismatch", entry.name)));
    }
    let single_limit = if is_manifest_or_tsv(&entry.name) { MAX_MANIFEST_BYTES } else { MAX_UNPACKED_BYTES };
    if entry.size > single_limit as u64 {
        return Err(PnkError::new("size", format!("{}: exceeds unpacked limit of {} bytes", entry.name, single_limit)));
    }
    let bytes =
        archive.read(entry, single_limit + 1).map_err(|e| PnkError::new("zip", format!("{}: {}", entry.name, e.0)))?;
    if bytes.len() > single_limit {
        return Err(PnkError::new("size", format!("{}: exceeds unpacked limit of {} bytes", entry.name, single_limit)));
    }
    if bytes.len() as u64 != entry.size {
        return Err(PnkError::new("zip", format!("{}: unpacked size differs from central directory", entry.name)));
    }
    *total_unpacked =
        total_unpacked.checked_add(bytes.len()).ok_or_else(|| PnkError::new("size", "unpacked size overflow"))?;
    if *total_unpacked > MAX_UNPACKED_BYTES {
        return Err(PnkError::new("size", format!("archive unpacked size exceeds {} bytes", MAX_UNPACKED_BYTES)));
    }
    Ok(bytes)
}

/// Opens and validates an untrusted `.pnk` ZIP archive in memory.
pub fn open_container(data: &[u8]) -> Result<PnkContainer, PnkError> {
    if data.len() > MAX_ARCHIVE_BYTES {
        return Err(PnkError::new("size", format!("archive exceeds {} bytes", MAX_ARCHIVE_BYTES)));
    }
    if !data.starts_with(b"PK\x03\x04") {
        return Err(PnkError::new("zip", "archive must begin with local file header for kit.toml at offset 0"));
    }
    let archive = Archive::open(data).map_err(|e| PnkError::new("zip", e.0))?;
    if archive.entries.is_empty() {
        return Err(PnkError::new("zip", "archive is empty"));
    }

    let first = &archive.entries[0];
    if first.name != "kit.toml" {
        return Err(PnkError::new("zip", "kit.toml must be the first ZIP entry"));
    }
    if first.header_offset() != 0 {
        return Err(PnkError::new("zip", "kit.toml local header must start at offset 0"));
    }
    if first.method != 0 || (first.flags & 1) != 0 {
        return Err(PnkError::new("zip", "kit.toml must be stored uncompressed (method 0) and unencrypted"));
    }

    if let Some(sig_pos) = archive.entries.iter().position(|e| e.name == "kit.sig") {
        if sig_pos != 1 {
            return Err(PnkError::new("zip", "kit.sig must be the second ZIP entry when present"));
        }
        let sig_entry = &archive.entries[1];
        if sig_entry.method != 0 || (sig_entry.flags & 1) != 0 {
            return Err(PnkError::new("zip", "kit.sig must be stored uncompressed (method 0) and unencrypted"));
        }
    }

    let mut entries = BTreeMap::new();
    let mut seen_dirs = HashSet::new();
    let mut total_unpacked = 0usize;
    let mut file_count = 0usize;

    for e in &archive.entries {
        if e.name.ends_with('/') {
            if !is_valid_entry_path(&e.name, true) {
                return Err(PnkError::new("path", format!("invalid directory path {:?}", e.name)));
            }
            if !seen_dirs.insert(e.name.clone()) {
                return Err(PnkError::new("zip", format!("duplicate directory entry {:?}", e.name)));
            }
            continue;
        }
        if !is_valid_entry_path(&e.name, false) {
            return Err(PnkError::new("path", format!("invalid entry path {:?}", e.name)));
        }
        file_count += 1;
        if file_count > MAX_ENTRIES {
            return Err(PnkError::new("size", format!("archive exceeds {} entries", MAX_ENTRIES)));
        }
        if entries.contains_key(&e.name) {
            return Err(PnkError::new("zip", format!("duplicate entry {:?}", e.name)));
        }
        let bytes = read_checked_entry(&archive, e, &mut total_unpacked)?;
        entries.insert(e.name.clone(), bytes);
    }

    Ok(PnkContainer { entries })
}
