//! ZIP archives in memory, read through their central directory as Python's zipfile module reads them.
//!
//! The end record is searched for in the last 64 KiB, data before the archive is allowed, and names are UTF-8 where
//! the entry says so and code page 437 otherwise. Stored and deflated entries that are not encrypted can be read;
//! their CRC-32 is checked when the read reaches the entry's end. Every offset and size from the archive is checked
//! against the bytes there are before it is used.

const END_SIZE: usize = 22;
const END64_SIZE: u64 = 56;
const LOCATOR_SIZE: u64 = 20;
const CENTRAL_SIZE: usize = 46;
const LOCAL_SIZE: u64 = 30;
const MAX_COMMENT: usize = 0xFFFF;
const MAX_EXTRACT_VERSION: u8 = 63;

/// Code page 437 from 0x80 to 0xFF; the bytes below are ASCII.
const CP437_HIGH: [u16; 128] = [
    0x00C7, 0x00FC, 0x00E9, 0x00E2, 0x00E4, 0x00E0, 0x00E5, 0x00E7, 0x00EA, 0x00EB, 0x00E8, 0x00EF, 0x00EE, 0x00EC,
    0x00C4, 0x00C5, 0x00C9, 0x00E6, 0x00C6, 0x00F4, 0x00F6, 0x00F2, 0x00FB, 0x00F9, 0x00FF, 0x00D6, 0x00DC, 0x00A2,
    0x00A3, 0x00A5, 0x20A7, 0x0192, 0x00E1, 0x00ED, 0x00F3, 0x00FA, 0x00F1, 0x00D1, 0x00AA, 0x00BA, 0x00BF, 0x2310,
    0x00AC, 0x00BD, 0x00BC, 0x00A1, 0x00AB, 0x00BB, 0x2591, 0x2592, 0x2593, 0x2502, 0x2524, 0x2561, 0x2562, 0x2556,
    0x2555, 0x2563, 0x2551, 0x2557, 0x255D, 0x255C, 0x255B, 0x2510, 0x2514, 0x2534, 0x252C, 0x251C, 0x2500, 0x253C,
    0x255E, 0x255F, 0x255A, 0x2554, 0x2569, 0x2566, 0x2560, 0x2550, 0x256C, 0x2567, 0x2568, 0x2564, 0x2565, 0x2559,
    0x2558, 0x2552, 0x2553, 0x256B, 0x256A, 0x2518, 0x250C, 0x2588, 0x2584, 0x258C, 0x2590, 0x2580, 0x03B1, 0x00DF,
    0x0393, 0x03C0, 0x03A3, 0x03C3, 0x00B5, 0x03C4, 0x03A6, 0x0398, 0x03A9, 0x03B4, 0x221E, 0x03C6, 0x03B5, 0x2229,
    0x2261, 0x00B1, 0x2265, 0x2264, 0x2320, 0x2321, 0x00F7, 0x2248, 0x00B0, 0x2219, 0x00B7, 0x221A, 0x207F, 0x00B2,
    0x25A0, 0x00A0,
];

/// Why an archive or an entry cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipError(pub String);

type R<T> = Result<T, ZipError>;

fn fail<T>(message: &str) -> R<T> {
    Err(ZipError(message.to_string()))
}

fn u16_at(b: &[u8], at: usize) -> u64 {
    b[at] as u64 | (b[at + 1] as u64) << 8
}
fn u32_at(b: &[u8], at: usize) -> u64 {
    u16_at(b, at) | u16_at(b, at + 2) << 16
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u32_at(b, at) | u32_at(b, at + 4) << 32
}
fn sig(b: &[u8], at: usize, third: u8, fourth: u8) -> bool {
    b.len() >= at + 4 && b[at] == b'P' && b[at + 1] == b'K' && b[at + 2] == third && b[at + 3] == fourth
}

/// CRC-32 (ISO-HDLC), as ZIP files hold it.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// The name of an entry as text: UTF-8 where the flag says so, else code page 437. None where the flag says UTF-8
/// and it is not.
fn entry_name(raw: &[u8], flags: u64) -> Option<String> {
    if flags & 0x800 != 0 {
        return std::str::from_utf8(raw).ok().map(str::to_string);
    }
    Some(
        raw.iter()
            .map(|&b| {
                if b < 0x80 {
                    b as char
                } else {
                    char::from_u32(CP437_HIGH[(b - 0x80) as usize] as u32).unwrap_or('?')
                }
            })
            .collect(),
    )
}

/// One entry of the central directory.
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    raw_name: Vec<u8>,
    pub flags: u64,
    pub method: u64,
    crc: u64,
    pub compressed_size: u64,
    /// The size the directory claims.
    pub size: u64,
    header_offset: u64,
    end_offset: u64,
}

impl Entry {
    /// Stored or deflated, and not encrypted.
    pub fn readable(&self) -> bool {
        (self.method == 0 || self.method == 8) && self.flags & 1 == 0
    }

    /// Where the entry's local header is. Two entries with the same one read the same data, which `read` allows
    /// as Python's zipfile does; a caller with no use for that can refuse such archives.
    pub fn header_offset(&self) -> u64 {
        self.header_offset
    }
}

pub struct Archive<'a> {
    data: &'a [u8],
    pub entries: Vec<Entry>,
}

/// The end record: the central directory's size and offset, the record's position, and whether ZIP64.
fn end_record(data: &[u8]) -> R<(u64, u64, u64, bool)> {
    let size = data.len();
    let mut start = None;
    if size >= END_SIZE && sig(data, size - END_SIZE, 5, 6) && data[size - 2] == 0 && data[size - 1] == 0 {
        start = Some(size - END_SIZE);
    } else if size >= 4 {
        let from = size.saturating_sub(MAX_COMMENT + END_SIZE);
        start = (from..=size - 4).rev().find(|&i| sig(data, i, 5, 6));
        if start.is_some_and(|s| size - s < END_SIZE) {
            start = None;
        }
    }
    let Some(start) = start else { return fail("not a ZIP file") };
    let mut size_cd = u32_at(data, start + 12);
    let mut offset_cd = u32_at(data, start + 16);
    let mut zip64 = false;
    let s = start as u64;
    if s >= LOCATOR_SIZE && sig(data, start - LOCATOR_SIZE as usize, 6, 7) {
        let loc = start - LOCATOR_SIZE as usize;
        if u32_at(data, loc + 4) != 0 || u32_at(data, loc + 16) > 1 {
            return fail("ZIP files that span several disks are not read");
        }
        if s >= LOCATOR_SIZE + END64_SIZE && sig(data, (s - LOCATOR_SIZE - END64_SIZE) as usize, 6, 6) {
            let end = (s - LOCATOR_SIZE - END64_SIZE) as usize;
            size_cd = u64_at(data, end + 40);
            offset_cd = u64_at(data, end + 48);
            zip64 = true;
        }
    }
    Ok((size_cd, offset_cd, s, zip64))
}

fn decode_extra(e: &mut Entry, extra: &[u8], name_crc: u32) -> R<()> {
    let n = extra.len();
    let mut at = 0;
    while n - at >= 4 {
        let typ = u16_at(extra, at);
        let len = u16_at(extra, at + 2) as usize;
        if len + 4 > n - at {
            return fail("a corrupt extra field");
        }
        let field = &extra[at + 4..at + 4 + len];
        if typ == 0x0001 {
            let mut f = 0;
            for slot in [&mut e.size, &mut e.compressed_size, &mut e.header_offset] {
                if *slot == 0xFFFF_FFFF {
                    if len - f < 8 {
                        return fail("a corrupt ZIP64 extra field");
                    }
                    *slot = u64_at(field, f);
                    f += 8;
                }
            }
        } else if typ == 0x7075 {
            if len < 5 {
                return fail("a corrupt unicode path extra field");
            }
            if field[0] == 1 && u32_at(field, 1) == name_crc as u64 && std::str::from_utf8(&field[5..]).is_err() {
                return fail("a unicode path extra field that is not UTF-8");
            }
        }
        at += 4 + len;
    }
    Ok(())
}

impl<'a> Archive<'a> {
    pub fn open(data: &'a [u8]) -> R<Archive<'a>> {
        let size = data.len() as u64;
        let (size_cd, offset_cd, location, zip64) = end_record(data)?;
        if location < size_cd || location - size_cd < offset_cd {
            return fail("a bad offset for the central directory");
        }
        let mut concat = location - size_cd - offset_cd;
        if zip64 {
            if concat < END64_SIZE + LOCATOR_SIZE {
                return fail("a bad offset for the central directory");
            }
            concat -= END64_SIZE + LOCATOR_SIZE;
        }
        let start_dir = offset_cd + concat;
        let cd: &[u8] = if start_dir < size { &data[start_dir as usize..] } else { &[] };
        let cd = &cd[..cd.len().min(usize::try_from(size_cd).unwrap_or(usize::MAX))];
        let mut entries = Vec::new();
        let mut pos = 0usize;
        let mut total = 0u64;
        while total < size_cd {
            if cd.len() - pos < CENTRAL_SIZE {
                return fail("a truncated central directory");
            }
            let rec = &cd[pos..];
            if !sig(rec, 0, 1, 2) {
                return fail("a bad magic number in the central directory");
            }
            let extract = rec[6];
            let flags = u16_at(rec, 8);
            let name_len = u16_at(rec, 28) as usize;
            let extra_len = u16_at(rec, 30) as usize;
            let comment_len = u16_at(rec, 32) as usize;
            let mut e = Entry {
                name: String::new(),
                raw_name: Vec::new(),
                flags,
                method: u16_at(rec, 10),
                crc: u32_at(rec, 16),
                compressed_size: u32_at(rec, 20),
                size: u32_at(rec, 24),
                header_offset: u32_at(rec, 42),
                end_offset: 0,
            };
            pos += CENTRAL_SIZE;
            let take = name_len.min(cd.len() - pos);
            e.raw_name = cd[pos..pos + take].to_vec();
            e.name = match entry_name(&e.raw_name, flags) {
                Some(n) => n,
                None => return fail("an entry name is not UTF-8"),
            };
            pos += take;
            let extra_take = extra_len.min(cd.len() - pos);
            let extra = &cd[pos..pos + extra_take];
            pos += extra_take;
            pos += comment_len.min(cd.len() - pos);
            if extract > MAX_EXTRACT_VERSION {
                return fail("a ZIP version that is not read");
            }
            let name_crc = crc32(&e.raw_name);
            decode_extra(&mut e, extra, name_crc)?;
            e.header_offset = e.header_offset.wrapping_add(concat);
            entries.push(e);
            total += (CENTRAL_SIZE + name_len + extra_len + comment_len) as u64;
        }
        let mut order: Vec<usize> = (0..entries.len()).collect();
        order.sort_by_key(|&i| entries[i].header_offset);
        let mut end_offset = start_dir;
        for &i in order.iter().rev() {
            entries[i].end_offset = end_offset;
            end_offset = entries[i].header_offset;
        }
        Ok(Archive { data, entries })
    }

    /// The bytes of an entry, at most `limit` of them. The CRC-32 is checked where the read reaches the end the
    /// directory claims.
    pub fn read(&self, e: &Entry, limit: usize) -> R<Vec<u8>> {
        read_entry(self.data, e, limit)
    }
}

/// The bytes of an entry of the archive in `data`, at most `limit` of them, as [`Archive::read`] gives them: for a
/// caller that keeps the entries of an archive it opened once and reads them later without parsing its directory
/// again.
pub fn read_entry(data: &[u8], e: &Entry, limit: usize) -> R<Vec<u8>> {
    let size = data.len() as u64;
    if !e.readable() {
        return fail("an entry that is neither stored nor deflated, or is encrypted");
    }
    let h = e.header_offset;
    if size < LOCAL_SIZE || h > size - LOCAL_SIZE {
        return fail("a truncated file header");
    }
    let hu = h as usize;
    if !sig(data, hu, 3, 4) {
        return fail("a bad magic number for a file header");
    }
    let local_flags = u16_at(data, hu + 6);
    let name_len = u16_at(data, hu + 26);
    let extra_len = u16_at(data, hu + 28);
    if e.flags & 0x20 != 0 {
        return fail("compressed patched data (flag bit 5)");
    }
    if e.flags & 0x40 != 0 {
        return fail("strong encryption (flag bit 6)");
    }
    let name_at = h + LOCAL_SIZE;
    let take = if name_at >= size { 0 } else { (size - name_at).min(name_len) };
    let local = &data[name_at.min(size) as usize..(name_at + take).min(size) as usize];
    if entry_name(local, local_flags).as_deref() != Some(e.name.as_str()) {
        return fail("the file names in the directory and the file header differ");
    }
    let start = name_at + take + extra_len;
    // Sizes of 2^63 and more come only from a ZIP64 field; they are as good as endless.
    let huge = e.compressed_size >> 63 != 0;
    if (huge || start + e.compressed_size > e.end_offset) && e.end_offset != e.header_offset {
        return fail("overlapped entries (possibly a ZIP bomb)");
    }
    if huge || start > size || e.compressed_size > size - start {
        return fail("the entry's data is cut off");
    }
    let claimed = if e.size >> 63 != 0 { u64::MAX } else { e.size };
    let cap = claimed.min(limit as u64);
    let raw = &data[start as usize..(start + e.compressed_size) as usize];
    let out = if e.method == 0 {
        raw[..(e.compressed_size.min(cap)) as usize].to_vec()
    } else {
        use miniz_oxide::inflate::{decompress_to_vec_with_limit, TINFLStatus};
        match decompress_to_vec_with_limit(raw, cap as usize) {
            Ok(v) => v,
            Err(err) => match err.status {
                TINFLStatus::HasMoreOutput | TINFLStatus::FailedCannotMakeProgress | TINFLStatus::NeedsMoreInput => {
                    err.output
                }
                _ => return fail("the entry's deflate data is broken"),
            },
        }
    };
    if cap == claimed && crc32(&out) as u64 != e.crc {
        return fail("a bad CRC-32");
    }
    Ok(out)
}

/// A ZIP file of stored entries, for tests and the conformance runner.
pub fn write_stored(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let mut local = Vec::new();
        local.extend_from_slice(b"PK\x03\x04");
        local.extend_from_slice(&20u16.to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes());
        local.extend_from_slice(&[0, 0, 0x21, 0]);
        local.extend_from_slice(&crc.to_le_bytes());
        local.extend_from_slice(&(data.len() as u32).to_le_bytes());
        local.extend_from_slice(&(data.len() as u32).to_le_bytes());
        local.extend_from_slice(&(name.len() as u16).to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&local);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0]);
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_it_writes() {
        let z = write_stored(&[("pack.toml", b"format = 1\n"), ("a/b.mncf", b"x")]);
        let a = Archive::open(&z).unwrap();
        assert_eq!(a.entries.len(), 2);
        assert_eq!(a.read(&a.entries[1], 100).unwrap(), b"x");
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert!(Archive::open(b"not a zip").is_err());
    }
}
