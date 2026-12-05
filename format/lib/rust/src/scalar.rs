//! Scalars of the format: ids, integers that may be written as strings, bytes strings, patterns and typed values.

use crate::value::{Num, Value};

pub const INT_TYPES: [&str; 8] = ["u8", "u16", "u32", "u64", "s8", "s16", "s32", "s64"];
pub const FLOAT_TYPES: [&str; 2] = ["f32", "f64"];
pub const NUMBER_TYPES: [&str; 10] = ["u8", "u16", "u32", "u64", "s8", "s16", "s32", "s64", "f32", "f64"];

pub fn is_int_type(t: &str) -> bool {
    INT_TYPES.contains(&t)
}
pub fn is_float_type(t: &str) -> bool {
    FLOAT_TYPES.contains(&t)
}
pub fn is_number_type(t: &str) -> bool {
    NUMBER_TYPES.contains(&t)
}
pub fn is_write_type(t: &str) -> bool {
    is_number_type(t) || t == "bytes"
}
pub fn is_value_type(t: &str) -> bool {
    is_number_type(t) || t == "bool"
}

fn lower_alnum_dash(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'
}

/// An id: lower-case ASCII letters, digits and `-`, starting with a letter.
pub fn is_id(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_ascii_lowercase()) && it.all(lower_alnum_dash)
}

/// An extension name with its version, such as `raw/1` or `x-mine/2`.
pub fn is_extension(s: &str) -> bool {
    let body = s.strip_prefix("x-").unwrap_or(s);
    let Some((name, version)) = body.split_once('/') else { return false };
    let mut it = name.chars();
    matches!(it.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && it.all(lower_alnum_dash)
        && !version.is_empty()
        && version.bytes().all(|b| b.is_ascii_digit())
}

/// The value id of a player value, `"$count"`, or None.
pub fn player_value(s: &str) -> Option<&str> {
    let name = s.strip_prefix('$')?;
    if is_id(name) {
        Some(name)
    } else {
        None
    }
}

fn hex_digit(b: u8) -> Option<u8> {
    (b as char).to_digit(16).map(|d| d as u8)
}

/// An integer of the file: a TOML integer, or a string such as "0xFFFFFFFF80000000". None if it is neither.
pub fn integer(v: &Value) -> Option<i128> {
    match v {
        Value::Int(i) => Some(*i),
        Value::Str(s) => {
            let digits = s.strip_prefix("0x")?;
            if digits.is_empty() || digits.len() > 16 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            Some(i128::from_str_radix(digits, 16).ok()?)
        }
        _ => None,
    }
}

/// A bytes string ("68 12 00 B9") as bytes, or None if it is not one.
pub fn parse_bytes(v: &Value) -> Option<Vec<u8>> {
    parse_bytes_str(v.as_str()?)
}

pub fn parse_bytes_str(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if b.is_empty() || (b.len() + 1) % 3 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity((b.len() + 1) / 3);
    for (i, chunk) in b.chunks(3).enumerate() {
        let _ = i;
        if chunk.len() == 3 && chunk[2] != b' ' {
            return None;
        }
        out.push(hex_digit(chunk[0])? << 4 | hex_digit(chunk[1])?);
    }
    Some(out)
}

/// A pattern as byte values and None for `??`, or None if it is not a valid pattern (section 6.3).
pub fn parse_pattern(v: &Value) -> Option<Vec<Option<u8>>> {
    let b = v.as_str()?.as_bytes();
    if b.is_empty() || (b.len() + 1) % 3 != 0 {
        return None;
    }
    let mut out = Vec::new();
    for chunk in b.chunks(3) {
        if chunk.len() == 3 && chunk[2] != b' ' {
            return None;
        }
        if chunk[0] == b'?' && chunk[1] == b'?' {
            out.push(None);
        } else {
            out.push(Some(hex_digit(chunk[0])? << 4 | hex_digit(chunk[1])?));
        }
    }
    if out.len() < 4 || out[0].is_none() || out[out.len() - 1].is_none() {
        return None;
    }
    Some(out)
}

/// Bytes in the file's notation: upper-case pairs separated by single spaces.
pub fn hex_bytes(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len() * 3);
    for (i, b) in data.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(&format!("{:02X}", b));
    }
    s
}

pub fn type_size(t: &str) -> Option<usize> {
    Some(match t {
        "u8" | "s8" | "bool" => 1,
        "u16" | "s16" => 2,
        "u32" | "s32" | "f32" => 4,
        "u64" | "s64" | "f64" => 8,
        _ => return None,
    })
}

fn int_info(t: &str) -> (usize, bool) {
    (type_size(t).expect("an integer type"), t.starts_with('s'))
}

pub fn int_range(t: &str) -> (i128, i128) {
    let (size, signed) = int_info(t);
    let bits = 8 * size as u32;
    if signed {
        (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
    } else {
        (0, (1i128 << bits) - 1)
    }
}

/// Whether the number v can be stored as type t.
pub fn fits(t: &str, v: Num) -> bool {
    if t == "bool" {
        return matches!(v, Num::Int(0 | 1) | Num::Bool(_));
    }
    if is_int_type(t) {
        let Num::Int(i) = v else { return false };
        let (lo, hi) = int_range(t);
        return lo <= i && i <= hi;
    }
    if is_float_type(t) {
        return match v {
            Num::Bool(_) => false,
            Num::Int(_) => true,
            // struct.pack('<f', v) refuses a finite value that is infinite as a float32.
            Num::Float(f) => !(t == "f32" && f.is_finite() && (f as f32).is_infinite()),
        };
    }
    false
}

/// The number the bytes hold as type t, in the platform's byte order.
pub fn decode(t: &str, raw: &[u8], little: bool) -> Num {
    let mut b = raw.to_vec();
    if !little {
        b.reverse();
    }
    match t {
        "f32" => Num::Float(f32::from_le_bytes(b[..4].try_into().expect("4 bytes")) as f64),
        "f64" => Num::Float(f64::from_le_bytes(b[..8].try_into().expect("8 bytes"))),
        _ => {
            let (size, signed) = int_info(t);
            let mut v: u128 = 0;
            for (i, &x) in b[..size].iter().enumerate() {
                v |= (x as u128) << (8 * i);
            }
            let bits = 8 * size;
            if signed && v >> (bits - 1) & 1 == 1 {
                Num::Int(v as i128 - (1i128 << bits))
            } else {
                Num::Int(v as i128)
            }
        }
    }
}

/// The bytes of the number v as type t, in the platform's byte order. The number must fit.
pub fn encode(t: &str, v: Num, little: bool) -> Vec<u8> {
    let mut out = match t {
        "bool" => return vec![u8::from(v.as_f64() != 0.0)],
        "f32" => (v.as_f64() as f32).to_le_bytes().to_vec(),
        "f64" => v.as_f64().to_le_bytes().to_vec(),
        _ => {
            let size = type_size(t).expect("a type");
            let i = v.int().unwrap_or(v.as_f64() as i128);
            (i as u128).to_le_bytes()[..size].to_vec()
        }
    };
    if !little {
        out.reverse();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalars() {
        assert!(is_id("speed-x4") && !is_id("4x") && !is_id("Speed"));
        assert!(is_extension("raw/1") && is_extension("x-mine/22") && !is_extension("raw/") && !is_extension("-a/1"));
        assert_eq!(parse_bytes_str("68 12 00 b9"), Some(vec![0x68, 0x12, 0, 0xB9]));
        assert_eq!(parse_bytes_str("68  12"), None);
        assert_eq!(integer(&Value::Str("0xFFFFFFFF80000000".into())), Some(0xFFFF_FFFF_8000_0000));
        assert_eq!(decode("s16", &[0xFF, 0xFF], true).int(), Some(-1));
        assert_eq!(encode("u16", Num::Int(0x1234), false), vec![0x12, 0x34]);
        assert!(!fits("f32", Num::Float(1e39)) && fits("f32", Num::Float(f64::INFINITY)));
    }
}
