//! Patch files of the Switch's code modules (section 15): IPS, IPS32 and IPSwitch text (`.pchtxt`), as
//! Atmosphère's `exefs_patches` and the emulators load them.

use crate::platforms::is_py_space;
use crate::schema::{py_split, py_strip};

/// What a patch file's offsets count before the module's image: the NSO file's header.
pub const NSO_HEADER: i128 = 0x100;

/// A file that is not a patch file of one of these formats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchFileError(pub String);

/// One patch of a file: the records it writes, in file order. Each record is (offset, bytes), the offset counted
/// from the start of the module's NSO file, its 0x100-byte header first and then the image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch {
    /// The comment that names it (pchtxt); empty for an IPS file.
    pub name: String,
    /// @enabled or @disabled (pchtxt); an IPS file is always applied.
    pub enabled: bool,
    pub records: Vec<(i128, Vec<u8>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchFile {
    /// ips, ips32 or pchtxt.
    pub format: String,
    pub patches: Vec<Patch>,
    /// The build ID the file names itself (@nsobid-), in upper-case hexadecimal.
    pub build_id: Option<String>,
    /// (line, text): forced comments (#) and lines that are no patch.
    pub notes: Vec<(usize, String)>,
    /// (line, text): the other comments, for credits.
    pub comments: Vec<(usize, String)>,
}

fn fail<T>(m: impl Into<String>) -> Result<T, PatchFileError> {
    Err(PatchFileError(m.into()))
}

/// The patch file in these bytes: IPS or IPS32 by their magic, else IPSwitch text.
pub fn read(data: &[u8]) -> Result<PatchFile, PatchFileError> {
    if data.starts_with(b"PATCH") || data.starts_with(b"IPS32") {
        return read_ips(data);
    }
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    match std::str::from_utf8(data) {
        Ok(text) => read_pchtxt(text),
        Err(_) => fail("neither an IPS file nor IPSwitch text in UTF-8"),
    }
}

/// An IPS or IPS32 file: `PATCH` or `IPS32`, then records up to `EOF` or `EEOF`. A record is an offset (3 or 4
/// bytes, big-endian), a size (2 bytes) and that many bytes; a size of 0 is a run: a count (2 bytes) and the byte it
/// repeats. Whatever follows the end marker is ignored.
pub fn read_ips(data: &[u8]) -> Result<PatchFile, PatchFileError> {
    let (fmt, width, end): (&str, usize, &[u8]) = if data.starts_with(b"IPS32") {
        ("ips32", 4, b"EEOF")
    } else if data.starts_with(b"PATCH") {
        ("ips", 3, b"EOF")
    } else {
        return fail("not an IPS file: it starts with neither PATCH nor IPS32");
    };
    let be = |b: &[u8]| b.iter().fold(0usize, |acc, &x| acc << 8 | x as usize);
    let mut records = Vec::new();
    let mut i = 5;
    loop {
        if data.get(i..i + end.len()) == Some(end) {
            return Ok(PatchFile {
                format: fmt.into(),
                patches: vec![Patch { name: String::new(), enabled: true, records }],
                build_id: None,
                notes: Vec::new(),
                comments: Vec::new(),
            });
        }
        if i + width + 2 > data.len() {
            return fail(format!("the file ends at 0x{:X} without {}", i, String::from_utf8_lossy(end)));
        }
        let offset = be(&data[i..i + width]);
        let size = be(&data[i + width..i + width + 2]);
        i += width + 2;
        if size == 0 {
            if i + 3 > data.len() {
                return fail(format!("a run at 0x{:X} is cut off", i));
            }
            let (count, value) = (be(&data[i..i + 2]), data[i + 2]);
            i += 3;
            if count != 0 {
                records.push((offset as i128, vec![value; count]));
            }
        } else {
            if i + size > data.len() {
                return fail(format!("a record at 0x{:X} claims {} bytes past the end of the file", i, size));
            }
            records.push((offset as i128, data[i..i + size].to_vec()));
            i += size;
        }
    }
}

/// The index of the double quote that closes the string opening at `start`, or None.
fn string_end(text: &[char], start: usize) -> Option<usize> {
    let mut k = start + 1;
    while k < text.len() {
        if text[k] == '\\' {
            k += 2;
        } else if text[k] == '"' {
            return Some(k);
        } else {
            k += 1;
        }
    }
    None
}

/// The line without a `//` comment that is not inside a string, and the comment (None without one).
fn uncomment(line: &str) -> (String, Option<String>) {
    let chars: Vec<char> = line.chars().collect();
    let mut k = 0;
    while k < chars.len() {
        if chars[k] == '"' {
            match string_end(&chars, k) {
                None => return (line.to_string(), None),
                Some(end) => k = end + 1,
            }
        } else if chars[k] == '/' && chars.get(k + 1) == Some(&'/') {
            let before: String = chars[..k].iter().collect();
            let after: String = chars[k + 2..].iter().collect();
            return (before, Some(py_strip(&after).to_string()));
        } else {
            k += 1;
        }
    }
    (line.to_string(), None)
}

fn unescape(text: &[char]) -> Vec<u8> {
    let mut out = String::new();
    let mut k = 0;
    while k < text.len() {
        let ch = text[k];
        let esc = if ch == '\\' { text.get(k + 1) } else { None };
        let mapped = esc.and_then(|e| match e {
            'n' => Some('\n'),
            't' => Some('\t'),
            'r' => Some('\r'),
            '0' => Some('\0'),
            '\\' => Some('\\'),
            '"' => Some('"'),
            '\'' => Some('\''),
            _ => None,
        });
        match mapped {
            Some(m) => {
                out.push(m);
                k += 2;
            }
            None => {
                out.push(ch);
                k += 1;
            }
        }
    }
    out.into_bytes()
}

fn is_hex(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The bytes of a patch line's value, or None: a string in double quotes, or hexadecimal digits in pairs, which
/// `@little-endian` reverses.
fn value(text: &str, little: bool) -> Option<Vec<u8>> {
    let text = py_strip(text);
    if text.starts_with('"') {
        let chars: Vec<char> = text.chars().collect();
        let end = string_end(&chars, 0)?;
        let rest: String = chars[end + 1..].iter().collect();
        return if end > 0 && py_strip(&rest).is_empty() { Some(unescape(&chars[1..end])) } else { None };
    }
    let digits: String = py_split(text).concat();
    if digits.is_empty() || digits.len() % 2 != 0 || !is_hex(&digits) {
        return None;
    }
    let mut raw: Vec<u8> =
        (0..digits.len()).step_by(2).map(|i| u8::from_str_radix(&digits[i..i + 2], 16).unwrap()).collect();
    if little {
        raw.reverse();
    }
    Some(raw)
}

/// Python's `int(text, 0)`: a whole number in decimal, or with 0x, 0o or 0b, underscores between digits.
pub fn py_int0(text: &str) -> Option<i128> {
    let t = py_strip(text);
    let (neg, body) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let lower = body.to_ascii_lowercase();
    let (base, digits) = if let Some(d) = lower.strip_prefix("0x") {
        (16, d.to_string())
    } else if let Some(d) = lower.strip_prefix("0o") {
        (8, d.to_string())
    } else if let Some(d) = lower.strip_prefix("0b") {
        (2, d.to_string())
    } else {
        if lower.len() > 1 && lower.starts_with('0') && lower.trim_start_matches(['0', '_']).is_empty() {
            // 0, 00 and 0_0 are zero; any other leading zero is not a number for base 0.
        } else if lower.starts_with('0') && lower.len() > 1 {
            return None;
        }
        (10, lower.clone())
    };
    let digits = digits.strip_prefix('_').filter(|_| base != 10).unwrap_or(&digits).to_string();
    if digits.is_empty() || digits.starts_with('_') || digits.ends_with('_') || digits.contains("__") {
        return None;
    }
    let clean: String = digits.chars().filter(|&c| c != '_').collect();
    let n = i128::from_str_radix(&clean, base).ok()?;
    Some(if neg { -n } else { n })
}

/// IPSwitch text: directives, comments, and patches that `@enabled` or `@disabled` start and the next of them or
/// `@stop` ends. The last comment before a patch names it. A patch line is an offset of 8 hexadecimal digits, a
/// space and a value; `@flag offset_shift` adds to every offset after it.
pub fn read_pchtxt(text: &str) -> Result<PatchFile, PatchFileError> {
    let mut patches: Vec<Patch> = Vec::new();
    let mut notes = Vec::new();
    let mut comments = Vec::new();
    let (mut build_id, mut shift, mut little, mut last) = (None, 0i128, false, String::new());
    let text = text.replace("\r\n", "\n");
    for (k, raw_line) in text.split('\n').enumerate() {
        let n = k + 1;
        let (line, comment) = uncomment(raw_line);
        let stripped = py_strip(&line);
        if let Some(c) = comment.filter(|c| !c.is_empty()) {
            comments.push((n, c.clone()));
            if stripped.is_empty() {
                last = c; // a comment on a line of its own names the next patch; one after code does not
            }
        }
        if stripped.is_empty() {
            continue;
        }
        let lower = stripped.to_lowercase();
        if lower.starts_with("@stop") {
            break;
        }
        if lower.starts_with("@nsobid-") {
            let bid = py_strip(stripped.get(8..).unwrap_or(""));
            if !is_hex(bid) || bid.len() > 64 {
                return fail(format!("line {}: @nsobid- needs a build ID in hexadecimal", n));
            }
            build_id = Some(trim_build_id(bid));
        } else if lower.starts_with("@flag") {
            let words = py_split(stripped);
            if words.len() >= 3 && words[1].to_lowercase() == "offset_shift" {
                shift = match py_int0(words[2]) {
                    Some(s) => s,
                    None => return fail(format!("line {}: offset_shift needs a number", n)),
                };
            }
        } else if lower.starts_with("@little-endian") {
            little = true;
        } else if lower.starts_with("@big-endian") {
            little = false;
        } else if lower.starts_with("@enabled") || lower.starts_with("@disabled") {
            patches.push(Patch { name: last.clone(), enabled: lower.starts_with("@enabled"), records: Vec::new() });
        } else if let Some(rest) = stripped.strip_prefix('#') {
            notes.push((n, py_strip(rest).to_string()));
        } else {
            let (first, rest) = match stripped.find(is_py_space) {
                Some(at) => (&stripped[..at], Some(stripped[at..].trim_start_matches(is_py_space))),
                None => (stripped, None),
            };
            let v = rest.filter(|r| !r.is_empty()).and_then(|r| value(r, little));
            match (patches.last_mut(), v) {
                (Some(cur), Some(v)) if first.len() == 8 && is_hex(first) => {
                    cur.records.push((i128::from_str_radix(first, 16).unwrap() + shift, v));
                }
                _ => notes.push((n, py_strip(raw_line).to_string())),
            }
        }
    }
    Ok(PatchFile { format: "pchtxt".into(), patches, build_id, notes, comments })
}

/// The build ID that a patch file's name gives, `<build ID>.ips`: an even number of hexadecimal digits, 16 to 64.
/// The zero bytes at its end are left out, down to 16 digits. None when the name is no build ID.
pub fn build_id_of(file_name: &str) -> Option<String> {
    let name = file_name.replace('\\', "/");
    let base = name.rsplit('/').next().unwrap_or("");
    let lower = base.to_ascii_lowercase();
    let stem = [".ips32", ".ips", ".pchtxt"]
        .iter()
        .find(|ext| lower.ends_with(*ext))
        .map_or(base, |ext| &base[..base.len() - ext.len()]);
    if !(16..=64).contains(&stem.len()) || stem.len() % 2 != 0 || !is_hex(stem) {
        return None;
    }
    Some(trim_build_id(stem))
}

/// A build ID in upper case, without the zero bytes at its end, down to 16 digits.
pub fn trim_build_id(text: &str) -> String {
    let mut t = text.to_uppercase();
    while t.len() > 16 && t.ends_with("00") {
        t.truncate(t.len() - 2);
    }
    t
}

fn hex(n: i128) -> String {
    if n < 0 {
        format!("-0x{:X}", -n)
    } else {
        format!("0x{:X}", n)
    }
}

fn bytes_text(n: i128) -> String {
    if n == 1 {
        "1 byte".into()
    } else {
        format!("{} bytes", n)
    }
}

/// The bytes a patch writes into a module's image of `size` bytes, as (offset, bytes) runs of consecutive bytes in
/// order of offset, and what it left out. A later record wins over an earlier one at the same byte; the part of a
/// record inside the NSO header or past the image is left out, as loaders do.
pub fn image_runs(patch: &Patch, size: usize) -> (Vec<(usize, Vec<u8>)>, Vec<String>) {
    let size = size as i128;
    let mut written = std::collections::BTreeMap::new();
    let mut dropped = Vec::new();
    for (offset, data) in &patch.records {
        let start = offset - NSO_HEADER;
        let len = data.len() as i128;
        for (k, &b) in data.iter().enumerate() {
            let at = start + k as i128;
            if 0 <= at && at < size {
                written.insert(at as usize, b);
            }
        }
        if start < 0 {
            dropped.push(format!("{}: {} in the NSO header", hex(*offset), bytes_text(len.min(-start))));
        }
        if start + len > size {
            dropped.push(format!(
                "{}: {} past the module",
                hex(*offset),
                bytes_text(len.min(start + len - start.max(size)))
            ));
        }
    }
    let mut runs: Vec<(usize, Vec<u8>)> = Vec::new();
    for (at, b) in written {
        match runs.last_mut() {
            Some((s, d)) if *s + d.len() == at => d.push(b),
            _ => runs.push((at, vec![b])),
        }
    }
    (runs, dropped)
}
