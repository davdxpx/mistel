// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx

//! Strict UTF-8 LF-only TOML helpers for `pnk-content`.

use pnk_format::{PnkError, MAX_TOML_BYTES};
use toml::Value;

pub(crate) type TomlTable = toml::map::Map<String, Value>;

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

pub(crate) fn parse_strict_toml(bytes: &[u8], expected_format: &str, context: &str) -> Result<TomlTable, PnkError> {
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

pub(crate) fn is_hex(s: &str, min_len: usize, max_len: usize, lower_only: bool) -> bool {
    (min_len..=max_len).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || (!lower_only && (b'A'..=b'F').contains(&b)))
}

pub(crate) fn req_str<'a>(t: &'a TomlTable, key: &str, scope: &str) -> Result<&'a str, PnkError> {
    match t.get(key).and_then(Value::as_str) {
        Some(s) if !s.is_empty() => Ok(s),
        _ => Err(PnkError::new(format!("schema:{scope}.{key}"), format!("{scope}.{key} must be a non-empty string"))),
    }
}

pub(crate) fn opt_str<'a>(t: &'a TomlTable, key: &str, scope: &str) -> Result<Option<&'a str>, PnkError> {
    match t.get(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(PnkError::new(format!("schema:{scope}.{key}"), format!("{scope}.{key} must be a string"))),
    }
}

pub(crate) fn req_table<'a>(t: &'a TomlTable, key: &str, scope: &str) -> Result<&'a TomlTable, PnkError> {
    match t.get(key).and_then(Value::as_table) {
        Some(sub) => Ok(sub),
        None => Err(PnkError::new(format!("schema:{scope}.{key}"), format!("{scope}.{key} must be a table"))),
    }
}

pub(crate) fn opt_table<'a>(t: &'a TomlTable, key: &str, scope: &str) -> Result<Option<&'a TomlTable>, PnkError> {
    match t.get(key) {
        None => Ok(None),
        Some(Value::Table(sub)) => Ok(Some(sub)),
        Some(_) => Err(PnkError::new(format!("schema:{scope}.{key}"), format!("{scope}.{key} must be a table"))),
    }
}

pub(crate) fn opt_bool(t: &TomlTable, key: &str, default: bool, scope: &str) -> Result<bool, PnkError> {
    match t.get(key) {
        None => Ok(default),
        Some(Value::Boolean(b)) => Ok(*b),
        Some(_) => Err(PnkError::new(format!("schema:{scope}.{key}"), format!("{scope}.{key} must be a boolean"))),
    }
}

pub(crate) fn opt_str_list(t: &TomlTable, key: &str, scope: &str) -> Result<Vec<String>, PnkError> {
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

pub(crate) fn opt_f64(t: &TomlTable, key: &str, scope: &str) -> Result<Option<f64>, PnkError> {
    match t.get(key) {
        None => Ok(None),
        Some(Value::Float(f)) if f.is_finite() => Ok(Some(*f)),
        Some(Value::Integer(i)) => Ok(Some(*i as f64)),
        Some(_) => {
            Err(PnkError::new(format!("schema:{scope}.{key}"), format!("{scope}.{key} must be a finite number")))
        }
    }
}
