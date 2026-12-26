//! Declarative, zero-game-data, conflict-free structured content patch and merge engine.
//!
//! Supports Nintendo `MSBT` (`MsgStdBn`, little-endian and big-endian UTF-16/UTF-8),
//! Nintendo `BYML` (`BY`/`YB`, versions 2..=7), Nintendo `SARC` (`SFAT`/`SFNT`) containers
//! with transparent `Yaz0` decompression and repacking, structured `JSON` merge/path patching,
//! and `INI` (`ue_ini`) section/key patching driven by `mistel-content-patch/1` TOML recipes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mncf::signature::sha256_hex;
use mncf::value::{Table as TomlTable, Value as TomlValue};
use serde::{Deserialize, Serialize};
use serde_json::{Map as JsonMap, Value as JsonValue};

use crate::error::{io_error, read, write_atomic, Error, Result};

/// Maximum size of a single input content file or archive (64 MiB).
pub const MAX_CONTENT_FILE_BYTES: usize = 64 * 1024 * 1024;
/// Maximum size of a Yaz0-decompressed payload (64 MiB).
pub const MAX_YAZ0_UNCOMPRESSED_BYTES: usize = 64 * 1024 * 1024;
/// Maximum number of entries in a SARC archive.
pub const MAX_SARC_ENTRIES: usize = 16_384;
/// Maximum number of text entries in an MSBT binary.
pub const MAX_MSBT_ENTRIES: usize = 65_536;
/// Maximum number of sections in an MSBT binary.
pub const MAX_MSBT_SECTIONS: usize = 64;
/// Maximum number of label hash buckets in an MSBT `LBL1` section.
pub const MAX_MSBT_BUCKETS: usize = 65_536;
/// Maximum recursion depth when parsing or serializing nested `BYML` containers.
pub const MAX_BYML_DEPTH: usize = 64;
/// Maximum number of entries in a single `BYML` array, hash, or string table.
pub const MAX_BYML_CONTAINER_ENTRIES: usize = 1_000_000;

/// Byte order used by Nintendo binary formats (`MSBT`, `SARC`, `BYML`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Endian {
    Little,
    Big,
}

impl Endian {
    pub(crate) fn from_bom(b0: u8, b1: u8) -> Option<Self> {
        match [b0, b1] {
            [0xFF, 0xFE] => Some(Self::Little),
            [0xFE, 0xFF] => Some(Self::Big),
            _ => None,
        }
    }

    pub(crate) fn bom_bytes(self) -> [u8; 2] {
        match self {
            Self::Little => [0xFF, 0xFE],
            Self::Big => [0xFE, 0xFF],
        }
    }

    pub(crate) fn read_u16(self, bytes: &[u8]) -> u16 {
        let arr = [bytes[0], bytes[1]];
        match self {
            Self::Little => u16::from_le_bytes(arr),
            Self::Big => u16::from_be_bytes(arr),
        }
    }

    pub(crate) fn read_u32(self, bytes: &[u8]) -> u32 {
        let arr = [bytes[0], bytes[1], bytes[2], bytes[3]];
        match self {
            Self::Little => u32::from_le_bytes(arr),
            Self::Big => u32::from_be_bytes(arr),
        }
    }

    pub(crate) fn write_u16(self, v: u16, out: &mut Vec<u8>) {
        match self {
            Self::Little => out.extend_from_slice(&v.to_le_bytes()),
            Self::Big => out.extend_from_slice(&v.to_be_bytes()),
        }
    }

    pub(crate) fn write_u32(self, v: u32, out: &mut Vec<u8>) {
        match self {
            Self::Little => out.extend_from_slice(&v.to_le_bytes()),
            Self::Big => out.extend_from_slice(&v.to_be_bytes()),
        }
    }

    fn read_u64(self, bytes: &[u8]) -> u64 {
        let arr = [bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7]];
        match self {
            Self::Little => u64::from_le_bytes(arr),
            Self::Big => u64::from_be_bytes(arr),
        }
    }

    fn write_u64(self, v: u64, out: &mut Vec<u8>) {
        match self {
            Self::Little => out.extend_from_slice(&v.to_le_bytes()),
            Self::Big => out.extend_from_slice(&v.to_be_bytes()),
        }
    }

    fn read_u24(self, bytes: &[u8]) -> u32 {
        match self {
            Self::Little => u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0]),
            Self::Big => u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]]),
        }
    }

    fn write_u24(self, v: u32, out: &mut Vec<u8>) {
        match self {
            Self::Little => {
                let le = v.to_le_bytes();
                out.extend_from_slice(&le[0..3]);
            }
            Self::Big => {
                let be = v.to_be_bytes();
                out.extend_from_slice(&be[1..4]);
            }
        }
    }
}

fn align_up(value: usize, align: usize) -> usize {
    if align <= 1 {
        return value;
    }
    let rem = value % align;
    if rem == 0 {
        value
    } else {
        value.saturating_add(align - rem)
    }
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

// ---------------------------------------------------------------------------
// Yaz0 compression / decompression
// ---------------------------------------------------------------------------

/// Metadata preserved from a `Yaz0` container header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Yaz0Header {
    pub uncompressed_size: u32,
    pub alignment: u32,
    pub reserved: u32,
}

/// Returns true if `data` begins with a `Yaz0` magic header.
pub fn is_yaz0(data: &[u8]) -> bool {
    data.len() >= 16 && &data[0..4] == b"Yaz0"
}

/// Decompresses a `Yaz0` buffer safely with bounds and budget checks.
pub fn decompress_yaz0(data: &[u8]) -> Result<(Vec<u8>, Yaz0Header)> {
    if data.len() < 16 || &data[0..4] != b"Yaz0" {
        return Err(Error::Value("invalid Yaz0 header".into()));
    }
    let uncompressed_size = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
    let alignment = u32::from_be_bytes([data[8], data[9], data[10], data[11]]);
    let reserved = u32::from_be_bytes([data[12], data[13], data[14], data[15]]);
    let target_len = uncompressed_size as usize;
    if target_len > MAX_YAZ0_UNCOMPRESSED_BYTES {
        return Err(Error::Value(format!(
            "Yaz0 uncompressed size {} exceeds {} byte limit",
            target_len, MAX_YAZ0_UNCOMPRESSED_BYTES
        )));
    }

    let mut out = Vec::with_capacity(target_len.min(1024 * 1024));
    let mut src = 16usize;

    while out.len() < target_len {
        let code = *data.get(src).ok_or_else(|| Error::Value("truncated Yaz0 code byte".into()))?;
        src += 1;
        for bit in (0..8).rev() {
            if out.len() >= target_len {
                break;
            }
            if (code & (1u8 << bit)) != 0 {
                let b = *data.get(src).ok_or_else(|| Error::Value("truncated Yaz0 literal byte".into()))?;
                src += 1;
                out.push(b);
            } else {
                let b1 = *data.get(src).ok_or_else(|| Error::Value("truncated Yaz0 back-reference".into()))?;
                let b2 = *data.get(src + 1).ok_or_else(|| Error::Value("truncated Yaz0 back-reference".into()))?;
                src += 2;
                let dist = ((usize::from(b1 & 0x0F) << 8) | usize::from(b2)) + 1;
                let nibble = usize::from(b1 >> 4);
                let len = if nibble == 0 {
                    let b3 = *data.get(src).ok_or_else(|| Error::Value("truncated Yaz0 extended length".into()))?;
                    src += 1;
                    usize::from(b3) + 0x12
                } else {
                    nibble + 2
                };
                if dist > out.len() {
                    return Err(Error::Value("Yaz0 back-reference distance exceeds output buffer".into()));
                }
                let copy_len = len.min(target_len - out.len());
                for _ in 0..copy_len {
                    let idx = out.len() - dist;
                    let byte = out[idx];
                    out.push(byte);
                }
            }
        }
    }

    Ok((out, Yaz0Header { uncompressed_size, alignment, reserved }))
}

/// Compresses `data` into a valid `Yaz0` container using bounded sliding-window LZ77 matching.
pub fn compress_yaz0(data: &[u8], alignment: u32, reserved: u32) -> Result<Vec<u8>> {
    let uncompressed_size =
        u32::try_from(data.len()).map_err(|_| Error::Value("input exceeds Yaz0 u32 size limit".into()))?;
    let mut out = Vec::with_capacity(16 + data.len());
    out.extend_from_slice(b"Yaz0");
    out.extend_from_slice(&uncompressed_size.to_be_bytes());
    out.extend_from_slice(&alignment.to_be_bytes());
    out.extend_from_slice(&reserved.to_be_bytes());

    if data.is_empty() {
        return Ok(out);
    }

    const HASH_BITS: usize = 12;
    const HASH_SIZE: usize = 1 << HASH_BITS;
    const MAX_DIST: usize = 4096;
    const MAX_LEN: usize = 0xFF + 0x12; // 273
    const MAX_CHAIN: usize = 32;

    let hash3 = |slice: &[u8], i: usize| -> usize {
        let a = usize::from(slice[i]);
        let b = usize::from(slice[i + 1]);
        let c = usize::from(slice[i + 2]);
        ((a << 4) ^ (b << 2) ^ c) & (HASH_SIZE - 1)
    };

    let mut head = vec![u32::MAX; HASH_SIZE];
    let mut prev = vec![u32::MAX; data.len()];

    let mut pos = 0usize;
    let mut group_buf = Vec::with_capacity(24);

    while pos < data.len() {
        let mut code_byte = 0u8;
        group_buf.clear();

        for bit in (0..8).rev() {
            if pos >= data.len() {
                break;
            }
            let mut best_len = 0usize;
            let mut best_dist = 0usize;

            if pos + 3 <= data.len() {
                let h = hash3(data, pos);
                let mut cand = head[h];
                let mut steps = 0usize;
                let max_match = MAX_LEN.min(data.len() - pos);

                while cand != u32::MAX && steps < MAX_CHAIN {
                    let cpos = cand as usize;
                    let dist = pos - cpos;
                    if dist > MAX_DIST {
                        break;
                    }
                    if data[cpos] == data[pos] && data[cpos + 1] == data[pos + 1] && data[cpos + 2] == data[pos + 2] {
                        let mut mlen = 3usize;
                        while mlen < max_match && data[cpos + mlen] == data[pos + mlen] {
                            mlen += 1;
                        }
                        if mlen > best_len {
                            best_len = mlen;
                            best_dist = dist;
                            if best_len == max_match {
                                break;
                            }
                        }
                    }
                    cand = prev[cpos];
                    steps += 1;
                }
            }

            if best_len >= 3 {
                let d = best_dist - 1;
                if best_len >= 0x12 {
                    let b1 = ((d >> 8) & 0x0F) as u8;
                    let b2 = (d & 0xFF) as u8;
                    let b3 = (best_len - 0x12) as u8;
                    group_buf.push(b1);
                    group_buf.push(b2);
                    group_buf.push(b3);
                } else {
                    let b1 = ((((best_len - 2) as u8) << 4) & 0xF0) | (((d >> 8) & 0x0F) as u8);
                    let b2 = (d & 0xFF) as u8;
                    group_buf.push(b1);
                    group_buf.push(b2);
                }
                for step in 0..best_len {
                    let p = pos + step;
                    if p + 3 <= data.len() {
                        let h = hash3(data, p);
                        prev[p] = head[h];
                        head[h] = p as u32;
                    }
                }
                pos += best_len;
            } else {
                code_byte |= 1u8 << bit;
                group_buf.push(data[pos]);
                if pos + 3 <= data.len() {
                    let h = hash3(data, pos);
                    prev[pos] = head[h];
                    head[h] = pos as u32;
                }
                pos += 1;
            }
        }

        out.push(code_byte);
        out.extend_from_slice(&group_buf);
    }

    Ok(out)
}

// ---------------------------------------------------------------------------
// Nintendo SARC archive (`SARC` + `SFAT` + `SFNT`)
// ---------------------------------------------------------------------------

/// One member file inside a Nintendo `SARC` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SarcEntry {
    pub name: Option<String>,
    pub hash: u32,
    pub flags: u8,
    pub data: Vec<u8>,
    pub alignment: usize,
}

/// Parsed Nintendo `SARC` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SarcArchive {
    pub endian: Endian,
    pub version: u16,
    pub reserved: u16,
    pub hash_key: u32,
    pub data_alignment: usize,
    pub entries: Vec<SarcEntry>,
}

/// Standard Nintendo `SARC` filename hash.
pub fn sarc_name_hash(name: &str, hash_key: u32) -> u32 {
    let mut h: u32 = 0;
    for b in name.as_bytes() {
        let signed = (*b as i8) as i32 as u32;
        h = h.wrapping_mul(hash_key).wrapping_add(signed);
    }
    h
}

fn inferred_alignment(offset: usize) -> usize {
    if offset == 0 {
        return 4;
    }
    let tz = offset.trailing_zeros().min(12); // cap at 4096
    (1usize << tz).max(4)
}

/// Returns true if `data` begins with a `SARC` magic header.
pub fn is_sarc(data: &[u8]) -> bool {
    data.len() >= 20 && &data[0..4] == b"SARC"
}

fn normalize_archive_member(path: &str) -> String {
    let replaced = path.replace('\\', "/");
    replaced.trim_start_matches("./").trim_start_matches('/').to_string()
}

impl SarcArchive {
    /// Creates an empty little-endian or big-endian `SARC` archive (useful for tests and tools).
    pub fn new(endian: Endian) -> Self {
        Self { endian, version: 0x0100, reserved: 0, hash_key: 0x0000_0065, data_alignment: 0x10, entries: Vec::new() }
    }

    /// Adds a named member entry to the archive.
    pub fn add_entry(&mut self, name: impl Into<String>, data: Vec<u8>) {
        let name = name.into();
        let hash = sarc_name_hash(&name, self.hash_key);
        self.entries.push(SarcEntry { name: Some(name), hash, flags: 1, data, alignment: 4 });
    }

    /// Parses a `SARC` archive from untrusted bytes.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 20 || &data[0..4] != b"SARC" {
            return Err(Error::Value("invalid SARC header".into()));
        }
        let endian =
            Endian::from_bom(data[6], data[7]).ok_or_else(|| Error::Value("invalid SARC byte-order mark".into()))?;
        let header_len = usize::from(endian.read_u16(&data[4..6]));
        if header_len < 20 || header_len > data.len() {
            return Err(Error::Value("invalid SARC header length".into()));
        }
        let file_size = endian.read_u32(&data[8..12]) as usize;
        let data_offset = endian.read_u32(&data[12..16]) as usize;
        let version = endian.read_u16(&data[16..18]);
        let reserved = endian.read_u16(&data[18..20]);

        if file_size > data.len() || data_offset > data.len() {
            return Err(Error::Value("SARC file_size or data_offset exceeds buffer".into()));
        }

        let sfat_pos = header_len;
        if sfat_pos.checked_add(12).is_none_or(|end| end > data.len()) || &data[sfat_pos..sfat_pos + 4] != b"SFAT" {
            return Err(Error::Value("missing or truncated SFAT section".into()));
        }
        let sfat_header_len = usize::from(endian.read_u16(&data[sfat_pos + 4..sfat_pos + 6]));
        let node_count = usize::from(endian.read_u16(&data[sfat_pos + 6..sfat_pos + 8]));
        let hash_key = endian.read_u32(&data[sfat_pos + 8..sfat_pos + 12]);
        if sfat_header_len < 12 || node_count > MAX_SARC_ENTRIES {
            return Err(Error::Value("invalid SFAT header or entry count".into()));
        }

        let nodes_start = sfat_pos.checked_add(sfat_header_len).ok_or_else(|| Error::Value("SFAT overflow".into()))?;
        let nodes_bytes = node_count.checked_mul(16).ok_or_else(|| Error::Value("SFAT node size overflow".into()))?;
        let sfnt_pos =
            nodes_start.checked_add(nodes_bytes).ok_or_else(|| Error::Value("SFNT offset overflow".into()))?;
        if sfnt_pos.checked_add(8).is_none_or(|end| end > data.len()) || &data[sfnt_pos..sfnt_pos + 4] != b"SFNT" {
            return Err(Error::Value("missing or truncated SFNT section".into()));
        }
        let sfnt_header_len = usize::from(endian.read_u16(&data[sfnt_pos + 4..sfnt_pos + 6]));
        if sfnt_header_len < 8 {
            return Err(Error::Value("invalid SFNT header length".into()));
        }
        let sfnt_names_start =
            sfnt_pos.checked_add(sfnt_header_len).ok_or_else(|| Error::Value("SFNT names overflow".into()))?;
        if sfnt_names_start > data_offset {
            return Err(Error::Value("SFNT extends past SARC data_offset".into()));
        }

        let mut entries = Vec::with_capacity(node_count);
        for i in 0..node_count {
            let npos = nodes_start + i * 16;
            let hash = endian.read_u32(&data[npos..npos + 4]);
            let attr = endian.read_u32(&data[npos + 4..npos + 8]);
            let begin = endian.read_u32(&data[npos + 8..npos + 12]) as usize;
            let end = endian.read_u32(&data[npos + 12..npos + 16]) as usize;

            if begin > end {
                return Err(Error::Value(format!("SARC entry {i} has begin > end")));
            }
            let abs_start =
                data_offset.checked_add(begin).ok_or_else(|| Error::Value("SARC data start overflow".into()))?;
            let abs_end = data_offset.checked_add(end).ok_or_else(|| Error::Value("SARC data end overflow".into()))?;
            if abs_end > data.len() {
                return Err(Error::Value(format!("SARC entry {i} data exceeds archive length")));
            }

            let flags = ((attr >> 24) & 0xFF) as u8;
            let name = if flags != 0 {
                let rel_name_off = ((attr & 0x00FF_FFFF) as usize)
                    .checked_mul(4)
                    .ok_or_else(|| Error::Value("SFNT name offset overflow".into()))?;
                let name_start = sfnt_names_start
                    .checked_add(rel_name_off)
                    .ok_or_else(|| Error::Value("SFNT name start overflow".into()))?;
                if name_start >= data_offset {
                    return Err(Error::Value(format!("SARC entry {i} filename offset out of range")));
                }
                let nul_rel = data[name_start..data_offset]
                    .iter()
                    .position(|&b| b == 0)
                    .ok_or_else(|| Error::Value(format!("SARC entry {i} filename is not NUL-terminated")))?;
                let s = std::str::from_utf8(&data[name_start..name_start + nul_rel])
                    .map_err(|_| Error::Value(format!("SARC entry {i} filename is not valid UTF-8")))?;
                Some(s.to_string())
            } else {
                None
            };

            let alignment = inferred_alignment(abs_start).min(0x100);
            entries.push(SarcEntry { name, hash, flags, data: data[abs_start..abs_end].to_vec(), alignment });
        }

        let data_alignment = inferred_alignment(data_offset).clamp(0x10, 0x100);
        Ok(Self { endian, version, reserved, hash_key, data_alignment, entries })
    }

    /// Finds an entry index by normalized member path.
    pub fn find_entry_index(&self, target: &str) -> Option<usize> {
        let want = normalize_archive_member(target);
        self.entries.iter().position(|e| e.name.as_deref().is_some_and(|n| normalize_archive_member(n) == want))
    }

    /// Serializes the `SARC` archive back to bytes while preserving untouched entries byte-for-byte.
    pub fn serialize(&self) -> Result<Vec<u8>> {
        let node_count =
            u16::try_from(self.entries.len()).map_err(|_| Error::Value("SARC entry count exceeds u16 limit".into()))?;

        // Build SFNT string table and record per-node attributes.
        let mut sfnt_table = Vec::new();
        let mut attrs = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            if let Some(ref name) = entry.name {
                let off = sfnt_table.len();
                let words = u32::try_from(off / 4)
                    .map_err(|_| Error::Value("SFNT string table exceeds offset limit".into()))?;
                if words > 0x00FF_FFFF {
                    return Err(Error::Value("SFNT string table exceeds 24-bit offset limit".into()));
                }
                let flags = if entry.flags == 0 { 1u8 } else { entry.flags };
                attrs.push((u32::from(flags) << 24) | words);
                sfnt_table.extend_from_slice(name.as_bytes());
                sfnt_table.push(0);
                while sfnt_table.len() % 4 != 0 {
                    sfnt_table.push(0);
                }
            } else {
                attrs.push(0);
            }
        }

        let header_and_tables = 20 + 12 + self.entries.len() * 16 + 8 + sfnt_table.len();
        let data_offset = align_up(header_and_tables, self.data_alignment.max(0x10));

        // Lay out entry data payloads with preserved alignment.
        let mut data_section = Vec::new();
        let mut ranges = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let align = entry.alignment.max(4);
            let abs = data_offset + data_section.len();
            let aligned_abs = align_up(abs, align);
            data_section.resize(aligned_abs - data_offset, 0);
            let begin = data_section.len();
            data_section.extend_from_slice(&entry.data);
            let end = data_section.len();
            let begin_u32 = u32::try_from(begin).map_err(|_| Error::Value("SARC data exceeds u32".into()))?;
            let end_u32 = u32::try_from(end).map_err(|_| Error::Value("SARC data exceeds u32".into()))?;
            ranges.push((begin_u32, end_u32));
        }

        let total_size = data_offset + data_section.len();
        let total_size_u32 = u32::try_from(total_size).map_err(|_| Error::Value("SARC archive exceeds u32".into()))?;
        let data_offset_u32 =
            u32::try_from(data_offset).map_err(|_| Error::Value("SARC data offset exceeds u32".into()))?;

        let mut out = Vec::with_capacity(total_size);
        // SARC header (20 bytes)
        out.extend_from_slice(b"SARC");
        self.endian.write_u16(0x0014, &mut out);
        out.extend_from_slice(&self.endian.bom_bytes());
        self.endian.write_u32(total_size_u32, &mut out);
        self.endian.write_u32(data_offset_u32, &mut out);
        self.endian.write_u16(self.version, &mut out);
        self.endian.write_u16(self.reserved, &mut out);

        // SFAT header (12 bytes)
        out.extend_from_slice(b"SFAT");
        self.endian.write_u16(0x000C, &mut out);
        self.endian.write_u16(node_count, &mut out);
        self.endian.write_u32(self.hash_key, &mut out);

        // SFAT nodes
        for (i, entry) in self.entries.iter().enumerate() {
            let hash = match &entry.name {
                Some(name) => sarc_name_hash(name, self.hash_key),
                None => entry.hash,
            };
            self.endian.write_u32(hash, &mut out);
            self.endian.write_u32(attrs[i], &mut out);
            self.endian.write_u32(ranges[i].0, &mut out);
            self.endian.write_u32(ranges[i].1, &mut out);
        }

        // SFNT header (8 bytes) + string table
        out.extend_from_slice(b"SFNT");
        self.endian.write_u16(0x0008, &mut out);
        self.endian.write_u16(0, &mut out);
        out.extend_from_slice(&sfnt_table);

        // Pad to data_offset and append data section
        out.resize(data_offset, 0);
        out.extend_from_slice(&data_section);
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// Nintendo MSBT (`MsgStdBn`) parser, serializer, and label-level patcher
// ---------------------------------------------------------------------------

/// One label entry inside an MSBT `LBL1` hash bucket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MsbtLabel {
    pub name: String,
    pub index: u32,
}

/// Parsed MSBT `LBL1` section preserving bucket count and layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MsbtLbl1 {
    pub reserved: [u8; 8],
    pub buckets: Vec<Vec<MsbtLabel>>,
}

/// Parsed MSBT `TXT2` section preserving raw entry bytes for untouched entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MsbtTxt2 {
    pub reserved: [u8; 8],
    pub entries: Vec<Vec<u8>>,
}

/// One section of an `MSBT` file in original section order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MsbtSection {
    Lbl1(MsbtLbl1),
    Txt2(MsbtTxt2),
    Other { magic: [u8; 4], reserved: [u8; 8], data: Vec<u8> },
}

/// Parsed Nintendo `MSBT` (`MsgStdBn`) message binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MsbtFile {
    pub endian: Endian,
    pub unk0: [u8; 2],
    /// `0` = UTF-8, `1` = UTF-16 (standard).
    pub encoding: u8,
    pub version: u8,
    pub unk1: [u8; 2],
    pub header_reserved: [u8; 10],
    pub sections: Vec<MsbtSection>,
}

/// Returns true if `data` begins with the `MsgStdBn` magic header.
pub fn is_msbt(data: &[u8]) -> bool {
    data.len() >= 32 && &data[0..8] == b"MsgStdBn"
}

/// Standard Nintendo LMS `LBL1` hash function (`0x492` multiplier).
pub fn msbt_label_hash(label: &str, bucket_count: usize) -> usize {
    let mut h: u32 = 0;
    for b in label.as_bytes() {
        h = h.wrapping_mul(0x0492).wrapping_add(u32::from(*b));
    }
    (h as usize) % bucket_count.max(1)
}

fn scan_utf16_msbt_end(payload: &[u8], start: usize, endian: Endian) -> usize {
    let mut pos = start;
    while pos + 2 <= payload.len() {
        let code = endian.read_u16(&payload[pos..pos + 2]);
        pos += 2;
        match code {
            0x0000 => return pos,
            0x000E => {
                // Control tag: group (u16), tag (u16), param_len (u16 bytes), params
                if pos + 6 > payload.len() {
                    return payload.len();
                }
                let param_len = usize::from(endian.read_u16(&payload[pos + 4..pos + 6]));
                pos = (pos + 6).saturating_add(param_len).min(payload.len());
            }
            0x000F => {
                // Closing control tag: group (u16), tag (u16)
                pos = pos.saturating_add(4).min(payload.len());
            }
            _ => {}
        }
    }
    payload.len()
}

fn decode_msbt_raw(raw: &[u8], encoding: u8, endian: Endian) -> String {
    if encoding == 0 {
        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        return String::from_utf8_lossy(&raw[..end]).into_owned();
    }
    let mut out = String::new();
    let mut units = Vec::new();
    let flush_units = |units: &mut Vec<u16>, out: &mut String| {
        if !units.is_empty() {
            out.push_str(&String::from_utf16_lossy(units));
            units.clear();
        }
    };

    let mut pos = 0usize;
    while pos + 2 <= raw.len() {
        let code = endian.read_u16(&raw[pos..pos + 2]);
        pos += 2;
        match code {
            0x0000 => break,
            0x000E => {
                flush_units(&mut units, &mut out);
                if pos + 6 > raw.len() {
                    break;
                }
                let group = endian.read_u16(&raw[pos..pos + 2]);
                let tag = endian.read_u16(&raw[pos + 2..pos + 4]);
                let param_len = usize::from(endian.read_u16(&raw[pos + 4..pos + 6]));
                pos += 6;
                let param_end = pos.saturating_add(param_len).min(raw.len());
                out.push_str(&format!("[tag:{group:04x}:{tag:04x}]"));
                pos = param_end;
            }
            0x000F => {
                flush_units(&mut units, &mut out);
                if pos + 4 > raw.len() {
                    break;
                }
                let group = endian.read_u16(&raw[pos..pos + 2]);
                let tag = endian.read_u16(&raw[pos + 2..pos + 4]);
                pos += 4;
                out.push_str(&format!("[/tag:{group:04x}:{tag:04x}]"));
            }
            _ => units.push(code),
        }
    }
    flush_units(&mut units, &mut out);
    out
}

fn encode_msbt_text(text: &str, encoding: u8, endian: Endian) -> Vec<u8> {
    if encoding == 0 {
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(0);
        return bytes;
    }
    let mut bytes = Vec::with_capacity((text.len() + 1) * 2);
    for unit in text.encode_utf16() {
        endian.write_u16(unit, &mut bytes);
    }
    endian.write_u16(0, &mut bytes);
    bytes
}

impl MsbtFile {
    /// Constructs a new UTF-16 `MSBT` file with the given byte order, bucket count, and entries.
    pub fn new_utf16(endian: Endian, bucket_count: usize, entries: &[(&str, &str)]) -> Self {
        let bucket_count = bucket_count.clamp(1, MAX_MSBT_BUCKETS);
        let mut buckets = vec![Vec::new(); bucket_count];
        let mut raw_entries = Vec::with_capacity(entries.len());
        for (idx, &(label, text)) in entries.iter().enumerate() {
            let b = msbt_label_hash(label, bucket_count);
            buckets[b].push(MsbtLabel { name: label.to_string(), index: idx as u32 });
            raw_entries.push(encode_msbt_text(text, 1, endian));
        }
        Self {
            endian,
            unk0: [0, 0],
            encoding: 1,
            version: 3,
            unk1: [0, 0],
            header_reserved: [0; 10],
            sections: vec![
                MsbtSection::Lbl1(MsbtLbl1 { reserved: [0; 8], buckets }),
                MsbtSection::Txt2(MsbtTxt2 { reserved: [0; 8], entries: raw_entries }),
            ],
        }
    }

    /// Parses an `MSBT` (`MsgStdBn`) binary from untrusted bytes.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 32 || &data[0..8] != b"MsgStdBn" {
            return Err(Error::Value("invalid MSBT header (expected MsgStdBn)".into()));
        }
        let endian =
            Endian::from_bom(data[8], data[9]).ok_or_else(|| Error::Value("invalid MSBT byte-order mark".into()))?;
        let unk0 = [data[10], data[11]];
        let encoding = data[12];
        if encoding > 1 {
            return Err(Error::Value(format!("unsupported MSBT encoding byte {encoding}")));
        }
        let version = data[13];
        let section_count = usize::from(endian.read_u16(&data[14..16]));
        if section_count > MAX_MSBT_SECTIONS {
            return Err(Error::Value(format!("MSBT section count {section_count} exceeds limit")));
        }
        let unk1 = [data[16], data[17]];
        let declared_size = endian.read_u32(&data[18..22]) as usize;
        if declared_size > data.len() {
            return Err(Error::Value("MSBT declared file size exceeds input length".into()));
        }
        let mut header_reserved = [0u8; 10];
        header_reserved.copy_from_slice(&data[22..32]);

        let limit = if declared_size >= 32 { declared_size } else { data.len() };
        let mut pos = 32usize;
        let mut sections = Vec::with_capacity(section_count);

        for sec_idx in 0..section_count {
            if pos.checked_add(16).is_none_or(|end| end > limit) {
                return Err(Error::Value(format!("truncated MSBT section {sec_idx} header")));
            }
            let magic = [data[pos], data[pos + 1], data[pos + 2], data[pos + 3]];
            let sec_size = endian.read_u32(&data[pos + 4..pos + 8]) as usize;
            let mut reserved = [0u8; 8];
            reserved.copy_from_slice(&data[pos + 8..pos + 16]);
            let payload_start = pos + 16;
            let payload_end =
                payload_start.checked_add(sec_size).ok_or_else(|| Error::Value("MSBT section size overflow".into()))?;
            if payload_end > limit {
                return Err(Error::Value(format!("truncated MSBT section {sec_idx} payload")));
            }
            let payload = &data[payload_start..payload_end];

            let section = match &magic {
                b"LBL1" => MsbtSection::Lbl1(parse_lbl1(payload, reserved, endian)?),
                b"TXT2" => MsbtSection::Txt2(parse_txt2(payload, reserved, encoding, endian)?),
                _ => MsbtSection::Other { magic, reserved, data: payload.to_vec() },
            };
            sections.push(section);

            // Advance past 16-byte section alignment padding (0xAB), tolerating unpadded final section.
            let padded_end = align_up(payload_end, 16);
            pos = padded_end.min(limit);
        }

        Ok(Self { endian, unk0, encoding, version, unk1, header_reserved, sections })
    }

    /// Lists all labeled entries in deterministic label order.
    pub fn list_entries(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        let Some(txt2) = self.txt2() else {
            return out;
        };
        if let Some(lbl1) = self.lbl1() {
            for bucket in &lbl1.buckets {
                for label in bucket {
                    if let Some(raw) = txt2.entries.get(label.index as usize) {
                        out.insert(label.name.clone(), decode_msbt_raw(raw, self.encoding, self.endian));
                    }
                }
            }
        } else {
            for (idx, raw) in txt2.entries.iter().enumerate() {
                out.insert(idx.to_string(), decode_msbt_raw(raw, self.encoding, self.endian));
            }
        }
        out
    }

    /// Returns the decoded text for `label`, if present.
    pub fn get_label(&self, label: &str) -> Option<String> {
        let idx = self.find_label_index(label)?;
        let raw = self.txt2()?.entries.get(idx)?;
        Some(decode_msbt_raw(raw, self.encoding, self.endian))
    }

    /// Returns the raw entry bytes for `label`, if present.
    pub fn get_label_raw(&self, label: &str) -> Option<&[u8]> {
        let idx = self.find_label_index(label)?;
        self.txt2()?.entries.get(idx).map(Vec::as_slice)
    }

    /// Sets or inserts a label entry, returning the previous decoded value (if it existed).
    pub fn set_label(&mut self, label: &str, new_text: &str) -> Result<Option<String>> {
        let encoding = self.encoding;
        let endian = self.endian;
        let encoded = encode_msbt_text(new_text, encoding, endian);

        if let Some(idx) = self.find_label_index(label) {
            let txt2 = self.txt2_mut().ok_or_else(|| Error::Value("MSBT has no TXT2 section".into()))?;
            let slot = txt2
                .entries
                .get_mut(idx)
                .ok_or_else(|| Error::Value(format!("MSBT label {label:?} points to out-of-range TXT2 index {idx}")))?;
            let prev = decode_msbt_raw(slot, encoding, endian);
            *slot = encoded;
            return Ok(Some(prev));
        }

        // Insert a brand-new label and append its TXT2 entry without disturbing existing indices.
        if label.len() > u8::MAX as usize {
            return Err(Error::Value(format!("MSBT label {label:?} exceeds 255-byte LBL1 limit")));
        }
        let new_index = {
            let txt2 = self.txt2_mut().ok_or_else(|| Error::Value("MSBT has no TXT2 section".into()))?;
            if txt2.entries.len() >= MAX_MSBT_ENTRIES {
                return Err(Error::Value("MSBT TXT2 entry count limit exceeded".into()));
            }
            let idx = txt2.entries.len() as u32;
            txt2.entries.push(encoded);
            idx
        };
        let lbl1 = self.lbl1_mut().ok_or_else(|| Error::Value("MSBT has no LBL1 section".into()))?;
        if lbl1.buckets.is_empty() {
            lbl1.buckets.push(Vec::new());
        }
        let bucket_idx = msbt_label_hash(label, lbl1.buckets.len());
        lbl1.buckets[bucket_idx].push(MsbtLabel { name: label.to_string(), index: new_index });
        Ok(None)
    }

    /// Serializes the `MSBT` file back to bytes with 16-byte `0xAB` section alignment padding.
    pub fn serialize(&self) -> Result<Vec<u8>> {
        let section_count = u16::try_from(self.sections.len())
            .map_err(|_| Error::Value("MSBT section count exceeds u16 limit".into()))?;
        let mut body = Vec::new();
        for section in &self.sections {
            let (magic, reserved, payload) = match section {
                MsbtSection::Lbl1(l) => (*b"LBL1", l.reserved, serialize_lbl1(l, self.endian)?),
                MsbtSection::Txt2(t) => (*b"TXT2", t.reserved, serialize_txt2(t, self.endian)?),
                MsbtSection::Other { magic, reserved, data } => (*magic, *reserved, data.clone()),
            };
            let sec_size = u32::try_from(payload.len())
                .map_err(|_| Error::Value("MSBT section payload exceeds u32 limit".into()))?;
            body.extend_from_slice(&magic);
            self.endian.write_u32(sec_size, &mut body);
            body.extend_from_slice(&reserved);
            body.extend_from_slice(&payload);
            while body.len() % 16 != 0 {
                body.push(0xAB);
            }
        }

        let total_size =
            u32::try_from(32 + body.len()).map_err(|_| Error::Value("MSBT total size exceeds u32 limit".into()))?;
        let mut out = Vec::with_capacity(total_size as usize);
        out.extend_from_slice(b"MsgStdBn");
        out.extend_from_slice(&self.endian.bom_bytes());
        out.extend_from_slice(&self.unk0);
        out.push(self.encoding);
        out.push(self.version);
        self.endian.write_u16(section_count, &mut out);
        out.extend_from_slice(&self.unk1);
        self.endian.write_u32(total_size, &mut out);
        out.extend_from_slice(&self.header_reserved);
        out.extend_from_slice(&body);
        Ok(out)
    }

    fn lbl1(&self) -> Option<&MsbtLbl1> {
        self.sections.iter().find_map(|s| match s {
            MsbtSection::Lbl1(l) => Some(l),
            _ => None,
        })
    }

    fn lbl1_mut(&mut self) -> Option<&mut MsbtLbl1> {
        self.sections.iter_mut().find_map(|s| match s {
            MsbtSection::Lbl1(l) => Some(l),
            _ => None,
        })
    }

    fn txt2(&self) -> Option<&MsbtTxt2> {
        self.sections.iter().find_map(|s| match s {
            MsbtSection::Txt2(t) => Some(t),
            _ => None,
        })
    }

    fn txt2_mut(&mut self) -> Option<&mut MsbtTxt2> {
        self.sections.iter_mut().find_map(|s| match s {
            MsbtSection::Txt2(t) => Some(t),
            _ => None,
        })
    }

    fn find_label_index(&self, label: &str) -> Option<usize> {
        if let Some(lbl1) = self.lbl1() {
            for bucket in &lbl1.buckets {
                for entry in bucket {
                    if entry.name == label {
                        return Some(entry.index as usize);
                    }
                }
            }
            None
        } else {
            label.parse::<usize>().ok()
        }
    }
}

fn parse_lbl1(payload: &[u8], reserved: [u8; 8], endian: Endian) -> Result<MsbtLbl1> {
    if payload.len() < 4 {
        return Err(Error::Value("truncated MSBT LBL1 section".into()));
    }
    let bucket_count = endian.read_u32(&payload[0..4]) as usize;
    if bucket_count == 0 || bucket_count > MAX_MSBT_BUCKETS {
        return Err(Error::Value(format!("invalid MSBT LBL1 bucket count {bucket_count}")));
    }
    let table_end = 4usize
        .checked_add(bucket_count.checked_mul(8).ok_or_else(|| Error::Value("LBL1 table overflow".into()))?)
        .ok_or_else(|| Error::Value("LBL1 table overflow".into()))?;
    if table_end > payload.len() {
        return Err(Error::Value("truncated MSBT LBL1 bucket table".into()));
    }

    let mut buckets = Vec::with_capacity(bucket_count);
    let mut total_labels = 0usize;
    for b in 0..bucket_count {
        let base = 4 + b * 8;
        let count = endian.read_u32(&payload[base..base + 4]) as usize;
        let mut pos = endian.read_u32(&payload[base + 4..base + 8]) as usize;
        total_labels = total_labels.saturating_add(count);
        if total_labels > MAX_MSBT_ENTRIES {
            return Err(Error::Value("MSBT LBL1 label count exceeds limit".into()));
        }
        let mut items = Vec::with_capacity(count);
        for _ in 0..count {
            let name_len =
                usize::from(*payload.get(pos).ok_or_else(|| Error::Value("truncated LBL1 label length".into()))?);
            pos += 1;
            let name_end = pos.checked_add(name_len).ok_or_else(|| Error::Value("LBL1 label overflow".into()))?;
            let idx_end = name_end.checked_add(4).ok_or_else(|| Error::Value("LBL1 index overflow".into()))?;
            if idx_end > payload.len() {
                return Err(Error::Value("truncated LBL1 label entry".into()));
            }
            let name = std::str::from_utf8(&payload[pos..name_end])
                .map_err(|_| Error::Value("LBL1 label is not valid UTF-8".into()))?
                .to_string();
            let index = endian.read_u32(&payload[name_end..idx_end]);
            items.push(MsbtLabel { name, index });
            pos = idx_end;
        }
        buckets.push(items);
    }
    Ok(MsbtLbl1 { reserved, buckets })
}

fn serialize_lbl1(lbl1: &MsbtLbl1, endian: Endian) -> Result<Vec<u8>> {
    let bucket_count =
        u32::try_from(lbl1.buckets.len()).map_err(|_| Error::Value("LBL1 bucket count exceeds u32".into()))?;
    let header_len = 4 + lbl1.buckets.len() * 8;
    let mut entries_blob = Vec::new();
    let mut bucket_headers = Vec::with_capacity(lbl1.buckets.len());

    for bucket in &lbl1.buckets {
        let offset = u32::try_from(header_len + entries_blob.len())
            .map_err(|_| Error::Value("LBL1 offset exceeds u32".into()))?;
        let count = u32::try_from(bucket.len()).map_err(|_| Error::Value("LBL1 bucket size exceeds u32".into()))?;
        bucket_headers.push((count, offset));
        for label in bucket {
            let len = u8::try_from(label.name.len())
                .map_err(|_| Error::Value(format!("LBL1 label {:?} exceeds 255 bytes", label.name)))?;
            entries_blob.push(len);
            entries_blob.extend_from_slice(label.name.as_bytes());
            endian.write_u32(label.index, &mut entries_blob);
        }
    }

    let mut out = Vec::with_capacity(header_len + entries_blob.len());
    endian.write_u32(bucket_count, &mut out);
    for (count, offset) in bucket_headers {
        endian.write_u32(count, &mut out);
        endian.write_u32(offset, &mut out);
    }
    out.extend_from_slice(&entries_blob);
    Ok(out)
}

fn parse_txt2(payload: &[u8], reserved: [u8; 8], encoding: u8, endian: Endian) -> Result<MsbtTxt2> {
    if payload.len() < 4 {
        return Err(Error::Value("truncated MSBT TXT2 section".into()));
    }
    let count = endian.read_u32(&payload[0..4]) as usize;
    if count > MAX_MSBT_ENTRIES {
        return Err(Error::Value(format!("MSBT TXT2 entry count {count} exceeds limit")));
    }
    let table_end = 4usize
        .checked_add(count.checked_mul(4).ok_or_else(|| Error::Value("TXT2 offset table overflow".into()))?)
        .ok_or_else(|| Error::Value("TXT2 offset table overflow".into()))?;
    if table_end > payload.len() {
        return Err(Error::Value("truncated MSBT TXT2 offset table".into()));
    }

    let mut offsets = Vec::with_capacity(count);
    for i in 0..count {
        let off = endian.read_u32(&payload[4 + i * 4..8 + i * 4]) as usize;
        if off < table_end || off > payload.len() {
            return Err(Error::Value(format!("MSBT TXT2 entry {i} offset {off} out of range")));
        }
        offsets.push(off);
    }

    let monotonic = offsets.windows(2).all(|w| w[0] <= w[1]);
    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let start = offsets[i];
        let end = if monotonic {
            if i + 1 < count {
                offsets[i + 1]
            } else {
                payload.len()
            }
        } else if encoding == 0 {
            payload[start..].iter().position(|&b| b == 0).map_or(payload.len(), |p| start + p + 1)
        } else {
            scan_utf16_msbt_end(payload, start, endian)
        };
        entries.push(payload[start..end].to_vec());
    }

    Ok(MsbtTxt2 { reserved, entries })
}

fn serialize_txt2(txt2: &MsbtTxt2, endian: Endian) -> Result<Vec<u8>> {
    let count = u32::try_from(txt2.entries.len()).map_err(|_| Error::Value("TXT2 entry count exceeds u32".into()))?;
    let table_len = 4 + txt2.entries.len() * 4;
    let mut offsets = Vec::with_capacity(txt2.entries.len());
    let mut blob = Vec::new();

    for entry in &txt2.entries {
        let off = u32::try_from(table_len + blob.len()).map_err(|_| Error::Value("TXT2 offset exceeds u32".into()))?;
        offsets.push(off);
        blob.extend_from_slice(entry);
    }

    let mut out = Vec::with_capacity(table_len + blob.len());
    endian.write_u32(count, &mut out);
    for off in offsets {
        endian.write_u32(off, &mut out);
    }
    out.extend_from_slice(&blob);
    Ok(out)
}

/// Convenience helper: parses an `MSBT` byte slice and lists all `(label, text)` entries.
pub fn list_msbt_entries(data: &[u8]) -> Result<BTreeMap<String, String>> {
    Ok(MsbtFile::parse(data)?.list_entries())
}

// ---------------------------------------------------------------------------
// Nintendo BYML (`BY`/`YB`, versions 2..=7) parser, serializer, and path merger
// ---------------------------------------------------------------------------

const BYML_TYPE_STRING: u8 = 0xA0;
const BYML_TYPE_ARRAY: u8 = 0xC0;
const BYML_TYPE_HASH: u8 = 0xC1;
const BYML_TYPE_STRING_TABLE: u8 = 0xC2;
const BYML_TYPE_BOOL: u8 = 0xD0;
const BYML_TYPE_INT: u8 = 0xD1;
const BYML_TYPE_FLOAT: u8 = 0xD2;
const BYML_TYPE_UINT: u8 = 0xD3;
const BYML_TYPE_INT64: u8 = 0xD4;
const BYML_TYPE_UINT64: u8 = 0xD5;
const BYML_TYPE_DOUBLE: u8 = 0xD6;
const BYML_TYPE_NULL: u8 = 0xFF;

/// Typed value node inside a Nintendo `BYML` (`BY`/`YB`) document.
#[derive(Debug, Clone, PartialEq)]
pub enum BymlValue {
    Null,
    Bool(bool),
    Int(i32),
    Float(f32),
    UInt(u32),
    Int64(i64),
    UInt64(u64),
    Double(f64),
    String(String),
    Array(Vec<BymlValue>),
    Hash(BTreeMap<String, BymlValue>),
}

/// Parsed Nintendo `BYML` (`BY`/`YB`) binary parameter document.
#[derive(Debug, Clone, PartialEq)]
pub struct BymlFile {
    pub endian: Endian,
    pub version: u16,
    pub root: BymlValue,
}

/// Returns true if `data` begins with a valid `BYML` (`BY`/`YB`) header and version `2..=7`.
pub fn is_byml(data: &[u8]) -> bool {
    if data.len() < 16 {
        return false;
    }
    let endian = match &data[0..2] {
        b"BY" => Endian::Big,
        b"YB" => Endian::Little,
        _ => return false,
    };
    let version = endian.read_u16(&data[2..4]);
    (2..=7).contains(&version)
}

fn parse_byml_string_table(data: &[u8], offset: usize, endian: Endian) -> Result<Vec<String>> {
    if offset.checked_add(4).is_none_or(|end| end > data.len()) {
        return Err(Error::Value("truncated BYML string table header".into()));
    }
    if data[offset] != BYML_TYPE_STRING_TABLE {
        return Err(Error::Value(format!(
            "expected BYML string table (0xC2) at offset {offset:#x}, found {:#04x}",
            data[offset]
        )));
    }
    let count = endian.read_u24(&data[offset + 1..offset + 4]) as usize;
    if count > MAX_BYML_CONTAINER_ENTRIES {
        return Err(Error::Value(format!("BYML string table count {count} exceeds limit")));
    }
    let table_bytes = (count + 1)
        .checked_mul(4)
        .and_then(|n| offset.checked_add(4 + n))
        .ok_or_else(|| Error::Value("BYML string table offset overflow".into()))?;
    if table_bytes > data.len() {
        return Err(Error::Value("truncated BYML string table offsets".into()));
    }

    let mut offsets = Vec::with_capacity(count + 1);
    for i in 0..=count {
        let pos = offset + 4 + i * 4;
        offsets.push(endian.read_u32(&data[pos..pos + 4]) as usize);
    }

    let mut strings = Vec::with_capacity(count);
    for i in 0..count {
        let start_rel = offsets[i];
        let end_rel = offsets[i + 1];
        if start_rel > end_rel {
            return Err(Error::Value(format!("BYML string table entry {i} has decreasing offset")));
        }
        let abs_start =
            offset.checked_add(start_rel).ok_or_else(|| Error::Value("BYML string offset overflow".into()))?;
        let abs_end = offset.checked_add(end_rel).ok_or_else(|| Error::Value("BYML string end overflow".into()))?;
        if abs_end > data.len() {
            return Err(Error::Value(format!("BYML string table entry {i} exceeds buffer")));
        }
        let slice = &data[abs_start..abs_end];
        let nul_pos = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
        let s = std::str::from_utf8(&slice[..nul_pos])
            .map_err(|_| Error::Value(format!("BYML string table entry {i} is not valid UTF-8")))?;
        strings.push(s.to_string());
    }
    Ok(strings)
}

fn parse_byml_node_ref(
    data: &[u8],
    node_type: u8,
    val_u32: u32,
    endian: Endian,
    hash_keys: &[String],
    strings: &[String],
    depth: usize,
) -> Result<BymlValue> {
    if depth > MAX_BYML_DEPTH {
        return Err(Error::Value("BYML container nesting exceeds depth limit".into()));
    }
    match node_type {
        BYML_TYPE_NULL | 0x00 => Ok(BymlValue::Null),
        BYML_TYPE_BOOL => Ok(BymlValue::Bool(val_u32 != 0)),
        BYML_TYPE_INT => Ok(BymlValue::Int(val_u32 as i32)),
        BYML_TYPE_FLOAT => Ok(BymlValue::Float(f32::from_bits(val_u32))),
        BYML_TYPE_UINT => Ok(BymlValue::UInt(val_u32)),
        BYML_TYPE_STRING => {
            let idx = val_u32 as usize;
            let s = strings.get(idx).ok_or_else(|| Error::Value(format!("BYML string index {idx} out of range")))?;
            Ok(BymlValue::String(s.clone()))
        }
        BYML_TYPE_INT64 => {
            let off = val_u32 as usize;
            if off.checked_add(8).is_none_or(|end| end > data.len()) {
                return Err(Error::Value("truncated BYML Int64 node".into()));
            }
            Ok(BymlValue::Int64(endian.read_u64(&data[off..off + 8]) as i64))
        }
        BYML_TYPE_UINT64 => {
            let off = val_u32 as usize;
            if off.checked_add(8).is_none_or(|end| end > data.len()) {
                return Err(Error::Value("truncated BYML UInt64 node".into()));
            }
            Ok(BymlValue::UInt64(endian.read_u64(&data[off..off + 8])))
        }
        BYML_TYPE_DOUBLE => {
            let off = val_u32 as usize;
            if off.checked_add(8).is_none_or(|end| end > data.len()) {
                return Err(Error::Value("truncated BYML Double node".into()));
            }
            Ok(BymlValue::Double(f64::from_bits(endian.read_u64(&data[off..off + 8]))))
        }
        BYML_TYPE_ARRAY => parse_byml_array(data, val_u32 as usize, endian, hash_keys, strings, depth + 1),
        BYML_TYPE_HASH => parse_byml_hash(data, val_u32 as usize, endian, hash_keys, strings, depth + 1),
        other => Err(Error::Value(format!("unsupported BYML node type {other:#04x}"))),
    }
}

fn parse_byml_array(
    data: &[u8],
    offset: usize,
    endian: Endian,
    hash_keys: &[String],
    strings: &[String],
    depth: usize,
) -> Result<BymlValue> {
    if depth > MAX_BYML_DEPTH {
        return Err(Error::Value("BYML container nesting exceeds depth limit".into()));
    }
    if offset.checked_add(4).is_none_or(|end| end > data.len()) {
        return Err(Error::Value("truncated BYML array header".into()));
    }
    if data[offset] != BYML_TYPE_ARRAY {
        return Err(Error::Value(format!("expected BYML array (0xC0) at {offset:#x}")));
    }
    let count = endian.read_u24(&data[offset + 1..offset + 4]) as usize;
    if count > MAX_BYML_CONTAINER_ENTRIES {
        return Err(Error::Value(format!("BYML array count {count} exceeds limit")));
    }
    let types_start = offset + 4;
    let types_end = types_start.checked_add(count).ok_or_else(|| Error::Value("BYML array overflow".into()))?;
    let vals_start = align_up(types_end, 4);
    let vals_end = count
        .checked_mul(4)
        .and_then(|n| vals_start.checked_add(n))
        .ok_or_else(|| Error::Value("BYML array values overflow".into()))?;
    if vals_end > data.len() {
        return Err(Error::Value("truncated BYML array entries".into()));
    }

    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let node_type = data[types_start + i];
        let val_u32 = endian.read_u32(&data[vals_start + i * 4..vals_start + (i + 1) * 4]);
        out.push(parse_byml_node_ref(data, node_type, val_u32, endian, hash_keys, strings, depth)?);
    }
    Ok(BymlValue::Array(out))
}

fn parse_byml_hash(
    data: &[u8],
    offset: usize,
    endian: Endian,
    hash_keys: &[String],
    strings: &[String],
    depth: usize,
) -> Result<BymlValue> {
    if depth > MAX_BYML_DEPTH {
        return Err(Error::Value("BYML container nesting exceeds depth limit".into()));
    }
    if offset.checked_add(4).is_none_or(|end| end > data.len()) {
        return Err(Error::Value("truncated BYML hash header".into()));
    }
    if data[offset] != BYML_TYPE_HASH {
        return Err(Error::Value(format!("expected BYML hash (0xC1) at {offset:#x}")));
    }
    let count = endian.read_u24(&data[offset + 1..offset + 4]) as usize;
    if count > MAX_BYML_CONTAINER_ENTRIES {
        return Err(Error::Value(format!("BYML hash count {count} exceeds limit")));
    }
    let entries_start = offset + 4;
    let entries_end = count
        .checked_mul(8)
        .and_then(|n| entries_start.checked_add(n))
        .ok_or_else(|| Error::Value("BYML hash overflow".into()))?;
    if entries_end > data.len() {
        return Err(Error::Value("truncated BYML hash entries".into()));
    }

    let mut out = BTreeMap::new();
    for i in 0..count {
        let ep = entries_start + i * 8;
        let key_idx = endian.read_u24(&data[ep..ep + 3]) as usize;
        let node_type = data[ep + 3];
        let val_u32 = endian.read_u32(&data[ep + 4..ep + 8]);
        let key = hash_keys
            .get(key_idx)
            .ok_or_else(|| Error::Value(format!("BYML hash key index {key_idx} out of range")))?;
        let val = parse_byml_node_ref(data, node_type, val_u32, endian, hash_keys, strings, depth)?;
        out.insert(key.clone(), val);
    }
    Ok(BymlValue::Hash(out))
}

fn collect_byml_tables(
    val: &BymlValue,
    keys: &mut BTreeSet<String>,
    strings: &mut BTreeSet<String>,
    depth: usize,
) -> Result<()> {
    if depth > MAX_BYML_DEPTH {
        return Err(Error::Value("BYML container nesting exceeds depth limit".into()));
    }
    match val {
        BymlValue::String(s) => {
            strings.insert(s.clone());
        }
        BymlValue::Array(items) => {
            for item in items {
                collect_byml_tables(item, keys, strings, depth + 1)?;
            }
        }
        BymlValue::Hash(map) => {
            for (k, v) in map {
                keys.insert(k.clone());
                collect_byml_tables(v, keys, strings, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn serialize_byml_string_table(items: &[String], endian: Endian) -> Result<Vec<u8>> {
    if items.len() > 0x00FF_FFFF {
        return Err(Error::Value("BYML string table exceeds 24-bit entry limit".into()));
    }
    let count = items.len();
    let header_len = 4 + (count + 1) * 4;
    let mut offsets = Vec::with_capacity(count + 1);
    let mut str_blob = Vec::new();
    for s in items {
        let off = u32::try_from(header_len + str_blob.len())
            .map_err(|_| Error::Value("BYML string table offset exceeds u32".into()))?;
        offsets.push(off);
        str_blob.extend_from_slice(s.as_bytes());
        str_blob.push(0);
    }
    let end_off = u32::try_from(header_len + str_blob.len())
        .map_err(|_| Error::Value("BYML string table size exceeds u32".into()))?;
    offsets.push(end_off);

    let mut out = Vec::with_capacity(align_up(header_len + str_blob.len(), 4));
    out.push(BYML_TYPE_STRING_TABLE);
    endian.write_u24(count as u32, &mut out);
    for off in offsets {
        endian.write_u32(off, &mut out);
    }
    out.extend_from_slice(&str_blob);
    while out.len() % 4 != 0 {
        out.push(0);
    }
    Ok(out)
}

fn write_byml_node(
    val: &BymlValue,
    endian: Endian,
    key_map: &BTreeMap<String, u32>,
    str_map: &BTreeMap<String, u32>,
    buf: &mut Vec<u8>,
    depth: usize,
) -> Result<(u8, u32)> {
    if depth > MAX_BYML_DEPTH {
        return Err(Error::Value("BYML container nesting exceeds depth limit".into()));
    }
    match val {
        BymlValue::Null => Ok((BYML_TYPE_NULL, 0)),
        BymlValue::Bool(b) => Ok((BYML_TYPE_BOOL, u32::from(*b))),
        BymlValue::Int(i) => Ok((BYML_TYPE_INT, *i as u32)),
        BymlValue::Float(f) => Ok((BYML_TYPE_FLOAT, f.to_bits())),
        BymlValue::UInt(u) => Ok((BYML_TYPE_UINT, *u)),
        BymlValue::String(s) => {
            let idx = *str_map.get(s).ok_or_else(|| Error::Value(format!("missing BYML string table entry {s:?}")))?;
            Ok((BYML_TYPE_STRING, idx))
        }
        BymlValue::Int64(i) => {
            while buf.len() % 4 != 0 {
                buf.push(0);
            }
            let off = u32::try_from(buf.len()).map_err(|_| Error::Value("BYML file exceeds u32 offset".into()))?;
            endian.write_u64(*i as u64, buf);
            Ok((BYML_TYPE_INT64, off))
        }
        BymlValue::UInt64(u) => {
            while buf.len() % 4 != 0 {
                buf.push(0);
            }
            let off = u32::try_from(buf.len()).map_err(|_| Error::Value("BYML file exceeds u32 offset".into()))?;
            endian.write_u64(*u, buf);
            Ok((BYML_TYPE_UINT64, off))
        }
        BymlValue::Double(d) => {
            while buf.len() % 4 != 0 {
                buf.push(0);
            }
            let off = u32::try_from(buf.len()).map_err(|_| Error::Value("BYML file exceeds u32 offset".into()))?;
            endian.write_u64(d.to_bits(), buf);
            Ok((BYML_TYPE_DOUBLE, off))
        }
        BymlValue::Array(items) => {
            if items.len() > 0x00FF_FFFF {
                return Err(Error::Value("BYML array exceeds 24-bit entry limit".into()));
            }
            let mut encoded = Vec::with_capacity(items.len());
            for item in items {
                encoded.push(write_byml_node(item, endian, key_map, str_map, buf, depth + 1)?);
            }
            while buf.len() % 4 != 0 {
                buf.push(0);
            }
            let off = u32::try_from(buf.len()).map_err(|_| Error::Value("BYML file exceeds u32 offset".into()))?;
            buf.push(BYML_TYPE_ARRAY);
            endian.write_u24(items.len() as u32, buf);
            for (ty, _) in &encoded {
                buf.push(*ty);
            }
            while buf.len() % 4 != 0 {
                buf.push(0);
            }
            for (_, v) in encoded {
                endian.write_u32(v, buf);
            }
            Ok((BYML_TYPE_ARRAY, off))
        }
        BymlValue::Hash(map) => {
            if map.len() > 0x00FF_FFFF {
                return Err(Error::Value("BYML hash exceeds 24-bit entry limit".into()));
            }
            let mut encoded = Vec::with_capacity(map.len());
            for (k, v) in map {
                let key_idx = *key_map.get(k).ok_or_else(|| Error::Value(format!("missing BYML hash key {k:?}")))?;
                let (ty, val_u32) = write_byml_node(v, endian, key_map, str_map, buf, depth + 1)?;
                encoded.push((key_idx, ty, val_u32));
            }
            while buf.len() % 4 != 0 {
                buf.push(0);
            }
            let off = u32::try_from(buf.len()).map_err(|_| Error::Value("BYML file exceeds u32 offset".into()))?;
            buf.push(BYML_TYPE_HASH);
            endian.write_u24(map.len() as u32, buf);
            for (key_idx, ty, val_u32) in encoded {
                endian.write_u24(key_idx, buf);
                buf.push(ty);
                endian.write_u32(val_u32, buf);
            }
            Ok((BYML_TYPE_HASH, off))
        }
    }
}

fn byml_value_display(v: &BymlValue) -> String {
    match v {
        BymlValue::Null => "null".to_string(),
        BymlValue::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        BymlValue::Int(i) => i.to_string(),
        BymlValue::Float(f) => f.to_string(),
        BymlValue::UInt(u) => u.to_string(),
        BymlValue::Int64(i) => i.to_string(),
        BymlValue::UInt64(u) => u.to_string(),
        BymlValue::Double(d) => d.to_string(),
        BymlValue::String(s) => s.clone(),
        BymlValue::Array(items) => {
            let parts: Vec<String> = items.iter().map(byml_value_display).collect();
            format!("[{}]", parts.join(", "))
        }
        BymlValue::Hash(map) => format!("{{{}}}", map.len()),
    }
}

fn flatten_byml_leaves(prefix: &str, value: &BymlValue, out: &mut BTreeMap<String, String>) {
    match value {
        BymlValue::Hash(map) if !map.is_empty() => {
            for (k, v) in map {
                let path = if prefix.is_empty() { k.clone() } else { format!("{prefix}/{k}") };
                flatten_byml_leaves(&path, v, out);
            }
        }
        BymlValue::Array(items) if !items.is_empty() => {
            for (i, v) in items.iter().enumerate() {
                let path = if prefix.is_empty() { format!("[{i}]") } else { format!("{prefix}[{i}]") };
                flatten_byml_leaves(&path, v, out);
            }
        }
        _ => {
            let key = if prefix.is_empty() { "$".to_string() } else { prefix.to_string() };
            out.insert(key, byml_value_display(value));
        }
    }
}

fn split_byml_path<'a>(root: &BymlValue, path: &'a str) -> (Vec<&'a str>, String) {
    if path.contains('/') {
        let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let canonical = segs.join("/");
        return (segs, canonical);
    }
    if let BymlValue::Hash(map) = root {
        if map.contains_key(path) {
            return (vec![path], path.to_string());
        }
    }
    if path.contains('.') {
        let segs: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
        let canonical = segs.join("/");
        return (segs, canonical);
    }
    (vec![path], path.to_string())
}

fn byml_get_path<'a>(root: &'a BymlValue, segs: &[&str]) -> Option<&'a BymlValue> {
    let mut cur = root;
    for &seg in segs {
        cur = match cur {
            BymlValue::Hash(map) => map.get(seg)?,
            _ => return None,
        };
    }
    Some(cur)
}

fn coerce_byml_patch_value(existing: Option<&BymlValue>, patch: &BymlValue, version: u16) -> Result<BymlValue> {
    match (existing, patch) {
        (Some(BymlValue::Float(_)), BymlValue::Double(d)) => {
            let f = *d as f32;
            if !f.is_finite() {
                return Err(Error::Value(format!("float {d} overflows f32 BYML field")));
            }
            Ok(BymlValue::Float(f))
        }
        (Some(BymlValue::Float(_)), BymlValue::Int(i)) => Ok(BymlValue::Float(*i as f32)),
        (Some(BymlValue::Float(_)), BymlValue::Int64(i)) => Ok(BymlValue::Float(*i as f32)),
        (Some(BymlValue::Double(_)), BymlValue::Float(f)) => Ok(BymlValue::Double(f64::from(*f))),
        (Some(BymlValue::Double(_)), BymlValue::Int(i)) => Ok(BymlValue::Double(f64::from(*i))),
        (Some(BymlValue::Double(_)), BymlValue::Int64(i)) => Ok(BymlValue::Double(*i as f64)),
        (Some(BymlValue::UInt(_)), BymlValue::Int(i)) if *i >= 0 => Ok(BymlValue::UInt(*i as u32)),
        (Some(BymlValue::Int64(_)), BymlValue::Int(i)) => Ok(BymlValue::Int64(i64::from(*i))),
        (Some(BymlValue::Int64(_)), BymlValue::UInt(u)) => Ok(BymlValue::Int64(i64::from(*u))),
        (Some(BymlValue::UInt64(_)), BymlValue::Int(i)) if *i >= 0 => Ok(BymlValue::UInt64(*i as u64)),
        (Some(BymlValue::UInt64(_)), BymlValue::UInt(u)) => Ok(BymlValue::UInt64(u64::from(*u))),
        (Some(BymlValue::UInt64(_)), BymlValue::Int64(i)) if *i >= 0 => Ok(BymlValue::UInt64(*i as u64)),
        (None, BymlValue::Double(d)) => {
            let f = *d as f32;
            if version == 2 || (f.is_finite() && f64::from(f) == *d) {
                if !f.is_finite() {
                    return Err(Error::Value(format!("float {d} overflows BYML v2 f32")));
                }
                Ok(BymlValue::Float(f))
            } else {
                Ok(BymlValue::Double(*d))
            }
        }
        (_, BymlValue::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(coerce_byml_patch_value(None, item, version)?);
            }
            Ok(BymlValue::Array(out))
        }
        (_, BymlValue::Hash(map)) => {
            let mut out = BTreeMap::new();
            let existing_map = match existing {
                Some(BymlValue::Hash(m)) => Some(m),
                _ => None,
            };
            for (k, v) in map {
                let prev = existing_map.and_then(|m| m.get(k));
                out.insert(k.clone(), coerce_byml_patch_value(prev, v, version)?);
            }
            Ok(BymlValue::Hash(out))
        }
        (_, other) => Ok(other.clone()),
    }
}

fn byml_set_path(root: &mut BymlValue, segs: &[&str], value: BymlValue, version: u16) -> Result<Option<BymlValue>> {
    if segs.is_empty() {
        return Err(Error::Value("BYML patch path must not be empty".into()));
    }
    if !matches!(root, BymlValue::Hash(_)) {
        *root = BymlValue::Hash(BTreeMap::new());
    }
    let mut cur = root;
    for &seg in &segs[..segs.len() - 1] {
        let BymlValue::Hash(map) = cur else {
            unreachable!();
        };
        let next = map.entry(seg.to_string()).or_insert_with(|| BymlValue::Hash(BTreeMap::new()));
        if !matches!(next, BymlValue::Hash(_)) {
            *next = BymlValue::Hash(BTreeMap::new());
        }
        cur = next;
    }
    let last = segs[segs.len() - 1];
    let BymlValue::Hash(map) = cur else {
        unreachable!();
    };
    let coerced = coerce_byml_patch_value(map.get(last), &value, version)?;
    Ok(map.insert(last.to_string(), coerced))
}

fn byml_delete_path(root: &mut BymlValue, segs: &[&str]) -> Option<BymlValue> {
    if segs.is_empty() {
        return None;
    }
    let mut cur = root;
    for &seg in &segs[..segs.len() - 1] {
        cur = match cur {
            BymlValue::Hash(map) => map.get_mut(seg)?,
            _ => return None,
        };
    }
    match cur {
        BymlValue::Hash(map) => map.remove(segs[segs.len() - 1]),
        _ => None,
    }
}

impl BymlFile {
    /// Creates a new `BYML` file with a Hash root.
    pub fn new_hash(endian: Endian, version: u16, root: BTreeMap<String, BymlValue>) -> Result<Self> {
        if !(2..=7).contains(&version) {
            return Err(Error::Value(format!("unsupported BYML version {version} (expected 2..=7)")));
        }
        Ok(Self { endian, version, root: BymlValue::Hash(root) })
    }

    /// Parses a Nintendo `BYML` (`BY`/`YB`, versions 2..=7) binary from untrusted bytes.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 16 {
            return Err(Error::Value("invalid BYML header (too short)".into()));
        }
        let endian = match &data[0..2] {
            b"BY" => Endian::Big,
            b"YB" => Endian::Little,
            _ => return Err(Error::Value("invalid BYML magic (expected BY or YB)".into())),
        };
        let version = endian.read_u16(&data[2..4]);
        if !(2..=7).contains(&version) {
            return Err(Error::Value(format!("unsupported BYML version {version} (expected 2..=7)")));
        }
        let hash_key_off = endian.read_u32(&data[4..8]) as usize;
        let string_off = endian.read_u32(&data[8..12]) as usize;
        let root_off = endian.read_u32(&data[12..16]) as usize;

        let hash_keys =
            if hash_key_off != 0 { parse_byml_string_table(data, hash_key_off, endian)? } else { Vec::new() };
        let strings = if string_off != 0 { parse_byml_string_table(data, string_off, endian)? } else { Vec::new() };

        let root = if root_off == 0 {
            BymlValue::Null
        } else {
            if root_off >= data.len() {
                return Err(Error::Value(format!("BYML root offset {root_off:#x} exceeds buffer")));
            }
            match data[root_off] {
                BYML_TYPE_ARRAY => parse_byml_array(data, root_off, endian, &hash_keys, &strings, 0)?,
                BYML_TYPE_HASH => parse_byml_hash(data, root_off, endian, &hash_keys, &strings, 0)?,
                other => return Err(Error::Value(format!("unsupported BYML root node type {other:#04x}"))),
            }
        };

        Ok(Self { endian, version, root })
    }

    /// Lists all leaf paths using `/` separators (`"Params/SpeedScale" -> "1.25"`).
    pub fn list_entries(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        flatten_byml_leaves("", &self.root, &mut out);
        out
    }

    /// Serializes the `BYML` document canonically with sorted string tables and 4-byte alignment.
    pub fn serialize(&self) -> Result<Vec<u8>> {
        if !(2..=7).contains(&self.version) {
            return Err(Error::Value(format!("unsupported BYML version {}", self.version)));
        }
        let mut key_set = BTreeSet::new();
        let mut str_set = BTreeSet::new();
        collect_byml_tables(&self.root, &mut key_set, &mut str_set, 0)?;

        let keys: Vec<String> = key_set.into_iter().collect();
        let strs: Vec<String> = str_set.into_iter().collect();
        let key_map: BTreeMap<String, u32> = keys.iter().enumerate().map(|(i, k)| (k.clone(), i as u32)).collect();
        let str_map: BTreeMap<String, u32> = strs.iter().enumerate().map(|(i, s)| (s.clone(), i as u32)).collect();

        let mut buf = vec![0u8; 16];
        let hash_key_off = if keys.is_empty() {
            0u32
        } else {
            let off = u32::try_from(buf.len()).map_err(|_| Error::Value("BYML offset exceeds u32".into()))?;
            buf.extend_from_slice(&serialize_byml_string_table(&keys, self.endian)?);
            off
        };
        let string_off = if strs.is_empty() {
            0u32
        } else {
            let off = u32::try_from(buf.len()).map_err(|_| Error::Value("BYML offset exceeds u32".into()))?;
            buf.extend_from_slice(&serialize_byml_string_table(&strs, self.endian)?);
            off
        };

        let root_off = match &self.root {
            BymlValue::Null => 0u32,
            BymlValue::Array(_) | BymlValue::Hash(_) => {
                let (_, off) = write_byml_node(&self.root, self.endian, &key_map, &str_map, &mut buf, 0)?;
                off
            }
            _ => return Err(Error::Value("BYML root node must be Hash, Array, or Null".into())),
        };

        let magic = match self.endian {
            Endian::Big => *b"BY",
            Endian::Little => *b"YB",
        };
        buf[0..2].copy_from_slice(&magic);
        let mut hdr = Vec::with_capacity(14);
        self.endian.write_u16(self.version, &mut hdr);
        self.endian.write_u32(hash_key_off, &mut hdr);
        self.endian.write_u32(string_off, &mut hdr);
        self.endian.write_u32(root_off, &mut hdr);
        buf[2..16].copy_from_slice(&hdr);

        Ok(buf)
    }
}

/// Convenience helper: parses a `BYML` byte slice and lists all flattened entries.
pub fn list_byml_entries(data: &[u8]) -> Result<BTreeMap<String, String>> {
    Ok(BymlFile::parse(data)?.list_entries())
}

// ---------------------------------------------------------------------------
// Structured JSON Merge Patch (RFC 7396 + dot-path keys)
// ---------------------------------------------------------------------------

fn flatten_json_leaves(prefix: &str, value: &JsonValue, out: &mut BTreeMap<String, String>) {
    match value {
        JsonValue::Object(map) if !map.is_empty() => {
            for (k, v) in map {
                let path = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                flatten_json_leaves(&path, v, out);
            }
        }
        _ => {
            let key = if prefix.is_empty() { "$".to_string() } else { prefix.to_string() };
            let rendered = match value {
                JsonValue::String(s) => s.clone(),
                other => other.to_string(),
            };
            out.insert(key, rendered);
        }
    }
}

/// Lists all leaf paths of a JSON document as `(path, value)` strings.
pub fn list_json_entries(data: &[u8]) -> Result<BTreeMap<String, String>> {
    let val: JsonValue =
        serde_json::from_slice(data).map_err(|e| Error::Value(format!("invalid JSON document: {e}")))?;
    let mut out = BTreeMap::new();
    flatten_json_leaves("", &val, &mut out);
    Ok(out)
}

/// Applies RFC 7396 JSON Merge Patch semantics to a `JsonValue`.
pub fn apply_rfc7396_merge(target: &mut JsonValue, patch: &JsonValue) {
    match patch {
        JsonValue::Object(patch_map) => {
            if !target.is_object() {
                *target = JsonValue::Object(JsonMap::new());
            }
            let Some(target_map) = target.as_object_mut() else {
                return;
            };
            for (k, v) in patch_map {
                if v.is_null() {
                    target_map.remove(k);
                } else {
                    let entry = target_map.entry(k.clone()).or_insert(JsonValue::Null);
                    apply_rfc7396_merge(entry, v);
                }
            }
        }
        other => {
            *target = other.clone();
        }
    }
}

fn json_get_dot_path<'a>(root: &'a JsonValue, path: &str) -> Option<&'a JsonValue> {
    if let Some(obj) = root.as_object() {
        if let Some(v) = obj.get(path) {
            return Some(v);
        }
    }
    let mut cur = root;
    for seg in path.split('.') {
        cur = cur.as_object()?.get(seg)?;
    }
    Some(cur)
}

fn json_set_dot_path(root: &mut JsonValue, path: &str, value: JsonValue) -> Option<JsonValue> {
    if let Some(obj) = root.as_object_mut() {
        if obj.contains_key(path) || !path.contains('.') {
            if value.is_null() {
                return obj.remove(path);
            }
            return obj.insert(path.to_string(), value);
        }
    }
    if !root.is_object() {
        *root = JsonValue::Object(JsonMap::new());
    }
    let segments: Vec<&str> = path.split('.').collect();
    let mut cur = root;
    for &seg in &segments[..segments.len() - 1] {
        let obj = cur.as_object_mut()?;
        let next = obj.entry(seg.to_string()).or_insert_with(|| JsonValue::Object(JsonMap::new()));
        if !next.is_object() {
            *next = JsonValue::Object(JsonMap::new());
        }
        cur = next;
    }
    let last = segments[segments.len() - 1];
    let obj = cur.as_object_mut()?;
    if value.is_null() {
        obj.remove(last)
    } else {
        obj.insert(last.to_string(), value)
    }
}

fn json_value_display(v: &JsonValue) -> String {
    match v {
        JsonValue::String(s) => s.clone(),
        other => other.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Structured INI (`ue_ini` / `ini`) parser and section/key patcher
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum IniLine {
    Raw(String),
    Section { name: String, raw: String },
    KeyValue { section: String, key: String, sep: String, value: String },
}

/// Lossless line-preserving INI document for Unreal (`ue_ini`) and cross-engine config files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IniDocument {
    lines: Vec<IniLine>,
}

impl IniDocument {
    /// Parses an INI document from UTF-8 bytes, preserving comments and untouched lines.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let text = std::str::from_utf8(data).map_err(|_| Error::Value("INI file is not valid UTF-8".into()))?;
        let mut lines = Vec::new();
        let mut current_section = String::new();

        for raw_line in text.split('\n') {
            let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
                lines.push(IniLine::Raw(line.to_string()));
                continue;
            }
            if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 2 {
                let sec_name = trimmed[1..trimmed.len() - 1].trim().to_string();
                current_section = sec_name.clone();
                lines.push(IniLine::Section { name: sec_name, raw: line.to_string() });
                continue;
            }
            if let Some(eq_idx) = line.find('=') {
                let key_part = &line[..eq_idx];
                let key = key_part.trim().to_string();
                let val_part = &line[eq_idx + 1..];
                let sep_left = if key_part.ends_with(' ') { " " } else { "" };
                let sep_right = if val_part.starts_with(' ') { " " } else { "" };
                let sep = format!("{sep_left}={sep_right}");
                let value = val_part.trim().to_string();
                lines.push(IniLine::KeyValue { section: current_section.clone(), key, sep, value });
            } else {
                lines.push(IniLine::Raw(line.to_string()));
            }
        }
        // Avoid duplicating trailing empty line produced by final '\n'.
        if matches!(lines.last(), Some(IniLine::Raw(s)) if s.is_empty()) && text.ends_with('\n') {
            lines.pop();
        }
        Ok(Self { lines })
    }

    /// Lists all `([Section]key, value)` pairs in deterministic order.
    pub fn list_entries(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for line in &self.lines {
            if let IniLine::KeyValue { section, key, value, .. } = line {
                out.insert(format_ini_key(section, key), value.clone());
            }
        }
        out
    }

    /// Sets `section`/`key` to `new_value`, returning the previous value if present.
    pub fn set(&mut self, section: &str, key: &str, new_value: &str) -> Option<String> {
        for line in &mut self.lines {
            if let IniLine::KeyValue { section: s, key: k, value, .. } = line {
                if s == section && k == key {
                    let prev = std::mem::replace(value, new_value.to_string());
                    return Some(prev);
                }
            }
        }

        if section.is_empty() {
            let insert_at =
                self.lines.iter().position(|l| matches!(l, IniLine::Section { .. })).unwrap_or(self.lines.len());
            self.lines.insert(
                insert_at,
                IniLine::KeyValue {
                    section: String::new(),
                    key: key.to_string(),
                    sep: "=".to_string(),
                    value: new_value.to_string(),
                },
            );
            return None;
        }

        if let Some(sec_pos) =
            self.lines.iter().position(|l| matches!(l, IniLine::Section { name, .. } if name == section))
        {
            let mut insert_at = sec_pos + 1;
            while insert_at < self.lines.len() {
                if matches!(self.lines[insert_at], IniLine::Section { .. }) {
                    break;
                }
                insert_at += 1;
            }
            while insert_at > sec_pos + 1
                && matches!(&self.lines[insert_at - 1], IniLine::Raw(s) if s.trim().is_empty())
            {
                insert_at -= 1;
            }
            self.lines.insert(
                insert_at,
                IniLine::KeyValue {
                    section: section.to_string(),
                    key: key.to_string(),
                    sep: "=".to_string(),
                    value: new_value.to_string(),
                },
            );
            return None;
        }

        if !self.lines.is_empty() && !matches!(self.lines.last(), Some(IniLine::Raw(s)) if s.trim().is_empty()) {
            self.lines.push(IniLine::Raw(String::new()));
        }
        self.lines.push(IniLine::Section { name: section.to_string(), raw: format!("[{section}]") });
        self.lines.push(IniLine::KeyValue {
            section: section.to_string(),
            key: key.to_string(),
            sep: "=".to_string(),
            value: new_value.to_string(),
        });
        None
    }

    /// Serializes the INI document with LF line endings.
    pub fn serialize(&self) -> Vec<u8> {
        let mut out = String::new();
        for line in &self.lines {
            match line {
                IniLine::Raw(s) => out.push_str(s),
                IniLine::Section { raw, .. } => out.push_str(raw),
                IniLine::KeyValue { key, sep, value, .. } => {
                    out.push_str(key);
                    out.push_str(sep);
                    out.push_str(value);
                }
            }
            out.push('\n');
        }
        out.into_bytes()
    }
}

fn format_ini_key(section: &str, key: &str) -> String {
    if section.is_empty() {
        key.to_string()
    } else {
        format!("[{section}]{key}")
    }
}

fn split_ini_flat_key(raw: &str) -> (String, String) {
    if let Some(rest) = raw.strip_prefix('[') {
        if let Some((sec, key)) = rest.split_once(']') {
            return (sec.trim().to_string(), key.trim().to_string());
        }
    }
    if let Some((sec, key)) = raw.split_once("::") {
        return (sec.trim().to_string(), key.trim().to_string());
    }
    if let Some((sec, key)) = raw.split_once('.') {
        return (sec.trim().to_string(), key.trim().to_string());
    }
    (String::new(), raw.trim().to_string())
}

// ---------------------------------------------------------------------------
// Declarative `mistel-content-patch/1` recipe model & parser
// ---------------------------------------------------------------------------

/// Deterministic merge layer ordering: `display` < `kit_content` < `mod`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatchLayer {
    Display = 0,
    #[default]
    KitContent = 1,
    Mod = 2,
}

impl PatchLayer {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Display => "display",
            Self::KitContent => "kit_content",
            Self::Mod => "mod",
        }
    }

    /// The one reading of a layer name, shared by the patcher and both exporters (`kit` and `content` are kit_content,
    /// `mnmf` is mod).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "display" => Some(Self::Display),
            "kit_content" | "content" | "kit" => Some(Self::KitContent),
            "mod" | "mnmf" => Some(Self::Mod),
            _ => None,
        }
    }
}

/// Structured content patch kind executed by this engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatchKind {
    Msbt,
    Byml,
    Json,
    Ini,
}

impl PatchKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Msbt => "msbt",
            Self::Byml => "byml",
            Self::Json => "json",
            Self::Ini => "ue_ini",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "msbt" => Some(Self::Msbt),
            "byml" | "bgyml" => Some(Self::Byml),
            "json" => Some(Self::Json),
            "ue_ini" | "ini" => Some(Self::Ini),
            _ => None,
        }
    }
}

/// Value stored inside `[patch.entries]` for one key.
#[derive(Debug, Clone, PartialEq)]
pub enum EntryPatchValue {
    /// Plain string value (MSBT text or INI value).
    Text(String),
    /// Localized string table, e.g. `{ en = "Peanuts Online", de = "Peanuts Online" }`.
    Localized(BTreeMap<String, String>),
    /// Typed `BYML` value (scalar, array, or nested hash) for `kind = "byml"`.
    Byml(BymlValue),
    /// Arbitrary JSON value for `kind = "json"` (RFC 7396 objects, scalars, arrays).
    Json(JsonValue),
    /// INI section table mapping keys to scalar string values.
    IniSection(BTreeMap<String, String>),
}

/// One parsed `[[patch]]` rule from a `mistel-content-patch/1` TOML recipe.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedContentPatch {
    pub id: String,
    pub source: String,
    pub layer: PatchLayer,
    pub when: Option<String>,
    pub kind: PatchKind,
    pub target: String,
    pub expect_format: Option<String>,
    pub expect_sha256: Option<String>,
    pub entries: BTreeMap<String, EntryPatchValue>,
    pub delete_keys: Vec<String>,
    pub scale_float: Vec<pnk::ScaleFloatAction>,
}

/// One parsed `mistel-content-patch/1` TOML recipe document.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedRecipe {
    pub source: String,
    pub default_layer: PatchLayer,
    pub patches: Vec<ParsedContentPatch>,
}

fn toml_scalar_to_string(v: &TomlValue) -> Result<String> {
    match v {
        TomlValue::Str(s) => Ok(s.clone()),
        TomlValue::Int(i) => Ok(i.to_string()),
        TomlValue::Float(f) => Ok(f.to_string()),
        TomlValue::Bool(b) => Ok(if *b { "true".to_string() } else { "false".to_string() }),
        _ => Err(Error::Value("expected scalar value (string, integer, float, or bool)".into())),
    }
}

fn toml_to_json(v: &TomlValue) -> Result<JsonValue> {
    match v {
        TomlValue::Str(s) => Ok(JsonValue::String(s.clone())),
        TomlValue::Int(i) => {
            if let Ok(n) = i64::try_from(*i) {
                Ok(JsonValue::from(n))
            } else if let Ok(u) = u64::try_from(*i) {
                Ok(JsonValue::from(u))
            } else {
                Err(Error::Value(format!("integer {i} out of JSON number range")))
            }
        }
        TomlValue::Float(f) => serde_json::Number::from_f64(*f)
            .map(JsonValue::Number)
            .ok_or_else(|| Error::Value("non-finite float cannot be represented in JSON".into())),
        TomlValue::Bool(b) => Ok(JsonValue::Bool(*b)),
        TomlValue::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                out.push(toml_to_json(item)?);
            }
            Ok(JsonValue::Array(out))
        }
        TomlValue::Table(tbl) => {
            let mut map = JsonMap::new();
            for (k, val) in tbl.iter() {
                map.insert(k.to_string(), toml_to_json(val)?);
            }
            Ok(JsonValue::Object(map))
        }
        TomlValue::Datetime(_) => Err(Error::Value("datetime values are not allowed in content recipes".into())),
    }
}

fn toml_to_byml(v: &TomlValue) -> Result<BymlValue> {
    match v {
        TomlValue::Str(s) => Ok(BymlValue::String(s.clone())),
        TomlValue::Int(i) => {
            if let Ok(n) = i32::try_from(*i) {
                Ok(BymlValue::Int(n))
            } else if let Ok(u) = u32::try_from(*i) {
                Ok(BymlValue::UInt(u))
            } else if let Ok(n) = i64::try_from(*i) {
                Ok(BymlValue::Int64(n))
            } else if let Ok(u) = u64::try_from(*i) {
                Ok(BymlValue::UInt64(u))
            } else {
                Err(Error::Value(format!("integer {i} out of BYML 64-bit integer range")))
            }
        }
        TomlValue::Float(f) => {
            if !f.is_finite() {
                return Err(Error::Value("non-finite float cannot be represented in BYML".into()));
            }
            Ok(BymlValue::Double(*f))
        }
        TomlValue::Bool(b) => Ok(BymlValue::Bool(*b)),
        TomlValue::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                out.push(toml_to_byml(item)?);
            }
            Ok(BymlValue::Array(out))
        }
        TomlValue::Table(tbl) => {
            let mut map = BTreeMap::new();
            for (k, val) in tbl.iter() {
                map.insert(k.to_string(), toml_to_byml(val)?);
            }
            Ok(BymlValue::Hash(map))
        }
        TomlValue::Datetime(_) => Err(Error::Value("datetime values are not allowed in content recipes".into())),
    }
}

fn parse_entries_table(kind: PatchKind, table: &TomlTable, scope: &str) -> Result<BTreeMap<String, EntryPatchValue>> {
    let mut out = BTreeMap::new();
    for (k, v) in table.iter() {
        let entry_val = match kind {
            PatchKind::Msbt => match v {
                TomlValue::Str(s) => EntryPatchValue::Text(s.clone()),
                TomlValue::Table(loc_tbl) => {
                    let mut locs = BTreeMap::new();
                    for (lang, lv) in loc_tbl.iter() {
                        let s = lv.as_str().ok_or_else(|| {
                            Error::Value(format!("{scope}: MSBT locale entry {k:?}.{lang:?} must be a string"))
                        })?;
                        locs.insert(lang.to_string(), s.to_string());
                    }
                    if locs.is_empty() {
                        return Err(Error::Value(format!("{scope}: MSBT locale table for {k:?} is empty")));
                    }
                    EntryPatchValue::Localized(locs)
                }
                _ => {
                    return Err(Error::Value(format!("{scope}: MSBT entry {k:?} must be a string or a locale table")));
                }
            },
            PatchKind::Byml => EntryPatchValue::Byml(toml_to_byml(v)?),
            PatchKind::Json => EntryPatchValue::Json(toml_to_json(v)?),
            PatchKind::Ini => match v {
                TomlValue::Table(sec_tbl) => {
                    let mut pairs = BTreeMap::new();
                    for (ik, iv) in sec_tbl.iter() {
                        pairs.insert(ik.to_string(), toml_scalar_to_string(iv)?);
                    }
                    EntryPatchValue::IniSection(pairs)
                }
                scalar => EntryPatchValue::Text(toml_scalar_to_string(scalar)?),
            },
        };
        out.insert(k.to_string(), entry_val);
    }
    Ok(out)
}

/// Parses a `mistel-content-patch/1` TOML recipe from bytes.
/// Every layer a recipe file uses: its top-level `layer` (missing means kit_content) and any per-patch `layer`. This
/// is the same reading the patcher uses, so a recipe lands in the same domain when it is merged and when it is
/// exported. An unknown name is a `recipe.unknown_layer` error.
pub fn recipe_layers(source: &str, bytes: &[u8]) -> Result<Vec<PatchLayer>> {
    let text = mncf::decode(bytes)?;
    let doc = mncf::parse_toml(&text)?;
    let read = |v: &TomlValue, scope: &str| -> Result<PatchLayer> {
        let s = v.as_str().ok_or_else(|| Error::Value(format!("{scope}: `layer` must be a string")))?;
        PatchLayer::parse(s).ok_or_else(|| {
            Error::coded(
                "recipe.unknown_layer",
                format!("{scope}: unknown layer {s:?} (expected display, kit_content, or mod)"),
            )
        })
    };
    let default_layer = match doc.get("layer") {
        None => PatchLayer::KitContent,
        Some(v) => read(v, source)?,
    };
    let mut out = vec![default_layer];
    if let Some(items) = doc.get("patch").and_then(TomlValue::as_array) {
        for (idx, item) in items.iter().enumerate() {
            if let Some(v) = item.as_table().and_then(|t| t.get("layer")) {
                let l = read(v, &format!("{source}:patch[{idx}]"))?;
                if !out.contains(&l) {
                    out.push(l);
                }
            }
        }
    }
    Ok(out)
}

pub fn validate_recipe_bytes(source: &str, bytes: &[u8]) -> Result<usize> {
    let val = pnk::validate_content_recipe(source, bytes).map_err(|e| Error::Value(e.to_string()))?;
    let parsed = parse_recipe_bytes(source, bytes)?;
    Ok(val.recipe.patches.len().max(parsed.patches.len()))
}

/// Validates a `pnk-mod/1` recipe strictly under [`pnk::TargetScope::RomfsOnly`].
pub fn validate_mod_recipe_bytes(source: &str, bytes: &[u8]) -> Result<usize> {
    let val = pnk::validate_content_recipe_with_scope(source, bytes, pnk::TargetScope::RomfsOnly)
        .map_err(|e| Error::Value(e.to_string()))?;
    let parsed = parse_recipe_bytes(source, bytes)?;
    Ok(val.recipe.patches.len().max(parsed.patches.len()))
}

/// Computes Peanuts Local's `DM_COOP_MODS` fingerprint matching `ModsFingerprint.java` byte-for-byte.
///
/// Canonical lines are `<kind>\t<key>\t<value>`, sorted by UTF-16 code units (`String.compareTo`),
/// followed by `\n`, hashed with FNV-1a 64-bit (`0xcbf29ce484222325`, `0x100000001b3`).
/// Empty input returns `"0000000000000000"`.
pub fn dm_coop_mods_fingerprint(
    romfs_files: &[(&str, &str)],
    addon_files: &[(u32, &str, &str)],
    variant: Option<&str>,
) -> String {
    let mut lines: Vec<String> =
        Vec::with_capacity(romfs_files.len() + addon_files.len() + usize::from(variant.is_some()));
    for &(path, sha) in romfs_files {
        lines.push(format!("r\t{path}\t{}", sha.to_ascii_lowercase()));
    }
    for &(idx, path, sha) in addon_files {
        lines.push(format!("a{idx}\t{path}\t{}", sha.to_ascii_lowercase()));
    }
    if let Some(v) = variant.filter(|s| !s.is_empty()) {
        lines.push(format!("v\t{v}\t-"));
    }
    if lines.is_empty() {
        return "0000000000000000".to_string();
    }
    lines.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for line in &lines {
        for &b in line.as_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= u64::from(b'\n');
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

pub fn parse_recipe_bytes(source: &str, bytes: &[u8]) -> Result<ParsedRecipe> {
    let text = mncf::decode(bytes)?;
    let doc = mncf::parse_toml(&text)?;

    let format = doc
        .get("format")
        .and_then(TomlValue::as_str)
        .ok_or_else(|| Error::Value(format!("{source}: missing `format` field")))?;
    if format != "mistel-content-patch/1" {
        return Err(Error::Value(format!("{source}: expected format \"mistel-content-patch/1\", got {format:?}")));
    }

    let default_layer = match doc.get("layer") {
        None => PatchLayer::KitContent,
        Some(v) => {
            let s = v.as_str().ok_or_else(|| Error::Value(format!("{source}: `layer` must be a string")))?;
            PatchLayer::parse(s).ok_or_else(|| {
                Error::coded(
                    "recipe.unknown_layer",
                    format!("{source}: unknown layer {s:?} (expected display, kit_content, or mod)"),
                )
            })?
        }
    };

    // Validate through `pnk::extra::parse_content_recipe` when all kinds are in pnk's table.
    let mut patches = Vec::new();
    if let Some(arr) = doc.get("patch") {
        let items =
            arr.as_array().ok_or_else(|| Error::Value(format!("{source}: `patch` must be an array of tables")))?;
        for (idx, item) in items.iter().enumerate() {
            let scope = format!("{source}:patch[{idx}]");
            let t = item.as_table().ok_or_else(|| Error::Value(format!("{scope}: entry must be a table")))?;
            let id = t
                .get("id")
                .and_then(TomlValue::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| Error::Value(format!("{scope}: missing non-empty `id`")))?
                .to_string();
            let when = match t.get("when") {
                None => None,
                Some(v) => Some(
                    v.as_str().ok_or_else(|| Error::Value(format!("{scope}: `when` must be a string")))?.to_string(),
                ),
            };
            let layer = match t.get("layer") {
                None => default_layer,
                Some(v) => {
                    let s = v.as_str().ok_or_else(|| Error::Value(format!("{scope}: `layer` must be a string")))?;
                    PatchLayer::parse(s)
                        .ok_or_else(|| Error::coded("recipe.unknown_layer", format!("{scope}: unknown layer {s:?}")))?
                }
            };
            let kind_str = t
                .get("kind")
                .and_then(TomlValue::as_str)
                .ok_or_else(|| Error::Value(format!("{scope}: missing `kind`")))?;
            let kind = PatchKind::parse(kind_str)
                .ok_or_else(|| Error::Value(format!("{scope}: unsupported content patch kind {kind_str:?}")))?;
            let target = t
                .get("target")
                .and_then(TomlValue::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| Error::Value(format!("{scope}: missing non-empty `target`")))?
                .to_string();
            let expect_format = match t.get("expect_format") {
                None => None,
                Some(v) => Some(
                    v.as_str()
                        .ok_or_else(|| Error::Value(format!("{scope}: `expect_format` must be a string")))?
                        .to_string(),
                ),
            };
            let expect_sha256 = match t.get("expect_sha256") {
                None => None,
                Some(v) => {
                    let s = v
                        .as_str()
                        .ok_or_else(|| Error::Value(format!("{scope}: `expect_sha256` must be a string")))?
                        .trim();
                    if !is_hex64(s) {
                        return Err(Error::Value(format!(
                            "{scope}: `expect_sha256` must be 64 hexadecimal characters"
                        )));
                    }
                    Some(s.to_ascii_lowercase())
                }
            };
            if expect_format.is_none() && expect_sha256.is_none() {
                return Err(Error::Value(format!(
                    "{scope}: content patch must specify `expect_format` or `expect_sha256`"
                )));
            }

            let entries = match t.get("entries") {
                None => BTreeMap::new(),
                Some(TomlValue::Table(et)) => parse_entries_table(kind, et, &scope)?,
                Some(_) => return Err(Error::Value(format!("{scope}: `entries` must be a table"))),
            };

            let delete_keys = match t.get("delete") {
                None => Vec::new(),
                Some(v) => v
                    .str_list()
                    .ok_or_else(|| Error::Value(format!("{scope}: `delete` must be an array of strings")))?,
            };

            let scale_float = match t.get("scale_float") {
                None => Vec::new(),
                Some(TomlValue::Array(arr)) => {
                    if kind != PatchKind::Byml {
                        return Err(Error::Value(format!(
                            "{scope}: `scale_float` is only supported for kind = \"byml\""
                        )));
                    }
                    let mut list = Vec::with_capacity(arr.len());
                    for (s_idx, item) in arr.iter().enumerate() {
                        let s_scope = format!("{scope}.scale_float[{s_idx}]");
                        let st =
                            item.as_table().ok_or_else(|| Error::Value(format!("{s_scope}: entry must be a table")))?;
                        let key = st
                            .get("key")
                            .and_then(TomlValue::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| Error::Value(format!("{s_scope}: missing non-empty `key`")))?
                            .to_string();
                        let read_f64 = |name: &str| -> Result<Option<f64>> {
                            match st.get(name) {
                                None => Ok(None),
                                Some(TomlValue::Float(f)) if f.is_finite() => Ok(Some(*f)),
                                Some(TomlValue::Int(i)) => Ok(Some(*i as f64)),
                                Some(_) => Err(Error::Value(format!("{s_scope}: `{name}` must be a finite number"))),
                            }
                        };
                        let factor = read_f64("factor")?
                            .ok_or_else(|| Error::Value(format!("{s_scope}: missing required `factor`")))?;
                        if factor < 0.0 {
                            return Err(Error::Value(format!("{s_scope}: `factor` must be >= 0.0")));
                        }
                        let min = read_f64("min")?;
                        let max = read_f64("max")?;
                        let expect = read_f64("expect")?;
                        let expect_min = read_f64("expect_min")?;
                        let expect_max = read_f64("expect_max")?;
                        let inner_filter = st
                            .get("inner_filter")
                            .and_then(TomlValue::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string);
                        list.push(pnk::ScaleFloatAction {
                            key,
                            factor,
                            min,
                            max,
                            expect,
                            expect_min,
                            expect_max,
                            inner_filter,
                        });
                    }
                    list
                }
                Some(_) => return Err(Error::Value(format!("{scope}: `scale_float` must be an array of tables"))),
            };

            patches.push(ParsedContentPatch {
                id,
                source: source.to_string(),
                layer,
                when,
                kind,
                target,
                expect_format,
                expect_sha256,
                entries,
                delete_keys,
                scale_float,
            });
        }
    }

    // Cross-check with `pnk::extra::parse_content_recipe` when every patch uses a `pnk` kind.
    let uses_alias_kind = doc.get("patch").and_then(TomlValue::as_array).is_some_and(|arr| {
        arr.iter().any(|item| {
            matches!(item.as_table().and_then(|t| t.get("kind")).and_then(TomlValue::as_str), Some("ini" | "bgyml"))
        })
    });
    if !uses_alias_kind {
        pnk::extra::parse_content_recipe(source, bytes)?;
    }

    Ok(ParsedRecipe { source: source.to_string(), default_layer, patches })
}

/// Reads and parses a `mistel-content-patch/1` TOML recipe file from disk.
pub fn parse_recipe_file(path: &Path) -> Result<ParsedRecipe> {
    let bytes = read(path)?;
    parse_recipe_bytes(&path.display().to_string(), &bytes)
}

// ---------------------------------------------------------------------------
// Feature evaluation & target path parsing
// ---------------------------------------------------------------------------

/// Evaluates a `when` expression against the active feature set.
///
/// Supports `feature:<name>`, `!feature:<name>`, and `&&`-separated conjunctions.
pub fn evaluate_when(when: Option<&str>, active_features: &BTreeSet<String>) -> bool {
    let Some(expr) = when.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    for clause in expr.split("&&") {
        let c = clause.trim();
        if c.is_empty() {
            continue;
        }
        let (negated, rest) = match c.strip_prefix('!') {
            Some(r) => (true, r.trim()),
            None => (false, c),
        };
        let feat = rest.strip_prefix("feature:").unwrap_or(rest).trim();
        let present = active_features.contains(feat);
        if negated {
            if present {
                return false;
            }
        } else if !present {
            return false;
        }
    }
    true
}

/// Splits a recipe target such as `romfs:UI/Message/*/Common.szs!Common.msbt` into `(outer, inner)`.
pub fn split_target_path(target: &str) -> (&str, Option<&str>) {
    match target.split_once('!') {
        Some((outer, inner)) if !inner.is_empty() => (outer, Some(inner)),
        _ => (target, None),
    }
}

// ---------------------------------------------------------------------------
// Reports & options
// ---------------------------------------------------------------------------

/// Options controlling a multi-recipe merge or preview run.
#[derive(Debug, Clone, Default)]
pub struct MergeOptions {
    pub active_features: BTreeSet<String>,
    pub locale: String,
}

impl MergeOptions {
    pub fn with_features<I, S>(features: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self { active_features: features.into_iter().map(Into::into).collect(), locale: "en".to_string() }
    }

    fn effective_locale(&self) -> &str {
        if self.locale.trim().is_empty() {
            "en"
        } else {
            self.locale.trim()
        }
    }
}

/// Record of one recipe patch that applied cleanly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedRecipe {
    pub id: String,
    pub source: String,
    pub layer: String,
    pub kind: String,
    pub target: String,
    pub entry_count: usize,
}

/// Record of one recipe patch that was skipped or disabled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedRecipe {
    pub id: String,
    pub source: String,
    pub layer: String,
    /// `feature-disabled`, `expect-mismatch`, `target-missing`, or `format-mismatch`.
    pub reason: String,
    pub detail: String,
}

/// One key-level change recorded during a merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyDiff {
    pub target: String,
    pub key: String,
    pub recipe_id: String,
    pub before: Option<String>,
    pub after: String,
}

/// Warning recorded when two recipes edit the exact same key on the same target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyConflict {
    pub target: String,
    pub key: String,
    pub winner_recipe_id: String,
    pub loser_recipe_id: String,
    pub previous_value: String,
    pub new_value: String,
}

/// Structured report produced by `merge_recipes` and `content.preview`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentMergeReport {
    pub ok: bool,
    pub format: String,
    pub was_yaz0: bool,
    pub input_sha256: String,
    pub output_sha256: String,
    pub changed: bool,
    pub applied_recipes: Vec<AppliedRecipe>,
    pub skipped_recipes: Vec<SkippedRecipe>,
    pub diffs: Vec<KeyDiff>,
    pub conflicts: Vec<KeyConflict>,
    pub warnings: Vec<String>,
}

/// Combined output bytes and structured report from an in-memory merge.
#[derive(Debug, Clone)]
pub struct ContentMergeOutput {
    pub bytes: Vec<u8>,
    pub report: ContentMergeReport,
}

/// Result of `content.apply` after writing an overlay file atomically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentApplyReport {
    pub input_path: String,
    pub output_path: String,
    pub written: bool,
    pub output_bytes: usize,
    pub merge: ContentMergeReport,
}

/// One archive member summary returned by `content.list` for a `SARC`/`SZS` container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveMemberInfo {
    pub name: String,
    pub size: usize,
    pub format: String,
}

/// Result of `content.list` on a local `.msbt`, `.sarc`/`.szs`, `.json`, or `.ini` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentListReport {
    pub path: String,
    pub inner_path: Option<String>,
    pub format: String,
    pub was_yaz0: bool,
    pub endian: Option<String>,
    pub sha256: String,
    pub entry_count: usize,
    pub entries: BTreeMap<String, String>,
    pub archive_members: Vec<ArchiveMemberInfo>,
}

// ---------------------------------------------------------------------------
// Format detection & read-only listing (`content.list`)
// ---------------------------------------------------------------------------

fn detect_inner_format(bytes: &[u8], hint_path: Option<&str>) -> &'static str {
    if is_yaz0(bytes) {
        return "yaz0";
    }
    if is_sarc(bytes) {
        return "sarc";
    }
    if is_msbt(bytes) {
        return "msbt";
    }
    if is_byml(bytes) {
        return "byml";
    }
    if let Some(p) = hint_path {
        let lower = p.to_ascii_lowercase();
        if lower.ends_with(".json") {
            return "json";
        }
        if lower.ends_with(".ini") || lower.ends_with(".cfg") {
            return "ini";
        }
        if lower.ends_with(".toml") {
            return "toml";
        }
        if lower.ends_with(".msbt") {
            return "msbt";
        }
        if lower.ends_with(".byml") || lower.ends_with(".bgyml") {
            return "byml";
        }
        if lower.ends_with(".sarc") || lower.ends_with(".szs") {
            return "sarc";
        }
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        let trimmed = text.trim_start();
        if (trimmed.starts_with('{') || trimmed.starts_with('[')) && serde_json::from_str::<JsonValue>(trimmed).is_ok()
        {
            return "json";
        }
        if trimmed.lines().any(|l| {
            let t = l.trim();
            (t.starts_with('[') && t.ends_with(']')) || t.contains('=')
        }) {
            return "ini";
        }
    }
    "binary"
}

fn read_checked_content_file(path: &Path) -> Result<Vec<u8>> {
    let meta = std::fs::metadata(path).map_err(|e| io_error(path, &e))?;
    if meta.len() > MAX_CONTENT_FILE_BYTES as u64 {
        return Err(Error::Value(format!(
            "{} exceeds {} byte content file limit",
            path.display(),
            MAX_CONTENT_FILE_BYTES
        )));
    }
    read(path)
}

/// Inspects a local `.msbt`, `.sarc`/`.szs`, `.json`, or `.ini` file in read-only mode.
///
/// If `path` does not exist on disk and contains `!`, splits `path` into `<file>!<inner>`.
pub fn list_content_file(path: &Path, inner: Option<&str>) -> Result<ContentListReport> {
    let (file_path, effective_inner): (PathBuf, Option<String>) = if path.exists() || inner.is_some() {
        (path.to_path_buf(), inner.map(str::to_string))
    } else if let Some((outer, mem)) = path.to_string_lossy().split_once('!') {
        (PathBuf::from(outer), Some(mem.to_string()))
    } else {
        (path.to_path_buf(), None)
    };

    let raw = read_checked_content_file(&file_path)?;
    list_content_bytes(
        &file_path.display().to_string(),
        &raw,
        effective_inner.as_deref(),
        file_path.file_name().and_then(|s| s.to_str()),
    )
}

/// Inspects content bytes in memory (`MSBT`, `SARC`/`SZS`, `JSON`, `INI`).
pub fn list_content_bytes(
    display_path: &str,
    raw: &[u8],
    inner_path: Option<&str>,
    hint_name: Option<&str>,
) -> Result<ContentListReport> {
    let sha256 = sha256_hex(raw);
    let (unwrapped, was_yaz0) = if is_yaz0(raw) {
        let (dec, _) = decompress_yaz0(raw)?;
        (dec, true)
    } else {
        (raw.to_vec(), false)
    };

    if is_sarc(&unwrapped) {
        let sarc = SarcArchive::parse(&unwrapped)?;
        let endian_str = match sarc.endian {
            Endian::Little => "little",
            Endian::Big => "big",
        };
        if let Some(member_path) = inner_path {
            let idx = sarc.find_entry_index(member_path).ok_or_else(|| {
                Error::Value(format!("member {member_path:?} not found in SARC archive {display_path:?}"))
            })?;
            let member = &sarc.entries[idx];
            let mut inner_rep =
                list_content_bytes(display_path, &member.data, None, member.name.as_deref().or(Some(member_path)))?;
            inner_rep.inner_path = Some(member.name.clone().unwrap_or_else(|| member_path.to_string()));
            inner_rep.was_yaz0 = was_yaz0;
            inner_rep.sha256 = sha256;
            return Ok(inner_rep);
        }

        let members: Vec<ArchiveMemberInfo> = sarc
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let name = e.name.clone().unwrap_or_else(|| format!("hash:{:08x}#{i}", e.hash));
                let fmt = detect_inner_format(&e.data, e.name.as_deref()).to_string();
                ArchiveMemberInfo { name, size: e.data.len(), format: fmt }
            })
            .collect();
        return Ok(ContentListReport {
            path: display_path.to_string(),
            inner_path: None,
            format: if was_yaz0 { "szs+sarc".to_string() } else { "sarc".to_string() },
            was_yaz0,
            endian: Some(endian_str.to_string()),
            sha256,
            entry_count: members.len(),
            entries: BTreeMap::new(),
            archive_members: members,
        });
    }

    if inner_path.is_some() {
        return Err(Error::Value(format!("{display_path:?} is not a SARC/SZS archive, cannot inspect inner member")));
    }

    let fmt = detect_inner_format(&unwrapped, hint_name);
    match fmt {
        "msbt" => {
            let msbt = MsbtFile::parse(&unwrapped)?;
            let endian_str = match msbt.endian {
                Endian::Little => "little",
                Endian::Big => "big",
            };
            let entries = msbt.list_entries();
            Ok(ContentListReport {
                path: display_path.to_string(),
                inner_path: None,
                format: "msbt".to_string(),
                was_yaz0,
                endian: Some(endian_str.to_string()),
                sha256,
                entry_count: entries.len(),
                entries,
                archive_members: Vec::new(),
            })
        }
        "byml" => {
            let byml = BymlFile::parse(&unwrapped)?;
            let endian_str = match byml.endian {
                Endian::Little => "little",
                Endian::Big => "big",
            };
            let entries = byml.list_entries();
            Ok(ContentListReport {
                path: display_path.to_string(),
                inner_path: None,
                format: "byml".to_string(),
                was_yaz0,
                endian: Some(endian_str.to_string()),
                sha256,
                entry_count: entries.len(),
                entries,
                archive_members: Vec::new(),
            })
        }
        "json" => {
            let entries = list_json_entries(&unwrapped)?;
            Ok(ContentListReport {
                path: display_path.to_string(),
                inner_path: None,
                format: "json".to_string(),
                was_yaz0,
                endian: None,
                sha256,
                entry_count: entries.len(),
                entries,
                archive_members: Vec::new(),
            })
        }
        "ini" => {
            let ini = IniDocument::parse(&unwrapped)?;
            let entries = ini.list_entries();
            Ok(ContentListReport {
                path: display_path.to_string(),
                inner_path: None,
                format: "ini".to_string(),
                was_yaz0,
                endian: None,
                sha256,
                entry_count: entries.len(),
                entries,
                archive_members: Vec::new(),
            })
        }
        _ => Err(Error::Value(format!("unsupported or unrecognized content format in {display_path:?}"))),
    }
}

// ---------------------------------------------------------------------------
// Deterministic Multi-Recipe Conflict-Free Merger
// ---------------------------------------------------------------------------

struct ScheduledPatch<'a> {
    patch: &'a ParsedContentPatch,
    order: (PatchLayer, usize, usize),
}

struct PatchTracker {
    applied: Vec<AppliedRecipe>,
    skipped: Vec<SkippedRecipe>,
    diffs: Vec<KeyDiff>,
    conflicts: Vec<KeyConflict>,
    warnings: Vec<String>,
    /// Tracks `(target_scope, key) -> (owner_recipe_id, value)` to detect same-key conflicts.
    owners: BTreeMap<(String, String), (String, String)>,
}

impl PatchTracker {
    fn new() -> Self {
        Self {
            applied: Vec::new(),
            skipped: Vec::new(),
            diffs: Vec::new(),
            conflicts: Vec::new(),
            warnings: Vec::new(),
            owners: BTreeMap::new(),
        }
    }

    fn record_skip(&mut self, patch: &ParsedContentPatch, reason: &str, detail: impl Into<String>) {
        let detail = detail.into();
        if reason != "feature-disabled" {
            self.warnings.push(format!("{}: skipped ({reason}): {detail}", patch.id));
        }
        self.skipped.push(SkippedRecipe {
            id: patch.id.clone(),
            source: patch.source.clone(),
            layer: patch.layer.as_str().to_string(),
            reason: reason.to_string(),
            detail,
        });
    }

    fn record_write(&mut self, target_label: &str, key: &str, recipe_id: &str, before: Option<String>, after: String) {
        let map_key = (target_label.to_string(), key.to_string());
        if let Some((prev_owner, prev_val)) = self.owners.get(&map_key) {
            if prev_owner != recipe_id {
                self.warnings
                    .push(format!("conflict on {target_label} key {key:?}: {recipe_id} overrides {prev_owner}"));
                self.conflicts.push(KeyConflict {
                    target: target_label.to_string(),
                    key: key.to_string(),
                    winner_recipe_id: recipe_id.to_string(),
                    loser_recipe_id: prev_owner.clone(),
                    previous_value: prev_val.clone(),
                    new_value: after.clone(),
                });
            }
        }
        self.owners.insert(map_key, (recipe_id.to_string(), after.clone()));
        self.diffs.push(KeyDiff {
            target: target_label.to_string(),
            key: key.to_string(),
            recipe_id: recipe_id.to_string(),
            before,
            after,
        });
    }
}

fn check_expect_sha256(
    patch: &ParsedContentPatch,
    outer_sha256: &str,
    inner_sha256: Option<&str>,
    tracker: &mut PatchTracker,
) -> bool {
    let Some(expected) = patch.expect_sha256.as_deref() else {
        return true;
    };
    let matches_outer = expected.eq_ignore_ascii_case(outer_sha256);
    let matches_inner = inner_sha256.is_some_and(|h| expected.eq_ignore_ascii_case(h));
    if matches_outer || matches_inner {
        true
    } else {
        let actual = inner_sha256.unwrap_or(outer_sha256);
        tracker.record_skip(patch, "expect-mismatch", format!("expected sha256 {expected}, actual {actual}"));
        false
    }
}

fn resolve_msbt_value(val: &EntryPatchValue, locale: &str) -> Result<String> {
    match val {
        EntryPatchValue::Text(s) => Ok(s.clone()),
        EntryPatchValue::Localized(map) => {
            if let Some(v) = map.get(locale) {
                return Ok(v.clone());
            }
            if let Some(v) = map.get("en") {
                return Ok(v.clone());
            }
            map.values().next().cloned().ok_or_else(|| Error::Value("empty localized MSBT entry".into()))
        }
        _ => Err(Error::Value("MSBT patch entry must be text or locale table".into())),
    }
}

fn apply_structured_patches_to_bytes(
    target_label: &str,
    original_bytes: &[u8],
    outer_sha256: &str,
    is_inner_member: bool,
    patches: &[&ParsedContentPatch],
    options: &MergeOptions,
    tracker: &mut PatchTracker,
) -> Result<(Vec<u8>, &'static str)> {
    let inner_sha = if is_inner_member { Some(sha256_hex(original_bytes)) } else { None };
    let detected = detect_inner_format(original_bytes, Some(target_label));

    // Check expect_sha256 and format compatibility per patch so one bad recipe disables only itself.
    let mut eligible: Vec<&ParsedContentPatch> = Vec::new();
    for &patch in patches {
        if !check_expect_sha256(patch, outer_sha256, inner_sha.as_deref(), tracker) {
            continue;
        }
        let kind_matches = match patch.kind {
            PatchKind::Msbt => detected == "msbt",
            PatchKind::Byml => detected == "byml",
            PatchKind::Json => detected == "json",
            PatchKind::Ini => detected == "ini",
        };
        if !kind_matches {
            tracker.record_skip(
                patch,
                "format-mismatch",
                format!("patch kind {:?} does not match target format {:?}", patch.kind.as_str(), detected),
            );
            continue;
        }
        if let Some(ref exp_fmt) = patch.expect_format {
            let ef = exp_fmt.to_ascii_lowercase();
            let ok = match detected {
                "msbt" => ef == "msbt",
                "byml" => ef == "byml" || ef == "bgyml",
                "json" => ef == "json",
                "ini" => ef == "ini" || ef == "ue_ini",
                _ => false,
            };
            if !ok {
                tracker.record_skip(
                    patch,
                    "format-mismatch",
                    format!("expected format {exp_fmt:?}, actual {detected:?}"),
                );
                continue;
            }
        }
        eligible.push(patch);
    }

    if eligible.is_empty() {
        return Ok((original_bytes.to_vec(), detected));
    }

    match detected {
        "msbt" => {
            let mut msbt = MsbtFile::parse(original_bytes)?;
            let locale = options.effective_locale();
            for patch in eligible {
                let mut count = 0usize;
                for (label, val) in &patch.entries {
                    let text = resolve_msbt_value(val, locale)?;
                    let before = msbt.set_label(label, &text)?;
                    tracker.record_write(target_label, label, &patch.id, before, text);
                    count += 1;
                }
                tracker.applied.push(AppliedRecipe {
                    id: patch.id.clone(),
                    source: patch.source.clone(),
                    layer: patch.layer.as_str().to_string(),
                    kind: patch.kind.as_str().to_string(),
                    target: patch.target.clone(),
                    entry_count: count,
                });
            }
            Ok((msbt.serialize()?, "msbt"))
        }
        "byml" => {
            let mut byml = BymlFile::parse(original_bytes)?;
            for patch in eligible {
                let mut count = 0usize;
                for (key, val) in &patch.entries {
                    let EntryPatchValue::Byml(bv) = val else {
                        return Err(Error::Value(format!("BYML patch {} has non-BYML entry {key:?}", patch.id)));
                    };
                    if let BymlValue::Hash(map) = bv {
                        if !map.is_empty() {
                            let mut leaves = Vec::new();
                            let (base_segs, base_canon) = split_byml_path(&byml.root, key);
                            let base_prefix = if base_segs.len() > 1 { base_canon } else { key.clone() };
                            collect_byml_patch_leaves(&base_prefix, bv, &mut leaves);
                            for (leaf_path, leaf_val) in leaves {
                                let (segs, canonical) = split_byml_path(&byml.root, &leaf_path);
                                let before = byml_get_path(&byml.root, &segs).map(byml_value_display);
                                byml_set_path(&mut byml.root, &segs, leaf_val, byml.version)?;
                                let after =
                                    byml_get_path(&byml.root, &segs).map(byml_value_display).unwrap_or_default();
                                tracker.record_write(target_label, &canonical, &patch.id, before, after);
                                count += 1;
                            }
                            continue;
                        }
                    }
                    let (segs, canonical) = split_byml_path(&byml.root, key);
                    let before = byml_get_path(&byml.root, &segs).map(byml_value_display);
                    byml_set_path(&mut byml.root, &segs, bv.clone(), byml.version)?;
                    let after = byml_get_path(&byml.root, &segs).map(byml_value_display).unwrap_or_default();
                    tracker.record_write(target_label, &canonical, &patch.id, before, after);
                    count += 1;
                }
                for del_key in &patch.delete_keys {
                    let (segs, canonical) = split_byml_path(&byml.root, del_key);
                    let before = byml_delete_path(&mut byml.root, &segs).as_ref().map(byml_value_display);
                    tracker.record_write(target_label, &canonical, &patch.id, before, "null".to_string());
                    count += 1;
                }
                for action in &patch.scale_float {
                    if let Some(ref flt) = action.inner_filter {
                        if !glob_match(flt, target_label) {
                            continue;
                        }
                    }
                    let (segs, _) = split_byml_path(&byml.root, &action.key);
                    let mut matches = Vec::new();
                    collect_byml_scale_targets(&mut byml.root, &segs, String::new(), &mut matches);
                    if matches.is_empty() {
                        tracker.record_skip(
                            patch,
                            "target-missing",
                            format!("scale_float key {:?} matched no entries in {target_label}", action.key),
                        );
                        continue;
                    }
                    for (canonical, node) in matches {
                        let Some(orig) = (match *node {
                            BymlValue::Float(f) => Some(f64::from(f)),
                            BymlValue::Double(d) => Some(d),
                            _ => None,
                        }) else {
                            continue;
                        };
                        if let Some(exp) = action.expect {
                            if (orig - exp).abs() > 1e-5 {
                                tracker.record_skip(
                                    patch,
                                    "expect-mismatch",
                                    format!("scale_float {canonical}: expected {exp}, found {orig}"),
                                );
                                continue;
                            }
                        }
                        if let Some(lo) = action.expect_min {
                            if orig < lo - 1e-5 {
                                tracker.record_skip(
                                    patch,
                                    "expect-mismatch",
                                    format!("scale_float {canonical}: {orig} below expect_min {lo}"),
                                );
                                continue;
                            }
                        }
                        if let Some(hi) = action.expect_max {
                            if orig > hi + 1e-5 {
                                tracker.record_skip(
                                    patch,
                                    "expect-mismatch",
                                    format!("scale_float {canonical}: {orig} above expect_max {hi}"),
                                );
                                continue;
                            }
                        }
                        let mut scaled = orig * action.factor;
                        if let Some(lo) = action.min {
                            scaled = scaled.max(lo);
                        }
                        if let Some(hi) = action.max {
                            scaled = scaled.min(hi);
                        }
                        let before = byml_value_display(node);
                        match node {
                            BymlValue::Float(f) => *f = scaled as f32,
                            BymlValue::Double(d) => *d = scaled,
                            _ => {}
                        }
                        let after = byml_value_display(node);
                        tracker.record_write(target_label, &canonical, &patch.id, Some(before), after);
                        count += 1;
                    }
                }
                if count > 0
                    || (patch.entries.is_empty() && patch.delete_keys.is_empty() && patch.scale_float.is_empty())
                {
                    tracker.applied.push(AppliedRecipe {
                        id: patch.id.clone(),
                        source: patch.source.clone(),
                        layer: patch.layer.as_str().to_string(),
                        kind: patch.kind.as_str().to_string(),
                        target: patch.target.clone(),
                        entry_count: count,
                    });
                }
            }
            Ok((byml.serialize()?, "byml"))
        }
        "json" => {
            let mut doc: JsonValue = serde_json::from_slice(original_bytes)
                .map_err(|e| Error::Value(format!("invalid JSON target: {e}")))?;
            for patch in eligible {
                let mut count = 0usize;
                for (key, val) in &patch.entries {
                    let EntryPatchValue::Json(jv) = val else {
                        return Err(Error::Value(format!("JSON patch {} has non-JSON entry {key:?}", patch.id)));
                    };
                    if jv.is_object() {
                        // Flatten object leaves for accurate per-key diff and conflict tracking,
                        // and apply via RFC 7396 merge so sibling keys remain untouched.
                        let mut leaf_pairs = Vec::new();
                        collect_json_patch_leaves(key, jv, &mut leaf_pairs);
                        if key.contains('.') && !doc.as_object().is_some_and(|o| o.contains_key(key)) {
                            for (leaf_path, leaf_val) in leaf_pairs {
                                let before = json_get_dot_path(&doc, &leaf_path).map(json_value_display);
                                json_set_dot_path(&mut doc, &leaf_path, leaf_val.clone());
                                tracker.record_write(
                                    target_label,
                                    &leaf_path,
                                    &patch.id,
                                    before,
                                    json_value_display(&leaf_val),
                                );
                                count += 1;
                            }
                        } else {
                            let mut before_map = Vec::with_capacity(leaf_pairs.len());
                            for (leaf_path, _) in &leaf_pairs {
                                before_map.push(json_get_dot_path(&doc, leaf_path).map(json_value_display));
                            }
                            let mut wrapper = JsonMap::new();
                            wrapper.insert(key.clone(), jv.clone());
                            apply_rfc7396_merge(&mut doc, &JsonValue::Object(wrapper));
                            for ((leaf_path, leaf_val), before) in leaf_pairs.into_iter().zip(before_map) {
                                tracker.record_write(
                                    target_label,
                                    &leaf_path,
                                    &patch.id,
                                    before,
                                    json_value_display(&leaf_val),
                                );
                                count += 1;
                            }
                        }
                    } else {
                        let before = json_get_dot_path(&doc, key).map(json_value_display);
                        json_set_dot_path(&mut doc, key, jv.clone());
                        tracker.record_write(target_label, key, &patch.id, before, json_value_display(jv));
                        count += 1;
                    }
                }
                for del_key in &patch.delete_keys {
                    let before = json_set_dot_path(&mut doc, del_key, JsonValue::Null).as_ref().map(json_value_display);
                    tracker.record_write(target_label, del_key, &patch.id, before, "null".to_string());
                    count += 1;
                }
                tracker.applied.push(AppliedRecipe {
                    id: patch.id.clone(),
                    source: patch.source.clone(),
                    layer: patch.layer.as_str().to_string(),
                    kind: patch.kind.as_str().to_string(),
                    target: patch.target.clone(),
                    entry_count: count,
                });
            }
            let mut rendered = serde_json::to_string_pretty(&doc)
                .map_err(|e| Error::Value(format!("failed to serialize JSON output: {e}")))?;
            rendered.push('\n');
            Ok((rendered.into_bytes(), "json"))
        }
        "ini" => {
            let mut ini = IniDocument::parse(original_bytes)?;
            for patch in eligible {
                let mut count = 0usize;
                for (key, val) in &patch.entries {
                    match val {
                        EntryPatchValue::IniSection(pairs) => {
                            for (ik, iv) in pairs {
                                let before = ini.set(key, ik, iv);
                                let canonical = format_ini_key(key, ik);
                                tracker.record_write(target_label, &canonical, &patch.id, before, iv.clone());
                                count += 1;
                            }
                        }
                        EntryPatchValue::Text(s) => {
                            let (sec, ik) = split_ini_flat_key(key);
                            let before = ini.set(&sec, &ik, s);
                            let canonical = format_ini_key(&sec, &ik);
                            tracker.record_write(target_label, &canonical, &patch.id, before, s.clone());
                            count += 1;
                        }
                        _ => {
                            return Err(Error::Value(format!("INI patch {} has unsupported entry {key:?}", patch.id)));
                        }
                    }
                }
                tracker.applied.push(AppliedRecipe {
                    id: patch.id.clone(),
                    source: patch.source.clone(),
                    layer: patch.layer.as_str().to_string(),
                    kind: patch.kind.as_str().to_string(),
                    target: patch.target.clone(),
                    entry_count: count,
                });
            }
            Ok((ini.serialize(), "ini"))
        }
        other => Err(Error::Value(format!("unsupported structured content format {other:?}"))),
    }
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let p = pattern.as_bytes();
    let t = text.as_bytes();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_pi: Option<usize> = None;
    let mut star_ti = 0usize;
    while ti < t.len() {
        if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star_pi = Some(pi);
            pi += 1;
            star_ti = ti;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

fn collect_byml_scale_targets<'a>(
    node: &'a mut BymlValue,
    segs: &[&str],
    prefix: String,
    out: &mut Vec<(String, &'a mut BymlValue)>,
) {
    if segs.is_empty() {
        out.push((prefix, node));
        return;
    }
    let head = segs[0];
    let rest = &segs[1..];
    match node {
        BymlValue::Hash(map) => {
            if head.contains('*') {
                for (k, v) in map.iter_mut() {
                    if glob_match(head, k) {
                        let next_prefix = if prefix.is_empty() { k.clone() } else { format!("{prefix}/{k}") };
                        collect_byml_scale_targets(v, rest, next_prefix, out);
                    }
                }
            } else if let Some(v) = map.get_mut(head) {
                let next_prefix = if prefix.is_empty() { head.to_string() } else { format!("{prefix}/{head}") };
                collect_byml_scale_targets(v, rest, next_prefix, out);
            }
        }
        BymlValue::Array(items) => {
            for (i, item) in items.iter_mut().enumerate() {
                if head == "*" {
                    let next_prefix = if prefix.is_empty() { format!("[{i}]") } else { format!("{prefix}[{i}]") };
                    collect_byml_scale_targets(item, rest, next_prefix, out);
                } else if let Ok(idx) = head.parse::<usize>() {
                    if i == idx {
                        let next_prefix = if prefix.is_empty() { format!("[{i}]") } else { format!("{prefix}[{i}]") };
                        collect_byml_scale_targets(item, rest, next_prefix, out);
                    }
                }
            }
        }
        _ => {}
    }
}

fn collect_byml_patch_leaves(prefix: &str, value: &BymlValue, out: &mut Vec<(String, BymlValue)>) {
    match value {
        BymlValue::Hash(map) if !map.is_empty() => {
            for (k, v) in map {
                let path = if prefix.is_empty() { k.clone() } else { format!("{prefix}/{k}") };
                collect_byml_patch_leaves(&path, v, out);
            }
        }
        other => out.push((prefix.to_string(), other.clone())),
    }
}

fn collect_json_patch_leaves(prefix: &str, value: &JsonValue, out: &mut Vec<(String, JsonValue)>) {
    match value {
        JsonValue::Object(map) if !map.is_empty() => {
            for (k, v) in map {
                let path = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                collect_json_patch_leaves(&path, v, out);
            }
        }
        other => out.push((prefix.to_string(), other.clone())),
    }
}

/// Deterministically merges 1..N `mistel-content-patch/1` recipes against an untouched input file in memory.
pub fn merge_recipes(
    original_bytes: &[u8],
    recipes: &[ParsedRecipe],
    options: &MergeOptions,
) -> Result<ContentMergeOutput> {
    if original_bytes.len() > MAX_CONTENT_FILE_BYTES {
        return Err(Error::Value(format!("input content exceeds {} byte limit", MAX_CONTENT_FILE_BYTES)));
    }
    let input_sha256 = sha256_hex(original_bytes);
    let mut tracker = PatchTracker::new();

    // Sort all patches deterministically by (layer, recipe_index, patch_index).
    let mut scheduled: Vec<ScheduledPatch<'_>> = Vec::new();
    for (r_idx, recipe) in recipes.iter().enumerate() {
        for (p_idx, patch) in recipe.patches.iter().enumerate() {
            scheduled.push(ScheduledPatch { patch, order: (patch.layer, r_idx, p_idx) });
        }
    }
    scheduled.sort_by_key(|s| s.order);

    // Filter by active feature flags first.
    let mut active_patches: Vec<&ParsedContentPatch> = Vec::new();
    for item in scheduled {
        if evaluate_when(item.patch.when.as_deref(), &options.active_features) {
            active_patches.push(item.patch);
        } else {
            tracker.record_skip(
                item.patch,
                "feature-disabled",
                format!("condition {:?} is not active", item.patch.when.as_deref().unwrap_or("")),
            );
        }
    }

    // Transparently unwrap Yaz0 if present.
    let (unwrapped, yaz0_header) = if is_yaz0(original_bytes) {
        let (dec, hdr) = decompress_yaz0(original_bytes)?;
        (dec, Some(hdr))
    } else {
        (original_bytes.to_vec(), None)
    };
    let was_yaz0 = yaz0_header.is_some();

    let (merged_bytes, format_name) = if is_sarc(&unwrapped) {
        let mut sarc = SarcArchive::parse(&unwrapped)?;
        let mut grouped: BTreeMap<String, Vec<&ParsedContentPatch>> = BTreeMap::new();
        for patch in active_patches {
            let (_, inner) = split_target_path(&patch.target);
            let Some(member_path) = inner else {
                tracker.record_skip(
                    patch,
                    "format-mismatch",
                    "target is a SARC/SZS archive, so recipe target must specify !<inner-member>",
                );
                continue;
            };
            grouped.entry(normalize_archive_member(member_path)).or_default().push(patch);
        }

        let mut any_inner_modified = false;
        for (member_pattern, member_patches) in grouped {
            let matched_indices: Vec<usize> = if member_pattern.contains('*') {
                sarc.entries
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| {
                        e.name.as_deref().is_some_and(|n| glob_match(&member_pattern, &normalize_archive_member(n)))
                    })
                    .map(|(i, _)| i)
                    .collect()
            } else {
                sarc.find_entry_index(&member_pattern).into_iter().collect()
            };
            if matched_indices.is_empty() {
                for patch in member_patches {
                    tracker.record_skip(
                        patch,
                        "target-missing",
                        format!("archive member {member_pattern:?} not found in SARC"),
                    );
                }
                continue;
            }
            for idx in matched_indices {
                let member_name = sarc.entries[idx]
                    .name
                    .clone()
                    .map(|n| normalize_archive_member(&n))
                    .unwrap_or_else(|| member_pattern.clone());
                let before_applied = tracker.applied.len();
                let orig_member_bytes = sarc.entries[idx].data.clone();
                let (patched_member, _) = apply_structured_patches_to_bytes(
                    &member_name,
                    &orig_member_bytes,
                    &input_sha256,
                    true,
                    &member_patches,
                    options,
                    &mut tracker,
                )?;
                if tracker.applied.len() > before_applied {
                    sarc.entries[idx].data = patched_member;
                    any_inner_modified = true;
                }
            }
        }

        let final_bytes = if any_inner_modified {
            let repacked = sarc.serialize()?;
            if let Some(hdr) = yaz0_header {
                compress_yaz0(&repacked, hdr.alignment, hdr.reserved)?
            } else {
                repacked
            }
        } else {
            original_bytes.to_vec()
        };
        (final_bytes, if was_yaz0 { "szs+sarc".to_string() } else { "sarc".to_string() })
    } else {
        let mut direct_patches = Vec::new();
        for patch in active_patches {
            let (_, inner) = split_target_path(&patch.target);
            if inner.is_some() {
                tracker.record_skip(
                    patch,
                    "format-mismatch",
                    "recipe specifies an archive inner path (!), but input file is not a SARC/SZS archive",
                );
            } else {
                direct_patches.push(patch);
            }
        }
        let target_label = direct_patches.first().map(|p| p.target.as_str()).unwrap_or("target");
        let before_applied = tracker.applied.len();
        let (patched_inner, fmt) = apply_structured_patches_to_bytes(
            target_label,
            &unwrapped,
            &input_sha256,
            false,
            &direct_patches,
            options,
            &mut tracker,
        )?;
        let final_bytes = if tracker.applied.len() > before_applied {
            if let Some(hdr) = yaz0_header {
                compress_yaz0(&patched_inner, hdr.alignment, hdr.reserved)?
            } else {
                patched_inner
            }
        } else {
            original_bytes.to_vec()
        };
        (final_bytes, fmt.to_string())
    };

    let output_sha256 = sha256_hex(&merged_bytes);
    let changed = output_sha256 != input_sha256;

    Ok(ContentMergeOutput {
        bytes: merged_bytes,
        report: ContentMergeReport {
            ok: true,
            format: format_name,
            was_yaz0,
            input_sha256,
            output_sha256,
            changed,
            applied_recipes: tracker.applied,
            skipped_recipes: tracker.skipped,
            diffs: tracker.diffs,
            conflicts: tracker.conflicts,
            warnings: tracker.warnings,
        },
    })
}

/// Dry-runs 1..N recipe files against a local original file without touching disk.
pub fn preview_content_recipes(
    target_file: &Path,
    recipe_paths: &[PathBuf],
    options: &MergeOptions,
) -> Result<ContentMergeReport> {
    if recipe_paths.is_empty() {
        return Err(Error::Value("at least one recipe file is required".into()));
    }
    let original = read_checked_content_file(target_file)?;
    let mut recipes = Vec::with_capacity(recipe_paths.len());
    for rp in recipe_paths {
        recipes.push(parse_recipe_file(rp)?);
    }
    let merged = merge_recipes(&original, &recipes, options)?;
    Ok(merged.report)
}

fn paths_refer_to_same_file(input: &Path, output: &Path) -> Result<bool> {
    if input == output {
        return Ok(true);
    }
    let canon_in = std::fs::canonicalize(input).map_err(|e| io_error(input, &e))?;
    if output.exists() {
        let canon_out = std::fs::canonicalize(output).map_err(|e| io_error(output, &e))?;
        return Ok(same_canonical_path(&canon_in, &canon_out));
    }
    if let (Some(parent), Some(file_name)) = (output.parent(), output.file_name()) {
        let parent_dir = if parent.as_os_str().is_empty() { Path::new(".") } else { parent };
        if parent_dir.exists() {
            if let Ok(canon_parent) = std::fs::canonicalize(parent_dir) {
                let candidate = canon_parent.join(file_name);
                return Ok(same_canonical_path(&canon_in, &candidate));
            }
        }
    }
    Ok(false)
}

#[cfg(windows)]
fn same_canonical_path(a: &Path, b: &Path) -> bool {
    a == b || a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

#[cfg(not(windows))]
fn same_canonical_path(a: &Path, b: &Path) -> bool {
    a == b
}

/// Applies 1..N recipe files against `--input` and writes the merged overlay atomically to `--output`.
///
/// Refuses to proceed if `output` resolves to the same path as `input` so original dumps are never overwritten.
pub fn apply_content_recipes(
    input_file: &Path,
    output_file: &Path,
    recipe_paths: &[PathBuf],
    options: &MergeOptions,
) -> Result<ContentApplyReport> {
    if recipe_paths.is_empty() {
        return Err(Error::Value("at least one recipe file is required".into()));
    }
    if paths_refer_to_same_file(input_file, output_file)? {
        return Err(Error::Value(
            "refusing to overwrite original input file; --output must be a separate overlay path".into(),
        ));
    }
    let original = read_checked_content_file(input_file)?;
    let mut recipes = Vec::with_capacity(recipe_paths.len());
    for rp in recipe_paths {
        recipes.push(parse_recipe_file(rp)?);
    }
    let merged = merge_recipes(&original, &recipes, options)?;
    if let Some(parent) = output_file.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
        }
    }
    write_atomic(output_file, &merged.bytes)?;
    Ok(ContentApplyReport {
        input_path: input_file.display().to_string(),
        output_path: output_file.display().to_string(),
        written: true,
        output_bytes: merged.bytes.len(),
        merge: merged.report,
    })
}

// ---------------------------------------------------------------------------
// Content Recipe Draft Renderer & Safe Atomic Saver
// ---------------------------------------------------------------------------

/// Visual editor draft describing one `[[patch]]` rule in a `mistel-content-patch/1` TOML recipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeDraft {
    pub id: String,
    pub layer: String,
    #[serde(default)]
    pub when: Option<String>,
    pub kind: String,
    pub target: String,
    #[serde(default, alias = "expect_sha256")]
    pub expect_sha256: Option<String>,
    #[serde(default, alias = "expect_format")]
    pub expect_format: Option<String>,
    #[serde(default)]
    pub locale: String,
    pub entries: BTreeMap<String, String>,
}

/// Summary returned after safely writing a rendered `mistel-content-patch/1` recipe TOML file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeSaveReport {
    pub ok: bool,
    pub output_path: String,
    pub patch_id: String,
    pub entry_count: usize,
    pub bytes: usize,
    pub sha256: String,
    pub toml: String,
}

fn is_toml_int_literal(s: &str) -> bool {
    let digits = s.strip_prefix('-').unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    digits == "0" || !digits.starts_with('0')
}

fn is_toml_float_literal(s: &str) -> bool {
    let body = s.strip_prefix('-').unwrap_or(s);
    let Some((int_part, frac_part)) = body.split_once('.') else {
        return false;
    };
    if int_part.is_empty()
        || frac_part.is_empty()
        || !int_part.bytes().all(|b| b.is_ascii_digit())
        || !frac_part.bytes().all(|b| b.is_ascii_digit())
    {
        return false;
    }
    int_part == "0" || !int_part.starts_with('0')
}

fn render_scalar_or_string_toml(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed == "true" || trimmed == "false" {
        return trimmed.to_string();
    }
    if is_toml_int_literal(trimmed) && trimmed.parse::<i64>().is_ok() {
        return trimmed.to_string();
    }
    if is_toml_float_literal(trimmed) && trimmed.parse::<f64>().is_ok_and(|f| f.is_finite()) {
        return trimmed.to_string();
    }
    mncf::write::string(raw)
}

fn render_recipe_entry_value(kind: PatchKind, locale: &str, value: &str) -> String {
    match kind {
        PatchKind::Msbt => {
            if locale.is_empty() {
                mncf::write::string(value)
            } else {
                format!("{{ {} = {} }}", mncf::write::key(locale), mncf::write::string(value))
            }
        }
        PatchKind::Ini => mncf::write::string(value),
        PatchKind::Byml | PatchKind::Json => render_scalar_or_string_toml(value),
    }
}

/// Renders a [`RecipeDraft`] as a validated LF-only `mistel-content-patch/1` TOML recipe.
///
/// Immediately round-trip validates the generated TOML against Mistel's recipe parsers so invalid
/// TOML or malformed patch rules can never be produced.
pub fn render_content_recipe_toml(draft: &RecipeDraft) -> Result<String> {
    let id = draft.id.trim();
    if id.is_empty() {
        return Err(Error::Value("recipe patch id must not be empty".into()));
    }
    let layer = PatchLayer::parse(draft.layer.trim()).ok_or_else(|| {
        Error::Value(format!("unknown recipe layer {:?} (expected display, kit_content, or mod)", draft.layer))
    })?;
    let kind = PatchKind::parse(draft.kind.trim()).ok_or_else(|| {
        Error::Value(format!("unsupported recipe kind {:?} (expected msbt, byml, json, or ini)", draft.kind))
    })?;
    let target = draft.target.trim();
    if target.is_empty() {
        return Err(Error::Value("recipe target must not be empty".into()));
    }
    if draft.entries.is_empty() {
        return Err(Error::Value("recipe entries must not be empty".into()));
    }
    for k in draft.entries.keys() {
        if k.trim().is_empty() {
            return Err(Error::Value("recipe entry key must not be empty".into()));
        }
    }

    let when = draft.when.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let expect_sha256 = match draft.expect_sha256.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(s) => {
            if !is_hex64(s) {
                return Err(Error::Value("expect_sha256 must be 64 hexadecimal characters".into()));
            }
            Some(s.to_ascii_lowercase())
        }
    };
    let expect_format = match draft.expect_format.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(f) => Some(f.to_string()),
        None if expect_sha256.is_none() => Some(kind.as_str().to_string()),
        None => None,
    };

    let mut out = String::new();
    out.push_str("format = \"mistel-content-patch/1\"\n");
    out.push_str(&format!("layer = {}\n\n", mncf::write::string(layer.as_str())));
    out.push_str("[[patch]]\n");
    out.push_str(&format!("id = {}\n", mncf::write::string(id)));
    if let Some(w) = when {
        out.push_str(&format!("when = {}\n", mncf::write::string(w)));
    }
    out.push_str(&format!("kind = {}\n", mncf::write::string(kind.as_str())));
    out.push_str(&format!("target = {}\n", mncf::write::string(target)));
    if let Some(ref fmt) = expect_format {
        out.push_str(&format!("expect_format = {}\n", mncf::write::string(fmt)));
    }
    if let Some(ref sha) = expect_sha256 {
        out.push_str(&format!("expect_sha256 = {}\n", mncf::write::string(sha)));
    }
    out.push_str("\n[patch.entries]\n");

    let locale = draft.locale.trim();
    for (k, v) in &draft.entries {
        let rendered_key = mncf::write::key(k);
        let rendered_val = render_recipe_entry_value(kind, locale, v);
        out.push_str(&format!("{rendered_key} = {rendered_val}\n"));
    }

    if out.contains('\r') {
        return Err(Error::Value("rendered recipe contains CR bytes".into()));
    }

    let parsed = parse_recipe_bytes("<draft>", out.as_bytes())?;
    pnk::extra::parse_content_recipe("<draft>", out.as_bytes())?;
    if parsed.patches.len() != 1 {
        return Err(Error::Value("rendered recipe must contain exactly one patch rule".into()));
    }

    Ok(out)
}

fn recipe_matches_source_file(source: &Path, output: &Path) -> Result<bool> {
    if source.exists() {
        return paths_refer_to_same_file(source, output);
    }
    if same_canonical_path(source, output) {
        return Ok(true);
    }
    if let (Some(sp), Some(sf), Some(op), Some(of)) =
        (source.parent(), source.file_name(), output.parent(), output.file_name())
    {
        let sdir = if sp.as_os_str().is_empty() { Path::new(".") } else { sp };
        let odir = if op.as_os_str().is_empty() { Path::new(".") } else { op };
        if let (Ok(cs), Ok(co)) = (std::fs::canonicalize(sdir), std::fs::canonicalize(odir)) {
            return Ok(same_canonical_path(&cs.join(sf), &co.join(of)));
        }
    }
    Ok(false)
}

/// Safely validates, renders, and atomically writes a `mistel-content-patch/1` recipe TOML file.
///
/// Refuses to overwrite `source_file_opt` or write to any forbidden game/key extension.
pub fn save_content_recipe(
    output_path: &Path,
    draft: &RecipeDraft,
    source_file_opt: Option<&Path>,
) -> Result<RecipeSaveReport> {
    if output_path.as_os_str().is_empty() {
        return Err(Error::Value("recipe output path must not be empty".into()));
    }
    let normalized_out = output_path.to_string_lossy().replace('\\', "/");
    if crate::project::is_forbidden_entry(&normalized_out) {
        return Err(Error::Value(format!(
            "refusing to write recipe to forbidden game or key path {}",
            output_path.display()
        )));
    }
    if let Some(src) = source_file_opt {
        if !src.as_os_str().is_empty() && recipe_matches_source_file(src, output_path)? {
            return Err(Error::Value(
                "refusing to overwrite source content file; choose a separate .toml recipe path".into(),
            ));
        }
    }

    let toml = render_content_recipe_toml(draft)?;
    if draft.layer.trim().eq_ignore_ascii_case("mod") {
        let _ = validate_mod_recipe_bytes(&normalized_out, toml.as_bytes())?;
    }
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
        }
    }
    write_atomic(output_path, toml.as_bytes())?;

    Ok(RecipeSaveReport {
        ok: true,
        output_path: output_path.display().to_string(),
        patch_id: draft.id.trim().to_string(),
        entry_count: draft.entries.len(),
        bytes: toml.len(),
        sha256: sha256_hex(toml.as_bytes()),
        toml,
    })
}

/// Non-destructively upserts a single `[[patch]]` entry by `id` into an existing `content/*.toml`
/// recipe file using `toml_edit`, preserving comments and all other `[[patch]]` entries.
pub fn upsert_content_recipe_patch(
    output_path: &Path,
    draft: &RecipeDraft,
    source_file_opt: Option<&Path>,
) -> Result<RecipeSaveReport> {
    if !output_path.is_file() {
        return save_content_recipe(output_path, draft, source_file_opt);
    }
    let normalized_out = output_path.to_string_lossy().replace('\\', "/");
    if crate::project::is_forbidden_entry(&normalized_out) {
        return Err(Error::Value(format!(
            "refusing to write recipe to forbidden game or key path {}",
            output_path.display()
        )));
    }
    if let Some(src) = source_file_opt {
        if !src.as_os_str().is_empty() && recipe_matches_source_file(src, output_path)? {
            return Err(Error::Value(
                "refusing to overwrite source content file; choose a separate .toml recipe path".into(),
            ));
        }
    }

    let rendered_single = render_content_recipe_toml(draft)?;
    let single_doc = crate::toml_roundtrip::parse_doc(&rendered_single)?;
    let new_patch_raw = single_doc
        .get("patch")
        .and_then(toml_edit::Item::as_array_of_tables)
        .and_then(|arr| arr.get(0))
        .ok_or_else(|| Error::Value("rendered recipe draft missing [[patch]] entry".into()))?;
    let mut new_patch = toml_edit::Table::new();
    for (k, item) in new_patch_raw.iter() {
        match item {
            toml_edit::Item::Table(sub) => {
                let mut clean_sub = toml_edit::InlineTable::new();
                for (sk, sv) in sub.iter() {
                    if let Some(v) = sv.as_value() {
                        clean_sub.insert(sk, v.clone());
                    }
                }
                new_patch.insert(k, toml_edit::Item::Value(toml_edit::Value::InlineTable(clean_sub)));
            }
            other => {
                new_patch.insert(k, other.clone());
            }
        }
    }

    let existing_text = mncf::decode(&read(output_path)?)?;
    let mut doc = crate::toml_roundtrip::parse_doc(&existing_text)?;
    crate::toml_roundtrip::upsert_array_table_by_id(&mut doc, "patch", "id", draft.id.trim(), new_patch)?;
    let merged = crate::toml_roundtrip::render_doc(&doc);
    let _ = validate_recipe_bytes(&normalized_out, merged.as_bytes())?;
    write_atomic(output_path, merged.as_bytes())?;

    Ok(RecipeSaveReport {
        ok: true,
        output_path: output_path.display().to_string(),
        patch_id: draft.id.trim().to_string(),
        entry_count: draft.entries.len(),
        bytes: merged.len(),
        sha256: sha256_hex(merged.as_bytes()),
        toml: merged,
    })
}

// ---------------------------------------------------------------------------
// Synthetic binary tests (zero real game data)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_msbt_with_extra_sections(endian: Endian) -> Vec<u8> {
        let mut msbt = MsbtFile::new_utf16(
            endian,
            19,
            &[("1000", "Stock Title"), ("1042", "Online Play"), ("1043", "Wireless Play"), ("5000", "Stock Circuit")],
        );
        // Embed an untouched label containing an MSBT 0x000E control tag whose payload contains 0x0000.
        let mut tagged_bytes = Vec::new();
        for u in "Speed ".encode_utf16() {
            endian.write_u16(u, &mut tagged_bytes);
        }
        endian.write_u16(0x000E, &mut tagged_bytes); // control tag
        endian.write_u16(0x0001, &mut tagged_bytes); // group
        endian.write_u16(0x0002, &mut tagged_bytes); // tag
        endian.write_u16(0x0004, &mut tagged_bytes); // 4 param bytes (contains 0x0000!)
        tagged_bytes.extend_from_slice(&[0x00, 0x00, 0x00, 0x05]);
        for u in " cc".encode_utf16() {
            endian.write_u16(u, &mut tagged_bytes);
        }
        endian.write_u16(0x0000, &mut tagged_bytes);
        let idx = msbt.txt2().unwrap().entries.len() as u32;
        msbt.txt2_mut().unwrap().entries.push(tagged_bytes);
        let bucket = msbt_label_hash("9000", 19);
        msbt.lbl1_mut().unwrap().buckets[bucket].push(MsbtLabel { name: "9000".to_string(), index: idx });

        // Add preserved ATR1 and TSY1 sections verbatim.
        msbt.sections.insert(
            1,
            MsbtSection::Other {
                magic: *b"ATR1",
                reserved: [0; 8],
                data: vec![0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xAA, 0xBB],
            },
        );
        msbt.sections.push(MsbtSection::Other {
            magic: *b"TSY1",
            reserved: [0; 8],
            data: vec![0x11, 0x22, 0x33, 0x44, 0x55],
        });

        msbt.serialize().unwrap()
    }

    fn build_synthetic_szs(endian: Endian) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let msbt_bytes = build_synthetic_msbt_with_extra_sections(endian);
        let untouched_bin = b"UNTOUCHED_LAYOUT_ASSET_0123456789ABCDEF".to_vec();

        let mut sarc = SarcArchive::new(endian);
        sarc.add_entry("Common.msbt", msbt_bytes.clone());
        sarc.add_entry("Other/Untouched.bin", untouched_bin.clone());
        let sarc_bytes = sarc.serialize().unwrap();
        let szs_bytes = compress_yaz0(&sarc_bytes, 0x2000, 0).unwrap();
        (szs_bytes, msbt_bytes, untouched_bin)
    }

    #[test]
    fn msbt_roundtrip_le_and_be_preserves_control_codes_and_extra_sections() {
        for endian in [Endian::Little, Endian::Big] {
            let raw = build_synthetic_msbt_with_extra_sections(endian);
            assert!(is_msbt(&raw));
            assert_eq!(raw.len() % 16, 0);

            let mut parsed = MsbtFile::parse(&raw).unwrap();
            assert_eq!(parsed.endian, endian);
            let orig_9000 = parsed.get_label_raw("9000").unwrap().to_vec();
            let listed = parsed.list_entries();
            assert_eq!(listed.get("1000").map(String::as_str), Some("Stock Title"));
            assert_eq!(listed.get("1042").map(String::as_str), Some("Online Play"));
            assert_eq!(listed.get("9000").map(String::as_str), Some("Speed [tag:0001:0002] cc"));

            let prev = parsed.set_label("1042", "Peanuts Online").unwrap();
            assert_eq!(prev.as_deref(), Some("Online Play"));

            let out = parsed.serialize().unwrap();
            assert_eq!(out.len() % 16, 0);
            let reparsed = MsbtFile::parse(&out).unwrap();
            assert_eq!(reparsed.get_label("1042").as_deref(), Some("Peanuts Online"));
            assert_eq!(reparsed.get_label("1000").as_deref(), Some("Stock Title"));
            // Untouched control-code entry must be byte-for-byte identical.
            assert_eq!(reparsed.get_label_raw("9000").unwrap(), orig_9000.as_slice());
            // Preserved ATR1 and TSY1 sections must be verbatim.
            assert!(matches!(
                &reparsed.sections[1],
                MsbtSection::Other { magic, data, .. } if magic == b"ATR1" && data == &vec![0x05, 0, 0, 0, 0, 0, 0, 0, 0xAA, 0xBB]
            ));
            assert!(matches!(
                reparsed.sections.last().unwrap(),
                MsbtSection::Other { magic, data, .. } if magic == b"TSY1" && data == &vec![0x11, 0x22, 0x33, 0x44, 0x55]
            ));
        }
    }

    #[test]
    fn yaz0_and_sarc_roundtrip_le_and_be() {
        for endian in [Endian::Little, Endian::Big] {
            let (szs, msbt_bytes, untouched) = build_synthetic_szs(endian);
            assert!(is_yaz0(&szs));
            let (dec, hdr) = decompress_yaz0(&szs).unwrap();
            assert_eq!(hdr.alignment, 0x2000);
            assert!(is_sarc(&dec));
            let sarc = SarcArchive::parse(&dec).unwrap();
            assert_eq!(sarc.endian, endian);
            assert_eq!(sarc.entries.len(), 2);
            assert_eq!(sarc.entries[sarc.find_entry_index("Common.msbt").unwrap()].data, msbt_bytes);
            assert_eq!(sarc.entries[sarc.find_entry_index("Other/Untouched.bin").unwrap()].data, untouched);
        }
    }

    #[test]
    fn conflict_free_two_recipe_merge_inside_szs_msbt() {
        let (szs, _, untouched) = build_synthetic_szs(Endian::Little);

        let recipe_online = parse_recipe_bytes(
            "content/online.toml",
            b"format = \"mistel-content-patch/1\"\n\
              layer = \"kit_content\"\n\n\
              [[patch]]\n\
              id = \"peanuts-online-labels\"\n\
              when = \"feature:peanuts_online\"\n\
              kind = \"msbt\"\n\
              target = \"romfs:UI/Message/*/Common.szs!Common.msbt\"\n\
              expect_format = \"msbt\"\n\n\
              [patch.entries]\n\
              \"1042\" = { en = \"Peanuts Online\", de = \"Peanuts Online\" }\n\
              \"1043\" = { en = \"Peanuts Local\", de = \"Peanuts Lokal\" }\n",
        )
        .unwrap();

        let recipe_mod = parse_recipe_bytes(
            "mods/custom_tracks.toml",
            b"format = \"mistel-content-patch/1\"\n\
              layer = \"mod\"\n\n\
              [[patch]]\n\
              id = \"custom-tracks-names\"\n\
              kind = \"msbt\"\n\
              target = \"Common.szs!Common.msbt\"\n\
              expect_format = \"msbt\"\n\n\
              [patch.entries]\n\
              \"5000\" = \"Sunset Circuit\"\n",
        )
        .unwrap();

        // Pass mod first and kit_content second to also verify deterministic layer sorting.
        let opts = MergeOptions::with_features(["peanuts_online"]);
        let merged = merge_recipes(&szs, &[recipe_mod.clone(), recipe_online.clone()], &opts).unwrap();
        assert!(merged.report.ok);
        assert!(merged.report.was_yaz0);
        assert!(merged.report.changed);
        assert!(merged.report.conflicts.is_empty());
        assert_eq!(merged.report.applied_recipes.len(), 2);
        assert_eq!(merged.report.applied_recipes[0].id, "peanuts-online-labels");
        assert_eq!(merged.report.applied_recipes[1].id, "custom-tracks-names");

        // Verify the merged .szs decompresses and contains BOTH recipe edits plus untouched data.
        assert!(is_yaz0(&merged.bytes));
        let (sarc_bytes, _) = decompress_yaz0(&merged.bytes).unwrap();
        let sarc = SarcArchive::parse(&sarc_bytes).unwrap();
        assert_eq!(sarc.entries[sarc.find_entry_index("Other/Untouched.bin").unwrap()].data, untouched);

        let msbt = MsbtFile::parse(&sarc.entries[sarc.find_entry_index("Common.msbt").unwrap()].data).unwrap();
        assert_eq!(msbt.get_label("1042").as_deref(), Some("Peanuts Online"));
        assert_eq!(msbt.get_label("1043").as_deref(), Some("Peanuts Local"));
        assert_eq!(msbt.get_label("5000").as_deref(), Some("Sunset Circuit"));
        assert_eq!(msbt.get_label("1000").as_deref(), Some("Stock Title"));
        assert_eq!(msbt.get_label("9000").as_deref(), Some("Speed [tag:0001:0002] cc"));
    }

    #[test]
    fn feature_toggle_off_keeps_stock_labels_while_mod_applies() {
        let (szs, _, _) = build_synthetic_szs(Endian::Little);

        let recipe_online = parse_recipe_bytes(
            "content/online.toml",
            b"format = \"mistel-content-patch/1\"\n\n\
              [[patch]]\n\
              id = \"peanuts-online-labels\"\n\
              when = \"feature:peanuts_online\"\n\
              kind = \"msbt\"\n\
              target = \"Common.szs!Common.msbt\"\n\
              expect_format = \"msbt\"\n\n\
              [patch.entries]\n\
              \"1042\" = \"Peanuts Online\"\n\
              \"1043\" = \"Peanuts Local\"\n",
        )
        .unwrap();

        let recipe_mod = parse_recipe_bytes(
            "mods/custom_tracks.toml",
            b"format = \"mistel-content-patch/1\"\n\
              layer = \"mod\"\n\n\
              [[patch]]\n\
              id = \"custom-tracks-names\"\n\
              kind = \"msbt\"\n\
              target = \"Common.szs!Common.msbt\"\n\
              expect_format = \"msbt\"\n\n\
              [patch.entries]\n\
              \"5000\" = \"Sunset Circuit\"\n",
        )
        .unwrap();

        let opts = MergeOptions::default(); // peanuts_online OFF
        let merged = merge_recipes(&szs, &[recipe_online, recipe_mod], &opts).unwrap();
        assert_eq!(merged.report.applied_recipes.len(), 1);
        assert_eq!(merged.report.applied_recipes[0].id, "custom-tracks-names");
        assert_eq!(merged.report.skipped_recipes.len(), 1);
        assert_eq!(merged.report.skipped_recipes[0].id, "peanuts-online-labels");
        assert_eq!(merged.report.skipped_recipes[0].reason, "feature-disabled");

        let (sarc_bytes, _) = decompress_yaz0(&merged.bytes).unwrap();
        let sarc = SarcArchive::parse(&sarc_bytes).unwrap();
        let msbt = MsbtFile::parse(&sarc.entries[sarc.find_entry_index("Common.msbt").unwrap()].data).unwrap();
        assert_eq!(msbt.get_label("1042").as_deref(), Some("Online Play"));
        assert_eq!(msbt.get_label("1043").as_deref(), Some("Wireless Play"));
        assert_eq!(msbt.get_label("5000").as_deref(), Some("Sunset Circuit"));
    }

    #[test]
    fn same_key_conflict_detection_and_expect_sha256_fail_safe() {
        let (szs, _, _) = build_synthetic_szs(Endian::Big);
        let wrong_sha = "0".repeat(64);

        let recipe_a = parse_recipe_bytes(
            "kit.toml",
            b"format = \"mistel-content-patch/1\"\n\
              layer = \"kit_content\"\n\n\
              [[patch]]\n\
              id = \"kit-rename\"\n\
              kind = \"msbt\"\n\
              target = \"Common.szs!Common.msbt\"\n\
              expect_format = \"msbt\"\n\n\
              [patch.entries]\n\
              \"1042\" = \"Kit Label\"\n",
        )
        .unwrap();

        let recipe_b = parse_recipe_bytes(
            "mod.toml",
            b"format = \"mistel-content-patch/1\"\n\
              layer = \"mod\"\n\n\
              [[patch]]\n\
              id = \"mod-rename\"\n\
              kind = \"msbt\"\n\
              target = \"Common.szs!Common.msbt\"\n\
              expect_format = \"msbt\"\n\n\
              [patch.entries]\n\
              \"1042\" = \"Mod Override Label\"\n",
        )
        .unwrap();

        let bad_sha_toml = format!(
            "format = \"mistel-content-patch/1\"\n\
             layer = \"mod\"\n\n\
             [[patch]]\n\
             id = \"stale-pin\"\n\
             kind = \"msbt\"\n\
             target = \"Common.szs!Common.msbt\"\n\
             expect_sha256 = \"{wrong_sha}\"\n\n\
             [patch.entries]\n\
             \"1000\" = \"Should Not Apply\"\n"
        );
        let recipe_bad_sha = parse_recipe_bytes("stale.toml", bad_sha_toml.as_bytes()).unwrap();

        let merged = merge_recipes(&szs, &[recipe_a, recipe_b, recipe_bad_sha], &MergeOptions::default()).unwrap();
        assert!(merged.report.ok);
        assert_eq!(merged.report.applied_recipes.len(), 2);
        assert_eq!(merged.report.skipped_recipes.len(), 1);
        assert_eq!(merged.report.skipped_recipes[0].id, "stale-pin");
        assert_eq!(merged.report.skipped_recipes[0].reason, "expect-mismatch");

        assert_eq!(merged.report.conflicts.len(), 1);
        let conflict = &merged.report.conflicts[0];
        assert_eq!(conflict.key, "1042");
        assert_eq!(conflict.loser_recipe_id, "kit-rename");
        assert_eq!(conflict.winner_recipe_id, "mod-rename");
        assert_eq!(conflict.previous_value, "Kit Label");
        assert_eq!(conflict.new_value, "Mod Override Label");

        let (sarc_bytes, _) = decompress_yaz0(&merged.bytes).unwrap();
        let sarc = SarcArchive::parse(&sarc_bytes).unwrap();
        let msbt = MsbtFile::parse(&sarc.entries[sarc.find_entry_index("Common.msbt").unwrap()].data).unwrap();
        assert_eq!(msbt.get_label("1042").as_deref(), Some("Mod Override Label"));
        assert_eq!(msbt.get_label("1000").as_deref(), Some("Stock Title"));
    }

    #[test]
    fn json_multi_recipe_conflict_free_merge() {
        let orig = br#"{
  "ui": {
    "online": "Online Play",
    "local": "Local Play",
    "untouched": true
  },
  "graphics": {
    "fps": 30,
    "vsync": true
  }
}
"#;
        let r1 = parse_recipe_bytes(
            "r1.toml",
            b"format = \"mistel-content-patch/1\"\n\n\
              [[patch]]\n\
              id = \"ui-online\"\n\
              kind = \"json\"\n\
              target = \"config.json\"\n\
              expect_format = \"json\"\n\n\
              [patch.entries.ui]\n\
              online = \"Peanuts Online\"\n",
        )
        .unwrap();
        let r2 = parse_recipe_bytes(
            "r2.toml",
            b"format = \"mistel-content-patch/1\"\n\
              layer = \"mod\"\n\n\
              [[patch]]\n\
              id = \"fps-boost\"\n\
              kind = \"json\"\n\
              target = \"config.json\"\n\
              expect_format = \"json\"\n\n\
              [patch.entries]\n\
              \"graphics.fps\" = 60\n",
        )
        .unwrap();

        let merged = merge_recipes(orig, &[r1, r2], &MergeOptions::default()).unwrap();
        assert!(merged.report.conflicts.is_empty());
        assert_eq!(merged.report.applied_recipes.len(), 2);
        let parsed: JsonValue = serde_json::from_slice(&merged.bytes).unwrap();
        assert_eq!(parsed["ui"]["online"], "Peanuts Online");
        assert_eq!(parsed["ui"]["local"], "Local Play");
        assert_eq!(parsed["ui"]["untouched"], true);
        assert_eq!(parsed["graphics"]["fps"], 60);
        assert_eq!(parsed["graphics"]["vsync"], true);
    }

    #[test]
    fn ini_multi_recipe_conflict_free_merge_preserves_comments() {
        let orig = b"; Engine defaults\n\
                     [/Script/Engine.RendererSettings]\n\
                     r.MaxAnisotropy=4\n\
                     r.MotionBlurQuality=3\n\n\
                     [Audio]\n\
                     MasterVolume=80\n";

        let r1 = parse_recipe_bytes(
            "kit_ini.toml",
            b"format = \"mistel-content-patch/1\"\n\
              layer = \"display\"\n\n\
              [[patch]]\n\
              id = \"screen-fill-ini\"\n\
              kind = \"ue_ini\"\n\
              target = \"Engine.ini\"\n\
              expect_format = \"ue_ini\"\n\n\
              [patch.entries.\"/Script/Engine.RendererSettings\"]\n\
              \"r.MaxAnisotropy\" = \"16\"\n",
        )
        .unwrap();

        let r2 = parse_recipe_bytes(
            "mod_ini.toml",
            b"format = \"mistel-content-patch/1\"\n\
              layer = \"mod\"\n\n\
              [[patch]]\n\
              id = \"audio-mod\"\n\
              kind = \"ue_ini\"\n\
              target = \"Engine.ini\"\n\
              expect_format = \"ue_ini\"\n\n\
              [patch.entries]\n\
              \"[Audio]MasterVolume\" = \"100\"\n\
              \"[Audio]VoiceVolume\" = \"90\"\n",
        )
        .unwrap();

        let merged = merge_recipes(orig, &[r2, r1], &MergeOptions::default()).unwrap();
        assert!(merged.report.conflicts.is_empty());
        assert_eq!(merged.report.applied_recipes[0].id, "screen-fill-ini");
        assert_eq!(merged.report.applied_recipes[1].id, "audio-mod");
        let text = std::str::from_utf8(&merged.bytes).unwrap();
        assert!(text.contains("; Engine defaults"));
        assert!(text.contains("r.MaxAnisotropy=16"));
        assert!(text.contains("r.MotionBlurQuality=3"));
        assert!(text.contains("MasterVolume=100"));
        assert!(text.contains("VoiceVolume=90"));
        assert!(!text.contains('\r'));
    }

    #[test]
    fn apply_refuses_in_place_overwrite_of_input() {
        let dir = std::env::temp_dir().join(format!("mistel-content-inplace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let orig = dir.join("config.json");
        let recipe = dir.join("patch.toml");
        std::fs::write(&orig, b"{\"fps\":30}\n").unwrap();
        std::fs::write(
            &recipe,
            b"format = \"mistel-content-patch/1\"\n\n\
              [[patch]]\n\
              id = \"fps\"\n\
              kind = \"json\"\n\
              target = \"config.json\"\n\
              expect_format = \"json\"\n\n\
              [patch.entries]\n\
              fps = 60\n",
        )
        .unwrap();

        let err =
            apply_content_recipes(&orig, &orig, std::slice::from_ref(&recipe), &MergeOptions::default()).unwrap_err();
        assert!(err.to_string().contains("refusing to overwrite"));
        assert_eq!(std::fs::read(&orig).unwrap(), b"{\"fps\":30}\n");

        let overlay = dir.join("overlay").join("config.json");
        let res = apply_content_recipes(&orig, &overlay, &[recipe], &MergeOptions::default()).unwrap();
        assert!(res.written);
        assert_eq!(std::fs::read(&orig).unwrap(), b"{\"fps\":30}\n");
        let patched: JsonValue = serde_json::from_slice(&std::fs::read(&overlay).unwrap()).unwrap();
        assert_eq!(patched["fps"], 60);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn locale_selection_exact_sha256_pin_and_malformed_input_safety() {
        let (szs, _, _) = build_synthetic_szs(Endian::Little);
        let szs_sha = sha256_hex(&szs);

        let recipe_toml = format!(
            "format = \"mistel-content-patch/1\"\n\n\
             [[patch]]\n\
             id = \"de-labels\"\n\
             when = \"feature:peanuts_online\"\n\
             kind = \"msbt\"\n\
             target = \"Common.szs!Common.msbt\"\n\
             expect_sha256 = \"{szs_sha}\"\n\n\
             [patch.entries]\n\
             \"1043\" = {{ en = \"Peanuts Local\", de = \"Peanuts Lokal\" }}\n"
        );
        let recipe = parse_recipe_bytes("de.toml", recipe_toml.as_bytes()).unwrap();
        let mut opts = MergeOptions::with_features(["peanuts_online"]);
        opts.locale = "de".to_string();

        let merged = merge_recipes(&szs, &[recipe], &opts).unwrap();
        assert_eq!(merged.report.applied_recipes.len(), 1);
        assert!(merged.report.skipped_recipes.is_empty());

        let listed = list_content_bytes("Common.szs", &merged.bytes, Some("Common.msbt"), Some("Common.szs")).unwrap();
        assert_eq!(listed.entries.get("1043").map(String::as_str), Some("Peanuts Lokal"));

        // Listing SARC root returns archive members.
        let root_list = list_content_bytes("Common.szs", &merged.bytes, None, Some("Common.szs")).unwrap();
        assert_eq!(root_list.format, "szs+sarc");
        assert_eq!(root_list.archive_members.len(), 2);

        // Malformed/truncated binaries must return Err, never panic.
        for bad in [
            &b""[..],
            &b"Yaz0\xFF\xFF\xFF\xFF\x00\x00\x00\x00\x00\x00\x00\x00"[..],
            &b"Yaz0\x00\x00\x00\x10\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\xFF"[..],
            &b"SARC\x14\x00\xFF\xFE\x00\x00\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00"[..],
            &b"MsgStdBn\xFF\xFE\x00\x00\x01\x03\x05\x00\x00\x00\x20\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00"[..],
            &b"YB\x03\x00\xFF\xFF\xFF\x00\x00\x00\x00\x00\x10\x00\x00\x00"[..],
            &b"BY\x00\x07\x00\x00\x00\x10\x00\x00\x00\x00\x00\x00\x00\x20\xC2\xFF\xFF\xFF"[..],
        ] {
            let _ = decompress_yaz0(bad);
            let _ = SarcArchive::parse(bad);
            let _ = MsbtFile::parse(bad);
            let _ = BymlFile::parse(bad);
        }
    }

    fn build_synthetic_byml(endian: Endian, version: u16) -> BymlFile {
        let mut racing = BTreeMap::new();
        racing.insert("MaxSpeed".to_string(), BymlValue::Float(100.0));
        racing.insert("BoostScale".to_string(), BymlValue::Double(1.5));
        racing.insert("Laps".to_string(), BymlValue::Int(3));
        racing.insert("Mode".to_string(), BymlValue::String("GrandPrix".to_string()));
        racing.insert("Enabled".to_string(), BymlValue::Bool(true));

        let mut items = BTreeMap::new();
        items.insert("Frequency".to_string(), BymlValue::Float(1.0));
        items.insert("PoolId".to_string(), BymlValue::UInt(42));
        items.insert("Seed64".to_string(), BymlValue::Int64(-9_000_000_000));
        items.insert("Mask64".to_string(), BymlValue::UInt64(0x1122_3344_5566_7788));

        let mut root = BTreeMap::new();
        root.insert("Racing".to_string(), BymlValue::Hash(racing));
        root.insert("Items".to_string(), BymlValue::Hash(items));
        root.insert(
            "Tags".to_string(),
            BymlValue::Array(vec![BymlValue::String("Stock".to_string()), BymlValue::Null, BymlValue::Int(-7)]),
        );

        BymlFile::new_hash(endian, version, root).unwrap()
    }

    #[test]
    fn byml_roundtrip_le_and_be_preserves_all_node_types() {
        for (endian, version) in [(Endian::Little, 3), (Endian::Big, 2), (Endian::Little, 7)] {
            let orig = build_synthetic_byml(endian, version);
            let raw = orig.serialize().unwrap();
            assert!(is_byml(&raw));
            assert_eq!(detect_inner_format(&raw, Some("Params.byml")), "byml");

            let reparsed = BymlFile::parse(&raw).unwrap();
            assert_eq!(reparsed, orig);

            let listed = reparsed.list_entries();
            assert_eq!(listed.get("Racing/MaxSpeed").map(String::as_str), Some("100"));
            assert_eq!(listed.get("Racing/BoostScale").map(String::as_str), Some("1.5"));
            assert_eq!(listed.get("Racing/Laps").map(String::as_str), Some("3"));
            assert_eq!(listed.get("Racing/Mode").map(String::as_str), Some("GrandPrix"));
            assert_eq!(listed.get("Racing/Enabled").map(String::as_str), Some("true"));
            assert_eq!(listed.get("Items/PoolId").map(String::as_str), Some("42"));
            assert_eq!(listed.get("Items/Seed64").map(String::as_str), Some("-9000000000"));
            assert_eq!(
                listed.get("Items/Mask64").map(String::as_str),
                Some(0x1122_3344_5566_7788u64.to_string().as_str())
            );
            assert_eq!(listed.get("Tags[0]").map(String::as_str), Some("Stock"));
            assert_eq!(listed.get("Tags[1]").map(String::as_str), Some("null"));
            assert_eq!(listed.get("Tags[2]").map(String::as_str), Some("-7"));
        }
    }

    #[test]
    fn byml_multi_recipe_conflict_free_merge_inside_szs_and_conflict_diagnostics() {
        for endian in [Endian::Little, Endian::Big] {
            let byml_bytes = build_synthetic_byml(endian, 3).serialize().unwrap();
            let mut sarc = SarcArchive::new(endian);
            sarc.add_entry("Param/Params.byml", byml_bytes);
            sarc.add_entry("Other/Keep.bin", b"KEEP_ME_VERBATIM".to_vec());
            let szs = compress_yaz0(&sarc.serialize().unwrap(), 0x2000, 0).unwrap();

            let szs_list = list_content_bytes("Course.szs", &szs, None, Some("Course.szs")).unwrap();
            assert_eq!(szs_list.archive_members[0].format, "byml");
            let member_list =
                list_content_bytes("Course.szs", &szs, Some("Param/Params.byml"), Some("Course.szs")).unwrap();
            assert_eq!(member_list.format, "byml");
            assert_eq!(member_list.entries.get("Racing/MaxSpeed").map(String::as_str), Some("100"));

            let recipe_a = parse_recipe_bytes(
                "kit_speed.toml",
                b"format = \"mistel-content-patch/1\"\n\
                  layer = \"kit_content\"\n\n\
                  [[patch]]\n\
                  id = \"racing-speed\"\n\
                  kind = \"byml\"\n\
                  target = \"Course.szs!Param/Params.byml\"\n\
                  expect_format = \"byml\"\n\n\
                  [patch.entries]\n\
                  \"Racing/MaxSpeed\" = 125.0\n\
                  \"Racing/Mode\" = \"PeanutsCup\"\n",
            )
            .unwrap();

            let recipe_b = parse_recipe_bytes(
                "mod_items.toml",
                b"format = \"mistel-content-patch/1\"\n\
                  layer = \"mod\"\n\n\
                  [[patch]]\n\
                  id = \"items-balance\"\n\
                  kind = \"byml\"\n\
                  target = \"Course.szs!Param/Params.byml\"\n\
                  expect_format = \"byml\"\n\n\
                  [patch.entries]\n\
                  \"Items/Frequency\" = 1.25\n\
                  \"Racing/Enabled\" = false\n",
            )
            .unwrap();

            let wrong_sha = "f".repeat(64);
            let bad_sha_toml = format!(
                "format = \"mistel-content-patch/1\"\n\n\
                 [[patch]]\n\
                 id = \"stale-byml\"\n\
                 kind = \"byml\"\n\
                 target = \"Course.szs!Param/Params.byml\"\n\
                 expect_sha256 = \"{wrong_sha}\"\n\n\
                 [patch.entries]\n\
                 \"Racing/Laps\" = 99\n"
            );
            let recipe_stale = parse_recipe_bytes("stale.toml", bad_sha_toml.as_bytes()).unwrap();

            let merged = merge_recipes(&szs, &[recipe_b, recipe_a, recipe_stale], &MergeOptions::default()).unwrap();
            assert!(merged.report.ok);
            assert!(merged.report.conflicts.is_empty());
            assert_eq!(merged.report.applied_recipes.len(), 2);
            assert_eq!(merged.report.skipped_recipes.len(), 1);
            assert_eq!(merged.report.skipped_recipes[0].reason, "expect-mismatch");

            let (dec_sarc, _) = decompress_yaz0(&merged.bytes).unwrap();
            let sarc_out = SarcArchive::parse(&dec_sarc).unwrap();
            assert_eq!(
                sarc_out.entries[sarc_out.find_entry_index("Other/Keep.bin").unwrap()].data,
                b"KEEP_ME_VERBATIM"
            );
            let byml_out =
                BymlFile::parse(&sarc_out.entries[sarc_out.find_entry_index("Param/Params.byml").unwrap()].data)
                    .unwrap();
            let BymlValue::Hash(root) = &byml_out.root else {
                panic!("expected Hash root");
            };
            let BymlValue::Hash(racing) = &root["Racing"] else {
                panic!("expected Racing Hash");
            };
            let BymlValue::Hash(items) = &root["Items"] else {
                panic!("expected Items Hash");
            };
            // Preserved f32 type on MaxSpeed and Frequency!
            assert_eq!(racing["MaxSpeed"], BymlValue::Float(125.0));
            assert_eq!(racing["Mode"], BymlValue::String("PeanutsCup".to_string()));
            assert_eq!(racing["Enabled"], BymlValue::Bool(false));
            assert_eq!(racing["Laps"], BymlValue::Int(3));
            assert_eq!(items["Frequency"], BymlValue::Float(1.25));
            assert_eq!(items["PoolId"], BymlValue::UInt(42));
        }

        // Verify KeyConflict reporting when two recipes edit the same BYML dot-path.
        let standalone = build_synthetic_byml(Endian::Little, 4).serialize().unwrap();
        let r1 = parse_recipe_bytes(
            "r1.toml",
            b"format = \"mistel-content-patch/1\"\n\
              layer = \"kit_content\"\n\n\
              [[patch]]\n\
              id = \"kit-speed\"\n\
              kind = \"byml\"\n\
              target = \"Params.byml\"\n\
              expect_format = \"byml\"\n\n\
              [patch.entries]\n\
              \"Racing/MaxSpeed\" = 110.0\n",
        )
        .unwrap();
        let r2 = parse_recipe_bytes(
            "r2.toml",
            b"format = \"mistel-content-patch/1\"\n\
              layer = \"mod\"\n\n\
              [[patch]]\n\
              id = \"mod-speed\"\n\
              kind = \"byml\"\n\
              target = \"Params.byml\"\n\
              expect_format = \"byml\"\n\n\
              [patch.entries.Racing]\n\
              MaxSpeed = 140.0\n",
        )
        .unwrap();
        let conflict_run = merge_recipes(&standalone, &[r1, r2], &MergeOptions::default()).unwrap();
        assert_eq!(conflict_run.report.conflicts.len(), 1);
        assert_eq!(conflict_run.report.conflicts[0].key, "Racing/MaxSpeed");
        assert_eq!(conflict_run.report.conflicts[0].loser_recipe_id, "kit-speed");
        assert_eq!(conflict_run.report.conflicts[0].winner_recipe_id, "mod-speed");
        assert_eq!(conflict_run.report.conflicts[0].previous_value, "110");
        assert_eq!(conflict_run.report.conflicts[0].new_value, "140");
    }

    #[test]
    fn render_and_save_recipe_draft_roundtrips_msbt_and_byml_and_rejects_bad_inputs() {
        let (szs, _, _) = build_synthetic_szs(Endian::Little);
        let szs_sha = sha256_hex(&szs);

        let mut msbt_entries = BTreeMap::new();
        msbt_entries.insert("1042".to_string(), "Peanuts \"Online\"\nLine\\2".to_string());
        msbt_entries.insert("1043".to_string(), "Peanuts Lokal".to_string());

        let msbt_draft = RecipeDraft {
            id: "online-labels".to_string(),
            layer: "kit_content".to_string(),
            when: Some("feature:peanuts_online".to_string()),
            kind: "msbt".to_string(),
            target: "romfs:UI/Message/*/Common.szs!Common.msbt".to_string(),
            expect_sha256: Some(szs_sha.clone()),
            expect_format: Some("msbt".to_string()),
            locale: "de".to_string(),
            entries: msbt_entries,
        };
        let msbt_toml = render_content_recipe_toml(&msbt_draft).unwrap();
        assert!(!msbt_toml.contains('\r'));
        let parsed_msbt = parse_recipe_bytes("msbt_draft.toml", msbt_toml.as_bytes()).unwrap();
        let mut opts = MergeOptions::with_features(["peanuts_online"]);
        opts.locale = "de".to_string();
        let merged_msbt = merge_recipes(&szs, &[parsed_msbt], &opts).unwrap();
        assert!(merged_msbt.report.changed);
        assert_eq!(merged_msbt.report.applied_recipes.len(), 1);
        let listed_msbt =
            list_content_bytes("Common.szs", &merged_msbt.bytes, Some("Common.msbt"), Some("Common.szs")).unwrap();
        assert_eq!(listed_msbt.entries.get("1042").map(String::as_str), Some("Peanuts \"Online\"\nLine\\2"));
        assert_eq!(listed_msbt.entries.get("1043").map(String::as_str), Some("Peanuts Lokal"));

        // BYML draft round-trip preserves numeric/boolean coercion cleanly.
        let byml_raw = build_synthetic_byml(Endian::Little, 4).serialize().unwrap();
        let mut byml_entries = BTreeMap::new();
        byml_entries.insert("Racing/MaxSpeed".to_string(), "135.5".to_string());
        byml_entries.insert("Racing/Laps".to_string(), "5".to_string());
        byml_entries.insert("Racing/Enabled".to_string(), "false".to_string());
        byml_entries.insert("Racing/Mode".to_string(), "CustomCup".to_string());
        let byml_draft = RecipeDraft {
            id: "byml-tune".to_string(),
            layer: "mod".to_string(),
            when: None,
            kind: "byml".to_string(),
            target: "Params.byml".to_string(),
            expect_sha256: None,
            expect_format: None,
            locale: "en".to_string(),
            entries: byml_entries,
        };
        let byml_toml = render_content_recipe_toml(&byml_draft).unwrap();
        assert!(!byml_toml.contains('\r'));
        let parsed_byml = parse_recipe_bytes("byml_draft.toml", byml_toml.as_bytes()).unwrap();
        let merged_byml = merge_recipes(&byml_raw, &[parsed_byml], &MergeOptions::default()).unwrap();
        assert!(merged_byml.report.changed);
        let out_byml = BymlFile::parse(&merged_byml.bytes).unwrap();
        let out_entries = out_byml.list_entries();
        assert_eq!(out_entries.get("Racing/MaxSpeed").map(String::as_str), Some("135.5"));
        assert_eq!(out_entries.get("Racing/Laps").map(String::as_str), Some("5"));
        assert_eq!(out_entries.get("Racing/Enabled").map(String::as_str), Some("false"));
        assert_eq!(out_entries.get("Racing/Mode").map(String::as_str), Some("CustomCup"));

        // Invalid fields are rejected before any file is written.
        assert!(render_content_recipe_toml(&RecipeDraft { id: " ".into(), ..byml_draft.clone() }).is_err());
        assert!(render_content_recipe_toml(&RecipeDraft { target: "".into(), ..byml_draft.clone() }).is_err());
        assert!(render_content_recipe_toml(&RecipeDraft { layer: "bogus".into(), ..byml_draft.clone() }).is_err());
        assert!(render_content_recipe_toml(&RecipeDraft { kind: "exe".into(), ..byml_draft.clone() }).is_err());
        assert!(render_content_recipe_toml(&RecipeDraft { entries: BTreeMap::new(), ..byml_draft.clone() }).is_err());
        assert!(render_content_recipe_toml(&RecipeDraft {
            expect_sha256: Some("badhex".into()),
            ..byml_draft.clone()
        })
        .is_err());

        // Safe atomic saver refuses same-path overwrite and forbidden extensions, and writes cleanly otherwise.
        let dir = std::env::temp_dir().join(format!("mistel-recipe-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let source_path = dir.join("Params.byml");
        std::fs::write(&source_path, &byml_raw).unwrap();

        assert!(save_content_recipe(&source_path, &byml_draft, Some(&source_path)).is_err());
        assert!(save_content_recipe(&dir.join("prod.keys"), &byml_draft, Some(&source_path)).is_err());
        assert!(save_content_recipe(&dir.join("bad.nsp"), &byml_draft, Some(&source_path)).is_err());

        let out_recipe = dir.join("recipes/custom_byml.toml");
        let saved = save_content_recipe(&out_recipe, &byml_draft, Some(&source_path)).unwrap();
        assert!(saved.ok);
        assert_eq!(saved.patch_id, "byml-tune");
        assert_eq!(saved.entry_count, 4);
        assert_eq!(saved.toml, byml_toml);
        assert_eq!(std::fs::read(&out_recipe).unwrap(), byml_toml.as_bytes());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn dm_coop_mods_fingerprint_and_roundtrip_recipe_upsert_work() {
        assert_eq!(dm_coop_mods_fingerprint(&[], &[], None), "0000000000000000");

        let sha_a = "1111111111111111111111111111111111111111111111111111111111111111";
        let sha_b = "2222222222222222222222222222222222222222222222222222222222222222";
        let fp1 = dm_coop_mods_fingerprint(
            &[("UI/Common.msbt", sha_a), ("Audio/Bgm.bin", sha_b)],
            &[(0, "dlc.bin", sha_a)],
            Some("60fps"),
        );
        let fp2 = dm_coop_mods_fingerprint(
            &[("Audio/Bgm.bin", sha_b), ("UI/Common.msbt", sha_a)],
            &[(0, "dlc.bin", sha_a)],
            Some("60fps"),
        );
        assert_eq!(fp1, fp2);
        assert_eq!(fp1.len(), 16);

        // Verify FNV-1a 64-bit matches reference formula byte-for-byte for a single line.
        let line = format!("r\tUI/Common.msbt\t{sha_a}\n");
        let mut expected = 0xcbf2_9ce4_8422_2325u64;
        for b in line.as_bytes() {
            expected ^= u64::from(*b);
            expected = expected.wrapping_mul(0x0000_0100_0000_01b3u64);
        }
        assert_eq!(dm_coop_mods_fingerprint(&[("UI/Common.msbt", sha_a)], &[], None), format!("{expected:016x}"));

        // Upsert preserves header comments and untouched patches, and enforces romfs-only for layer = "mod".
        let dir = std::env::temp_dir().join(format!("mistel-recipe-upsert-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("mod_recipe.toml");
        std::fs::write(
            &path,
            "format = \"mistel-content-patch/1\"\n# Keep recipe comment\nlayer = \"mod\"\n\n[[patch]]\nid = \"first\"\nkind = \"json\"\ntarget = \"romfs:UI/First.json\"\nexpect_format = \"json\"\n\n[patch.entries]\na = \"1\"\n",
        )
        .unwrap();

        let bad_mod = RecipeDraft {
            id: "bad-code".into(),
            layer: "mod".into(),
            when: None,
            kind: "json".into(),
            target: "exefs:main".into(),
            expect_sha256: None,
            expect_format: Some("json".into()),
            locale: "en".into(),
            entries: BTreeMap::from([("x".into(), "y".into())]),
        };
        assert!(upsert_content_recipe_patch(&path, &bad_mod, None).is_err());

        let good_second = RecipeDraft {
            id: "second".into(),
            layer: "mod".into(),
            when: None,
            kind: "json".into(),
            target: "romfs:UI/Second.json".into(),
            expect_sha256: None,
            expect_format: Some("json".into()),
            locale: "en".into(),
            entries: BTreeMap::from([("b".into(), "2".into())]),
        };
        let saved = upsert_content_recipe_patch(&path, &good_second, None).unwrap();
        assert!(saved.ok);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# Keep recipe comment"));
        assert!(text.contains("id = \"first\""));
        assert!(text.contains("id = \"second\""));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn byml_scale_float_supports_wildcards_inner_filter_and_expect_guards() {
        let make_byml = |density: f32, skip_val: f32| -> Vec<u8> {
            let mut root = BTreeMap::new();
            root.insert("Density".to_string(), BymlValue::Float(density));
            root.insert("Other".to_string(), BymlValue::Float(skip_val));
            BymlFile::new_hash(Endian::Little, 3, root).unwrap().serialize().unwrap()
        };

        let mut sarc = SarcArchive::new(Endian::Little);
        sarc.add_entry("Param/GrassA.byml", make_byml(1.0, 2.0));
        sarc.add_entry("Param/GrassB.byml", make_byml(1.6, 2.0));
        sarc.add_entry("Param/Stone.byml", make_byml(1.0, 2.0));
        let szs = compress_yaz0(&sarc.serialize().unwrap(), 0x2000, 0).unwrap();

        let recipe = parse_recipe_bytes(
            "content/turf.toml",
            br#"format = "mistel-content-patch/1"

[[patch]]
id = "scale-grass"
kind = "byml"
target = "romfs:Pack/Terrain.pack.zs!Param/*.byml"
expect_format = "byml"

[[patch.scale_float]]
key = "Density"
factor = 0.5
min = 0.6
max = 1.0
expect_min = 0.8
expect_max = 2.0
inner_filter = "Param/Grass*.byml"
"#,
        )
        .unwrap();

        let merged = merge_recipes(&szs, &[recipe], &MergeOptions::default()).unwrap();
        assert!(merged.report.changed);
        let (dec, _) = decompress_yaz0(&merged.bytes).unwrap();
        let out_sarc = SarcArchive::parse(&dec).unwrap();

        let a = BymlFile::parse(&out_sarc.entries[out_sarc.find_entry_index("Param/GrassA.byml").unwrap()].data)
            .unwrap()
            .list_entries();
        let b = BymlFile::parse(&out_sarc.entries[out_sarc.find_entry_index("Param/GrassB.byml").unwrap()].data)
            .unwrap()
            .list_entries();
        let stone = BymlFile::parse(&out_sarc.entries[out_sarc.find_entry_index("Param/Stone.byml").unwrap()].data)
            .unwrap()
            .list_entries();

        // 1.0 * 0.5 = 0.5 -> clamped to min 0.6
        assert!((a["Density"].parse::<f32>().unwrap() - 0.6).abs() < 1e-5);
        // 1.6 * 0.5 = 0.8
        assert!((b["Density"].parse::<f32>().unwrap() - 0.8).abs() < 1e-5);
        // Stone excluded by inner_filter
        assert!((stone["Density"].parse::<f32>().unwrap() - 1.0).abs() < 1e-5);
        assert!((a["Other"].parse::<f32>().unwrap() - 2.0).abs() < 1e-5);

        // Expect guard mismatch leaves value untouched
        let mismatch_recipe = parse_recipe_bytes(
            "content/bad.toml",
            br#"format = "mistel-content-patch/1"

[[patch]]
id = "expect-fail"
kind = "byml"
target = "romfs:Pack/Terrain.pack.zs!Param/Stone.byml"
expect_format = "byml"

[[patch.scale_float]]
key = "Density"
factor = 0.25
expect = 9.0
"#,
        )
        .unwrap();
        let mm = merge_recipes(&szs, &[mismatch_recipe], &MergeOptions::default()).unwrap();
        assert!(!mm.report.changed);
        assert_eq!(mm.report.skipped_recipes.len(), 1);
        assert_eq!(mm.report.skipped_recipes[0].reason, "expect-mismatch");
    }
}
