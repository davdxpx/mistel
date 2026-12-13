//! Strict UTF-8 LF-only TOML parsing and typed field extraction helpers shared across `pnk-*` crates.

use mncf::value::{Table, Value};

use crate::error::PnkError;

/// Parses UTF-8 LF-only TOML 1.0 text and verifies `format = expected_format` is its first key.
pub fn parse_strict_toml(bytes: &[u8], expected_format: &str, context: &str) -> Result<Table, PnkError> {
    let text = mncf::decode(bytes).map_err(|e| PnkError::new(e.code, format!("{}: {}", context, e.message)))?;
    let doc = mncf::parse_toml(&text).map_err(|e| PnkError::new(e.code, format!("{}: {}", context, e.message)))?;
    if doc.first_key() != Some("format") || doc.get("format").and_then(Value::as_str) != Some(expected_format) {
        return Err(PnkError::new(
            "format",
            format!("{}: `format = {:?}` must be the first key", context, expected_format),
        ));
    }
    Ok(doc)
}

/// Checks whether `s` consists of `min_len..=max_len` ASCII hexadecimal digits.
pub fn is_hex(s: &str, min_len: usize, max_len: usize, lower_only: bool) -> bool {
    (min_len..=max_len).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || (!lower_only && (b'A'..=b'F').contains(&b)))
}

pub fn req_str<'a>(t: &'a Table, key: &str, scope: &str) -> Result<&'a str, PnkError> {
    match t.get(key).and_then(Value::as_str) {
        Some(s) if !s.is_empty() => Ok(s),
        _ => Err(PnkError::new(
            format!("schema:{}.{}", scope, key),
            format!("{}.{} must be a non-empty string", scope, key),
        )),
    }
}

pub fn opt_str<'a>(t: &'a Table, key: &str, scope: &str) -> Result<Option<&'a str>, PnkError> {
    match t.get(key) {
        None => Ok(None),
        Some(Value::Str(s)) => Ok(Some(s.as_str())),
        Some(_) => {
            Err(PnkError::new(format!("schema:{}.{}", scope, key), format!("{}.{} must be a string", scope, key)))
        }
    }
}

pub fn req_table<'a>(t: &'a Table, key: &str, scope: &str) -> Result<&'a Table, PnkError> {
    match t.get(key).and_then(Value::as_table) {
        Some(sub) => Ok(sub),
        None => Err(PnkError::new(format!("schema:{}.{}", scope, key), format!("{}.{} must be a table", scope, key))),
    }
}

pub fn opt_table<'a>(t: &'a Table, key: &str, scope: &str) -> Result<Option<&'a Table>, PnkError> {
    match t.get(key) {
        None => Ok(None),
        Some(Value::Table(sub)) => Ok(Some(sub)),
        Some(_) => {
            Err(PnkError::new(format!("schema:{}.{}", scope, key), format!("{}.{} must be a table", scope, key)))
        }
    }
}

pub fn opt_bool(t: &Table, key: &str, default: bool, scope: &str) -> Result<bool, PnkError> {
    match t.get(key) {
        None => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => {
            Err(PnkError::new(format!("schema:{}.{}", scope, key), format!("{}.{} must be a boolean", scope, key)))
        }
    }
}

pub fn opt_pos_u32(t: &Table, key: &str, scope: &str) -> Result<Option<u32>, PnkError> {
    match t.get(key) {
        None => Ok(None),
        Some(v) => match v.as_int() {
            Some(n) if (1..=u32::MAX as i128).contains(&n) => Ok(Some(n as u32)),
            _ => Err(PnkError::new(
                format!("schema:{}.{}", scope, key),
                format!("{}.{} must be a positive 32-bit integer", scope, key),
            )),
        },
    }
}

pub fn req_pos_u32(t: &Table, key: &str, scope: &str) -> Result<u32, PnkError> {
    opt_pos_u32(t, key, scope)?.ok_or_else(|| {
        PnkError::new(
            format!("schema:{}.{}", scope, key),
            format!("{}.{} must be a positive 32-bit integer", scope, key),
        )
    })
}

pub fn opt_str_list(t: &Table, key: &str, scope: &str) -> Result<Vec<String>, PnkError> {
    match t.get(key) {
        None => Ok(Vec::new()),
        Some(v) => v.str_list().ok_or_else(|| {
            PnkError::new(format!("schema:{}.{}", scope, key), format!("{}.{} must be an array of strings", scope, key))
        }),
    }
}

pub fn opt_f64(t: &Table, key: &str, scope: &str) -> Result<Option<f64>, PnkError> {
    match t.get(key) {
        None => Ok(None),
        Some(v) => match v.num() {
            Some(n) if !n.is_bool() && n.as_f64().is_finite() => Ok(Some(n.as_f64())),
            _ => Err(PnkError::new(
                format!("schema:{}.{}", scope, key),
                format!("{}.{} must be a finite number", scope, key),
            )),
        },
    }
}

pub fn opt_nonneg_f64(t: &Table, key: &str, scope: &str) -> Result<Option<f64>, PnkError> {
    match opt_f64(t, key, scope)? {
        Some(v) if v < 0.0 => Err(PnkError::new(
            format!("schema:{}.{}", scope, key),
            format!("{}.{} must be a non-negative finite number", scope, key),
        )),
        other => Ok(other),
    }
}
