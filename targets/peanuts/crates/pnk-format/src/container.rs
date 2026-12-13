//! Strict untrusted `.pnk` ZIP container reader/writer and canonical module/tree digest helpers.

use std::collections::{BTreeMap, HashSet};

use miniz_oxide::deflate::compress_to_vec;
pub use mncf::signature::sha256_hex;
use mncf::zip::{crc32, Archive, Entry};

use crate::error::PnkError;
use crate::guard::validate_zero_game_data;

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
        let refs: Vec<(&str, &[u8])> = self
            .entries
            .iter()
            .filter(|(path, _)| path.as_str() != "kit.toml" && path.as_str() != "kit.sig")
            .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
            .collect();
        canonical_tree_digest(&refs)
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

/// Computes canonical per-module SHA-256 digests for a set of `(path, bytes)` archive module entries.
pub fn canonical_tree_digest(files: &[(&str, &[u8])]) -> Result<BTreeMap<String, String>, PnkError> {
    let mut grouped: BTreeMap<String, Vec<(&str, &[u8])>> = BTreeMap::new();
    for &(path, bytes) in files {
        let module = module_for_path(path)
            .ok_or_else(|| PnkError::new("path", format!("{:?} does not belong to a recognized .pnk module", path)))?;
        grouped.entry(module.to_string()).or_default().push((path, bytes));
    }
    let mut digests = BTreeMap::new();
    for (module, mut list) in grouped {
        list.sort_by(|(a, _), (b, _)| a.as_bytes().cmp(b.as_bytes()));
        digests.insert(module, canonical_module_digest(&list));
    }
    Ok(digests)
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

/// Writes a deterministic `.pnk` ZIP archive enforcing `kit.toml` offset-0 stored, `kit.sig` second stored,
/// optional `compat.toml` third stored, path rules, zero-game-data rules, and size budgets.
pub fn write_container(
    kit_toml: &[u8],
    kit_sig: Option<&[u8]>,
    compat_toml: Option<&[u8]>,
    module_files: &[(&str, &[u8])],
) -> Result<Vec<u8>, PnkError> {
    let mut sorted_files = module_files.to_vec();
    sorted_files.sort_by(|(a, _), (b, _)| a.as_bytes().cmp(b.as_bytes()));

    let mut ordered: Vec<(&str, &[u8], bool)> = Vec::with_capacity(sorted_files.len() + 3);
    ordered.push(("kit.toml", kit_toml, false));
    if let Some(sig) = kit_sig {
        ordered.push(("kit.sig", sig, false));
    }
    if let Some(compat) = compat_toml {
        ordered.push(("compat.toml", compat, false));
    }

    let mut seen = HashSet::new();
    seen.insert("kit.toml");
    if kit_sig.is_some() {
        seen.insert("kit.sig");
    }
    if compat_toml.is_some() {
        seen.insert("compat.toml");
    }

    for &(path, bytes) in &sorted_files {
        if !is_valid_entry_path(path, false) {
            return Err(PnkError::new("path", format!("invalid entry path {:?}", path)));
        }
        validate_zero_game_data(path)?;
        if path == "kit.toml" || path == "kit.sig" || path == "compat.toml" {
            return Err(PnkError::new("zip", format!("{:?} must be passed via its dedicated header argument", path)));
        }
        if module_for_path(path).is_none() {
            return Err(PnkError::new("path", format!("{:?} does not belong to a recognized .pnk module", path)));
        }
        if !seen.insert(path) {
            return Err(PnkError::new("zip", format!("duplicate entry {:?}", path)));
        }
        ordered.push((path, bytes, true));
    }

    if ordered.len() > MAX_ENTRIES {
        return Err(PnkError::new("size", format!("archive exceeds {} entries", MAX_ENTRIES)));
    }

    let mut total_unpacked = 0usize;
    let mut out = Vec::new();
    let mut central = Vec::new();

    for &(name, data, allow_deflate) in &ordered {
        let single_limit = if is_manifest_or_tsv(name) { MAX_MANIFEST_BYTES } else { MAX_UNPACKED_BYTES };
        if data.len() > single_limit {
            return Err(PnkError::new("size", format!("{}: exceeds limit of {} bytes", name, single_limit)));
        }
        total_unpacked =
            total_unpacked.checked_add(data.len()).ok_or_else(|| PnkError::new("size", "unpacked size overflow"))?;
        if total_unpacked > MAX_UNPACKED_BYTES {
            return Err(PnkError::new("size", format!("archive unpacked size exceeds {} bytes", MAX_UNPACKED_BYTES)));
        }

        let offset =
            u32::try_from(out.len()).map_err(|_| PnkError::new("size", "archive offset exceeds 32-bit ZIP limit"))?;
        let crc = crc32(data);
        let (method, payload): (u16, Vec<u8>) = if allow_deflate {
            let deflated = compress_to_vec(data, 6);
            if deflated.len() < data.len() {
                (8, deflated)
            } else {
                (0, data.to_vec())
            }
        } else {
            (0, data.to_vec())
        };

        let packed_len = u32::try_from(payload.len())
            .map_err(|_| PnkError::new("size", format!("{}: compressed entry exceeds 32-bit ZIP limit", name)))?;
        let raw_len = u32::try_from(data.len())
            .map_err(|_| PnkError::new("size", format!("{}: uncompressed entry exceeds 32-bit ZIP limit", name)))?;
        let name_len = u16::try_from(name.len())
            .map_err(|_| PnkError::new("path", format!("{}: entry name exceeds 16-bit ZIP limit", name)))?;

        let mut head = Vec::with_capacity(26);
        head.extend_from_slice(&20u16.to_le_bytes());
        head.extend_from_slice(&0x0800u16.to_le_bytes());
        head.extend_from_slice(&method.to_le_bytes());
        head.extend_from_slice(&[0, 0, 0x21, 0]);
        head.extend_from_slice(&crc.to_le_bytes());
        head.extend_from_slice(&packed_len.to_le_bytes());
        head.extend_from_slice(&raw_len.to_le_bytes());
        head.extend_from_slice(&name_len.to_le_bytes());
        head.extend_from_slice(&0u16.to_le_bytes());

        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&head);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&payload);

        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&[20, 3]);
        central.extend_from_slice(&head);
        central.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        central.extend_from_slice(&(0o644u32 << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }

    let cd_offset = u32::try_from(out.len())
        .map_err(|_| PnkError::new("size", "central directory offset exceeds 32-bit ZIP limit"))?;
    let cd_size = u32::try_from(central.len())
        .map_err(|_| PnkError::new("size", "central directory exceeds 32-bit ZIP limit"))?;
    let count = u16::try_from(ordered.len())
        .map_err(|_| PnkError::new("size", "archive entry count exceeds 16-bit ZIP limit"))?;

    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&[0, 0]);

    if out.len() > MAX_ARCHIVE_BYTES {
        return Err(PnkError::new(
            "size",
            format!("archive ({} bytes) exceeds maximum size of {} bytes", out.len(), MAX_ARCHIVE_BYTES),
        ));
    }
    Ok(out)
}
