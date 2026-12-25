//! Declarative `readers/*.toml` container reader schema types and validator (`format = "pnk-reader/1"`).

#![deny(unsafe_code)]

use std::collections::HashSet;

use pnk_format::{is_forbidden_entry, Capabilities, PnkError, MAX_PATH_BYTES, MAX_TOML_BYTES, MAX_UNPACKED_BYTES};
use toml::{Table, Value};

fn decode_strict_utf8_lf<'a>(bytes: &'a [u8], context: &str) -> Result<&'a str, PnkError> {
    if bytes.len() > MAX_TOML_BYTES {
        return Err(PnkError::new("limit", format!("{context}: exceeds {} byte TOML limit", MAX_TOML_BYTES)));
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(PnkError::new("encoding", format!("{context}: UTF-8 BOM is forbidden")));
    }
    if bytes.contains(&b'\r') {
        return Err(PnkError::new("encoding", format!("{context}: CR (0x0D) line endings are forbidden")));
    }
    std::str::from_utf8(bytes).map_err(|e| PnkError::new("encoding", format!("{context}: invalid UTF-8: {e}")))
}

fn check_no_datetime_and_depth(val: &Value, depth: usize, context: &str) -> Result<(), PnkError> {
    if depth > 128 {
        return Err(PnkError::new("toml", format!("{context}: nesting exceeds 128 levels")));
    }
    match val {
        Value::Datetime(_) => Err(PnkError::new("toml", format!("{context}: TOML datetime literals are forbidden"))),
        Value::Array(arr) => {
            for item in arr {
                check_no_datetime_and_depth(item, depth + 1, context)?;
            }
            Ok(())
        }
        Value::Table(tbl) => {
            for v in tbl.values() {
                check_no_datetime_and_depth(v, depth + 1, context)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn first_top_level_key(text: &str) -> Option<&str> {
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') {
            return None;
        }
        let (key, _) = trimmed.split_once('=')?;
        return Some(key.trim().trim_matches('"').trim_matches('\''));
    }
    None
}

fn parse_strict_toml(bytes: &[u8], expected_format: &str, context: &str) -> Result<Table, PnkError> {
    let text = decode_strict_utf8_lf(bytes, context)?;
    if first_top_level_key(text) != Some("format") {
        return Err(PnkError::new(
            "format",
            format!("{context}: `format = {expected_format:?}` must be the first key"),
        ));
    }
    let root: Value = toml::from_str(text).map_err(|e| PnkError::new("toml", format!("{context}: {e}")))?;
    check_no_datetime_and_depth(&root, 0, context)?;
    let doc =
        root.as_table().cloned().ok_or_else(|| PnkError::new("toml", format!("{context}: root must be a table")))?;
    if doc.get("format").and_then(Value::as_str) != Some(expected_format) {
        return Err(PnkError::new("format", format!("{context}: expected format = {expected_format:?}")));
    }
    Ok(doc)
}

fn req_str<'a>(t: &'a Table, key: &str, scope: &str) -> Result<&'a str, PnkError> {
    match t.get(key).and_then(Value::as_str) {
        Some(s) if !s.is_empty() => Ok(s),
        _ => Err(PnkError::new(format!("schema:{scope}.{key}"), format!("{scope}.{key} must be a non-empty string"))),
    }
}

fn opt_str<'a>(t: &'a Table, key: &str, scope: &str) -> Result<Option<&'a str>, PnkError> {
    match t.get(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(PnkError::new(format!("schema:{scope}.{key}"), format!("{scope}.{key} must be a string"))),
    }
}

fn opt_str_list(t: &Table, key: &str, scope: &str) -> Result<Vec<String>, PnkError> {
    match t.get(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(arr)) => arr
            .iter()
            .map(|v| {
                v.as_str().map(str::to_string).ok_or_else(|| {
                    PnkError::new(format!("schema:{scope}.{key}"), format!("{scope}.{key} must be an array of strings"))
                })
            })
            .collect(),
        Some(_) => {
            Err(PnkError::new(format!("schema:{scope}.{key}"), format!("{scope}.{key} must be an array of strings")))
        }
    }
}

/// Expected `format` key for declarative reader specifications.
pub const READER_FORMAT: &str = "pnk-reader/1";
/// Maximum ID length for reader and rule identifiers.
pub const MAX_ID_LEN: usize = 64;
/// Maximum byte offset for header magic checks.
pub const MAX_MAGIC_OFFSET: u64 = 4096;
/// Maximum magic signature byte length.
pub const MAX_MAGIC_BYTES: usize = 64;
/// Maximum declared archive entries a custom reader may expose.
pub const MAX_READER_ENTRIES: u32 = 65_536;
/// Maximum byte budget for any single entry exposed by a custom reader.
pub const MAX_READER_ENTRY_BYTES: u64 = MAX_UNPACKED_BYTES as u64;
/// Maximum nested container depth allowed in a reader spec.
pub const MAX_READER_DEPTH: u32 = 16;

/// Byte order of container header fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReaderEndian {
    #[default]
    Little,
    Big,
}

impl ReaderEndian {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "little" => Self::Little,
            "big" => Self::Big,
            _ => return None,
        })
    }
}

/// Supported declarative container families.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReaderContainerKind {
    Sarc,
    Pak,
    Arc,
    Zip,
    RomfsPack,
    Custom,
}

impl ReaderContainerKind {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "sarc" => Self::Sarc,
            "pak" => Self::Pak,
            "arc" => Self::Arc,
            "zip" => Self::Zip,
            "romfs_pack" => Self::RomfsPack,
            "custom" => Self::Custom,
            _ => return None,
        })
    }
}

/// Supported per-entry decompression algorithms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReaderCompression {
    #[default]
    None,
    Yaz0,
    Zstd,
    Lz4,
    Zlib,
}

impl ReaderCompression {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "none" => Self::None,
            "yaz0" => Self::Yaz0,
            "zstd" => Self::Zstd,
            "lz4" => Self::Lz4,
            "zlib" => Self::Zlib,
            _ => return None,
        })
    }
}

/// One bounded entry matching rule inside a `ReaderSpec`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderRule {
    pub id: String,
    pub pattern: String,
    pub compression: ReaderCompression,
    pub expect_magic: Option<Vec<u8>>,
    pub max_bytes: Option<u64>,
}

/// Validated `readers/*.toml` specification (`pnk-reader/1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderSpec {
    pub id: String,
    pub name: Option<String>,
    pub container_kind: ReaderContainerKind,
    pub endian: ReaderEndian,
    pub magic: Option<Vec<u8>>,
    pub magic_offset: u64,
    pub max_entry_count: u32,
    pub max_entry_bytes: u64,
    pub max_nesting_depth: u32,
    pub extensions: Vec<String>,
    pub rules: Vec<ReaderRule>,
}

/// Validates a `pnk/1` identifier (`[a-z][a-z0-9-]*`, length `1..=64`).
pub fn is_valid_reader_id(id: &str) -> bool {
    if id.is_empty() || id.len() > MAX_ID_LEN {
        return false;
    }
    let mut bytes = id.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn parse_spaced_hex(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if b.is_empty() || (b.len() + 1) % 3 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity((b.len() + 1) / 3);
    for chunk in b.chunks(3) {
        if chunk.len() == 3 && chunk[2] != b' ' {
            return None;
        }
        let hi = (chunk[0] as char).to_digit(16)? as u8;
        let lo = (chunk[1] as char).to_digit(16)? as u8;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn parse_magic_bytes(raw: &str, scope: &str) -> Result<Vec<u8>, PnkError> {
    let bytes = if raw.contains(' ') {
        parse_spaced_hex(raw)
    } else if !raw.is_empty() && raw.len() % 2 == 0 && raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        let mut out = Vec::with_capacity(raw.len() / 2);
        for chunk in raw.as_bytes().chunks_exact(2) {
            let hi = (chunk[0] as char).to_digit(16).ok_or_else(|| PnkError::new(scope, "invalid hex digit"))? as u8;
            let lo = (chunk[1] as char).to_digit(16).ok_or_else(|| PnkError::new(scope, "invalid hex digit"))? as u8;
            out.push((hi << 4) | lo);
        }
        Some(out)
    } else {
        None
    };
    let Some(bytes) = bytes else {
        return Err(PnkError::new(scope, "magic must be a non-empty hex byte string"));
    };
    if bytes.is_empty() || bytes.len() > MAX_MAGIC_BYTES {
        return Err(PnkError::new(scope, format!("magic byte length must be 1..={}", MAX_MAGIC_BYTES)));
    }
    Ok(bytes)
}

fn req_bounded_u64(t: &Table, key: &str, min: u64, max: u64, scope: &str) -> Result<u64, PnkError> {
    let Some(val) = t.get(key).and_then(Value::as_integer) else {
        return Err(PnkError::new(
            format!("schema:{}.{}", scope, key),
            format!("{}.{} must be an integer", scope, key),
        ));
    };
    let Ok(n) = u64::try_from(val) else {
        return Err(PnkError::new(
            format!("schema:{}.{}", scope, key),
            format!("{}.{} must be in {}..={}", scope, key, min, max),
        ));
    };
    if !(min..=max).contains(&n) {
        return Err(PnkError::new(
            format!("schema:{}.{}", scope, key),
            format!("{}.{} must be in {}..={}", scope, key, min, max),
        ));
    }
    Ok(n)
}

fn opt_bounded_u64(t: &Table, key: &str, min: u64, max: u64, scope: &str) -> Result<Option<u64>, PnkError> {
    if t.get(key).is_none() {
        return Ok(None);
    }
    req_bounded_u64(t, key, min, max, scope).map(Some)
}

fn validate_extension(ext: &str) -> Result<(), PnkError> {
    if !ext.starts_with('.') || ext.len() < 2 || ext.len() > 16 {
        return Err(PnkError::new(
            "schema:reader.extensions",
            format!("extension {:?} must start with '.' and be 2..=16 characters", ext),
        ));
    }
    if !ext[1..].bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) {
        return Err(PnkError::new(
            "schema:reader.extensions",
            format!("extension {:?} must contain only lowercase ASCII letters and digits", ext),
        ));
    }
    if is_forbidden_entry(ext) {
        return Err(PnkError::new(
            "forbidden",
            format!("reader extension {:?} names a forbidden game or key format", ext),
        ));
    }
    Ok(())
}

fn is_valid_pattern_path(path: &str) -> bool {
    if path.is_empty() || path.len() > MAX_PATH_BYTES {
        return false;
    }
    path.split('/').all(|seg| {
        !seg.is_empty() && !seg.ends_with('.') && seg.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-*".contains(&b))
    })
}

fn validate_rule_pattern(pattern: &str, scope: &str) -> Result<(), PnkError> {
    if !is_valid_pattern_path(pattern) {
        return Err(PnkError::new(format!("schema:{}.pattern", scope), format!("unsafe rule pattern {:?}", pattern)));
    }
    if is_forbidden_entry(pattern) {
        return Err(PnkError::new("forbidden", format!("rule pattern {:?} names a forbidden file or key", pattern)));
    }
    Ok(())
}

/// Parses and validates a declarative `readers/*.toml` specification (`pnk-reader/1`).
pub fn parse_reader_spec(bytes: &[u8]) -> Result<ReaderSpec, PnkError> {
    let doc = parse_strict_toml(bytes, READER_FORMAT, "readers/*.toml")?;
    let id = req_str(&doc, "id", "reader")?;
    if !is_valid_reader_id(id) {
        return Err(PnkError::new(
            "schema:reader.id",
            format!("reader id {:?} must match [a-z][a-z0-9-]* (max {} chars)", id, MAX_ID_LEN),
        ));
    }
    let name = opt_str(&doc, "name", "reader")?.map(str::to_string);
    let kind_s = req_str(&doc, "container_kind", "reader")?;
    let container_kind = ReaderContainerKind::parse(kind_s)
        .ok_or_else(|| PnkError::new("schema:reader.container_kind", format!("unknown container_kind {:?}", kind_s)))?;
    let endian = match opt_str(&doc, "endian", "reader")? {
        None => ReaderEndian::Little,
        Some(s) => ReaderEndian::parse(s)
            .ok_or_else(|| PnkError::new("schema:reader.endian", format!("unknown endian {:?}", s)))?,
    };
    let magic = match opt_str(&doc, "magic", "reader")? {
        None => None,
        Some(s) => Some(parse_magic_bytes(s, "schema:reader.magic")?),
    };
    let magic_offset = opt_bounded_u64(&doc, "magic_offset", 0, MAX_MAGIC_OFFSET, "reader")?.unwrap_or(0);
    let max_entry_count = req_bounded_u64(&doc, "max_entry_count", 1, MAX_READER_ENTRIES as u64, "reader")? as u32;
    let max_entry_bytes = req_bounded_u64(&doc, "max_entry_bytes", 1, MAX_READER_ENTRY_BYTES, "reader")?;
    let max_nesting_depth =
        opt_bounded_u64(&doc, "max_nesting_depth", 1, MAX_READER_DEPTH as u64, "reader")?.unwrap_or(4) as u32;

    let extensions = opt_str_list(&doc, "extensions", "reader")?;
    for ext in &extensions {
        validate_extension(ext)?;
    }

    let mut rules = Vec::new();
    let mut seen_rule_ids = HashSet::new();
    if let Some(arr) = doc.get("rule") {
        let items = arr.as_array().ok_or_else(|| PnkError::new("schema:rule", "`rule` must be an array of tables"))?;
        for (idx, item) in items.iter().enumerate() {
            let scope = format!("rule[{}]", idx);
            let t = item.as_table().ok_or_else(|| PnkError::new("schema:rule", "entry must be a table"))?;
            let rule_id = req_str(t, "id", &scope)?;
            if !is_valid_reader_id(rule_id) {
                return Err(PnkError::new(
                    format!("schema:{}.id", scope),
                    format!("rule id {:?} must match [a-z][a-z0-9-]* (max {} chars)", rule_id, MAX_ID_LEN),
                ));
            }
            if !seen_rule_ids.insert(rule_id.to_string()) {
                return Err(PnkError::new(format!("schema:{}.id", scope), format!("duplicate rule id {:?}", rule_id)));
            }
            let pattern = req_str(t, "pattern", &scope)?;
            validate_rule_pattern(pattern, &scope)?;
            let compression = match opt_str(t, "compression", &scope)? {
                None => ReaderCompression::None,
                Some(s) => ReaderCompression::parse(s).ok_or_else(|| {
                    PnkError::new(format!("schema:{}.compression", scope), format!("unknown compression {:?}", s))
                })?,
            };
            let expect_magic = match opt_str(t, "expect_magic", &scope)? {
                None => None,
                Some(s) => Some(parse_magic_bytes(s, &format!("schema:{}.expect_magic", scope))?),
            };
            let max_bytes = opt_bounded_u64(t, "max_bytes", 1, max_entry_bytes, &scope)?;
            rules.push(ReaderRule {
                id: rule_id.to_string(),
                pattern: pattern.to_string(),
                compression,
                expect_magic,
                max_bytes,
            });
        }
    }

    Ok(ReaderSpec {
        id: id.to_string(),
        name,
        container_kind,
        endian,
        magic,
        magic_offset,
        max_entry_count,
        max_entry_bytes,
        max_nesting_depth,
        extensions,
        rules,
    })
}

/// Parses a `readers/*.toml` specification and enforces `capabilities.custom_readers`.
pub fn parse_reader_spec_with_capabilities(bytes: &[u8], caps: &Capabilities) -> Result<ReaderSpec, PnkError> {
    if !caps.custom_readers {
        return Err(PnkError::new(
            "capability",
            "readers/ specification present but capabilities.custom_readers is false",
        ));
    }
    parse_reader_spec(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_reader_spec_parses_cleanly() {
        let toml = br#"format = "pnk-reader/1"
id = "sarc-ui-reader"
name = "UI SARC Reader"
container_kind = "sarc"
endian = "little"
magic = "53 41 52 43"
magic_offset = 0
max_entry_count = 4096
max_entry_bytes = 16777216
max_nesting_depth = 3
extensions = [".szs", ".sarc"]

[[rule]]
id = "common-msbt"
pattern = "UI/Message/*.msbt"
compression = "yaz0"
expect_magic = "4D 73 67 53"
max_bytes = 1048576
"#;
        let spec = parse_reader_spec(toml).unwrap();
        assert_eq!(spec.id, "sarc-ui-reader");
        assert_eq!(spec.container_kind, ReaderContainerKind::Sarc);
        assert_eq!(spec.magic.as_deref(), Some(b"SARC".as_slice()));
        assert_eq!(spec.rules.len(), 1);
        assert_eq!(spec.rules[0].compression, ReaderCompression::Yaz0);
    }

    #[test]
    fn rejects_invalid_format_and_first_key_order() {
        let wrong_fmt = b"format = \"pnk/1\"\nid = \"ok\"\ncontainer_kind = \"sarc\"\nmax_entry_count = 10\nmax_entry_bytes = 1024\n";
        assert_eq!(parse_reader_spec(wrong_fmt).unwrap_err().code, "format");

        let reordered = b"id = \"ok\"\nformat = \"pnk-reader/1\"\ncontainer_kind = \"sarc\"\nmax_entry_count = 10\nmax_entry_bytes = 1024\n";
        assert_eq!(parse_reader_spec(reordered).unwrap_err().code, "format");
    }

    #[test]
    fn enforces_id_safety_and_uniqueness() {
        for bad_id in ["UpperCase", "1starts-digit", "bad/slash", "bad..dot", "bad_under", ""] {
            let doc = format!(
                "format = \"pnk-reader/1\"\nid = \"{}\"\ncontainer_kind = \"sarc\"\nmax_entry_count = 10\nmax_entry_bytes = 1024\n",
                bad_id
            );
            assert!(parse_reader_spec(doc.as_bytes()).is_err(), "expected rejection for id {:?}", bad_id);
        }

        let dup_rule = br#"format = "pnk-reader/1"
id = "dup-rules"
container_kind = "pak"
max_entry_count = 10
max_entry_bytes = 1024

[[rule]]
id = "same-id"
pattern = "UI/a.json"

[[rule]]
id = "same-id"
pattern = "UI/b.json"
"#;
        assert_eq!(parse_reader_spec(dup_rule).unwrap_err().code, "schema:rule[1].id");
    }

    #[test]
    fn enforces_bounds_and_path_zero_game_data_safety() {
        let too_many_entries = br#"format = "pnk-reader/1"
id = "bounds-check"
container_kind = "zip"
max_entry_count = 100000
max_entry_bytes = 1024
"#;
        assert_eq!(parse_reader_spec(too_many_entries).unwrap_err().code, "schema:reader.max_entry_count");

        let rule_exceeds_parent = br#"format = "pnk-reader/1"
id = "bounds-check"
container_kind = "zip"
max_entry_count = 10
max_entry_bytes = 1024

[[rule]]
id = "too-big"
pattern = "UI/test.json"
max_bytes = 2048
"#;
        assert_eq!(parse_reader_spec(rule_exceeds_parent).unwrap_err().code, "schema:rule[0].max_bytes");

        let traversal = br#"format = "pnk-reader/1"
id = "path-check"
container_kind = "zip"
max_entry_count = 10
max_entry_bytes = 1024

[[rule]]
id = "evil"
pattern = "../escape.json"
"#;
        assert_eq!(parse_reader_spec(traversal).unwrap_err().code, "schema:rule[0].pattern");

        let forbidden_ext = br#"format = "pnk-reader/1"
id = "ext-check"
container_kind = "custom"
max_entry_count = 10
max_entry_bytes = 1024
extensions = [".nsp"]
"#;
        assert_eq!(parse_reader_spec(forbidden_ext).unwrap_err().code, "forbidden");

        let valid = br#"format = "pnk-reader/1"
id = "ok-reader"
container_kind = "sarc"
max_entry_count = 10
max_entry_bytes = 1024
"#;
        assert_eq!(
            parse_reader_spec_with_capabilities(valid, &Capabilities::default()).unwrap_err().code,
            "capability"
        );
    }
}
