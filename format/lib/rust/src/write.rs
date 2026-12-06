//! Writes `.mncf` text: any document as `load` reads it (a table of TOML values), in one fixed layout.
//!
//! The layout follows the spec's examples: the file's own keys, its `[update]` and change entries, then `[game]`,
//! the builds, the choice lists, every cheat with its values and operations as indented sub-tables, the presets and
//! the translations. Keys come in the order the spec lists them and keys it does not define after them, in their
//! own order. Locations, offsets, addresses and path steps are written in hexadecimal, other whole numbers in
//! decimal up to 0xFFFF and in hexadecimal above. Writing a file that was read gives the same file again, without
//! its signature lines.

use crate::model::MncfFile;
use crate::value::{float_repr, Table, Value};

const TOP: [&str; 10] =
    ["format", "name", "id", "authors", "about", "file_version", "language", "origin", "extensions", "signers"];
const TABLES: [&str; 8] = ["update", "changes", "game", "builds", "choices", "cheat", "preset", "i18n"];
const UPDATE: [&str; 1] = ["url"];
const CHANGES: [&str; 7] = ["version", "date", "text", "added", "fixed", "removed", "renamed"];
const GAME: [&str; 3] = ["platform", "id", "name"];
const BUILD: [&str; 2] = ["version", "modules"];
const CHEAT: [&str; 18] = [
    "id", "name", "about", "group", "tags", "default", "master", "run", "duration", "hold", "toggle", "press",
    "requires", "excludes", "radio", "match", "trigger", "interval",
];
const VALUE: [&str; 9] = ["type", "min", "max", "step", "default", "unit", "display", "choices", "flags"];
const PRESET: [&str; 4] = ["id", "name", "cheats", "values"];
const LOC: &[&str] = &["module", "region", "address", "find", "offset", "offsets", "section", "path"];
const HEX_KEYS: [&str; 4] = ["offset", "address", "path", "offsets"];
const MULTILINE: [&str; 2] = ["code", "about"];
const INDENT: &str = "  ";

fn op_order(kind: &str) -> &'static [&'static str] {
    match kind {
        "patch" => &["at", "expect", "bytes", "encode", "asm"],
        "write" => &["at", "type", "value", "expect"],
        "override" => &["function", "action", "value", "expect"],
        "read" => &["at", "type", "label"],
        "when" => &["at", "type", "op", "value"],
        "raw" => &["syntax", "build", "code"],
        _ => &[],
    }
}

/// The order of the keys of an inline table under this key, or None where the key has no inline table.
fn inline_order(k: &str) -> Option<&'static [&'static str]> {
    Some(match k {
        "at" | "function" => LOC,
        "value" => &["at", "type"],
        "encode" => &["insn", "width", "rd", "value"],
        "asm" => &["expect", "bytes"],
        "origin" => &["format", "name", "site"],
        "extensions" => &["required", "optional"],
        "modules" | "renamed" => &[],
        _ => return None,
    })
}

fn is_inline(k: &str) -> bool {
    inline_order(k).is_some()
}

pub fn key(k: &str) -> String {
    if !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        k.to_string()
    } else {
        string(k)
    }
}

pub fn string(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7F => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn multiline(s: &str) -> String {
    let body = s.replace('\\', "\\\\").replace("\"\"\"", "\"\"\\\"");
    if body.chars().any(|c| ((c as u32) < 0x20 && c != '\n' && c != '\t') || c as u32 == 0x7F) {
        return string(s);
    }
    if s.ends_with('\n') {
        format!("\"\"\"\n{}\"\"\"", body)
    } else {
        format!("\"\"\"\n{}\\\n\"\"\"", body)
    }
}

fn integer(n: i128, hexa: bool) -> String {
    if n > i64::MAX as i128 {
        return format!("\"0x{:X}\"", n);
    }
    if n < 0 || (!hexa && n <= 0xFFFF) {
        return n.to_string();
    }
    format!("0x{:X}", n)
}

fn number(v: f64) -> String {
    if v.is_nan() {
        return "nan".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let text = float_repr(v);
    if text.contains(['.', 'e', 'n']) {
        text
    } else {
        text + ".0"
    }
}

fn ordered<'a>(table: &'a Table, order: &[&str]) -> Vec<&'a str> {
    let mut out: Vec<&str> = order.iter().filter_map(|k| table.keys().find(|x| x == k)).collect();
    out.extend(table.keys().filter(|k| !order.contains(k)));
    out
}

/// A value: inline tables and arrays included.
fn scalar(v: &Value, k: Option<&str>, hexa: bool) -> String {
    let in_hex = k.is_some_and(|k| HEX_KEYS.contains(&k));
    match v {
        Value::Bool(b) => (if *b { "true" } else { "false" }).into(),
        Value::Int(n) => integer(*n, hexa || in_hex),
        Value::Float(f) => number(*f),
        Value::Str(s) | Value::Datetime(s) => string(s),
        Value::Array(a) => {
            format!("[{}]", a.iter().map(|x| scalar(x, k, hexa || in_hex)).collect::<Vec<_>>().join(", "))
        }
        Value::Table(t) => {
            let order = k.and_then(inline_order).unwrap_or(&[]);
            let parts: Vec<String> = ordered(t, order)
                .into_iter()
                .map(|x| format!("{} = {}", key(x), scalar(t.get(x).unwrap(), Some(x), in_hex)))
                .collect();
            if parts.is_empty() {
                "{}".into()
            } else {
                format!("{{ {} }}", parts.join(", "))
            }
        }
    }
}

fn value_line(k: &str, v: &Value, indent: &str) -> String {
    if let Value::Str(s) = v {
        if MULTILINE.contains(&k) && s.contains('\n') {
            return format!("{}{} = {}", indent, key(k), multiline(s));
        }
    }
    format!("{}{} = {}", indent, key(k), scalar(v, Some(k), false))
}

/// A table the layout does not know, under its header: its values, then its tables and arrays of tables.
fn section(out: &mut Vec<String>, path: &str, table: &Table, array: bool) {
    let values: Vec<&str> =
        table.iter().filter(|(_, v)| !v.is_table() && !v.is_table_array()).map(|(k, _)| k).collect();
    let subs: Vec<&str> = table.keys().filter(|k| !values.contains(k)).collect();
    if !values.is_empty() || subs.is_empty() || array {
        out.push(String::new());
        out.push(if array { format!("[[{}]]", path) } else { format!("[{}]", path) });
        for k in &values {
            out.push(value_line(k, table.get(k).unwrap(), ""));
        }
    }
    for k in subs {
        match table.get(k).unwrap() {
            Value::Table(t) => section(out, &format!("{}.{}", path, key(k)), t, false),
            Value::Array(items) => {
                for item in items {
                    section(out, &format!("{}.{}", path, key(k)), item.as_table().unwrap(), true);
                }
            }
            _ => unreachable!(),
        }
    }
}

/// Whether a top-level table of the layout has the shape the layout writes; else it is written as a value.
fn shaped(k: &str, v: &Value) -> bool {
    match k {
        "cheat" | "preset" | "changes" => v.is_table_array(),
        "builds" | "choices" => v.as_table().is_some_and(|t| t.values().all(Value::is_table)),
        _ => v.is_table(),
    }
}

fn plain(out: &mut Vec<String>, header: &str, table: &Table, order: &[&str]) {
    out.push(String::new());
    out.push(header.to_string());
    for k in ordered(table, order) {
        out.push(value_line(k, table.get(k).unwrap(), ""));
    }
}

fn cheat(out: &mut Vec<String>, c: &Table) {
    out.push(String::new());
    out.push("[[cheat]]".into());
    let mut subs = Vec::new();
    for k in ordered(c, &CHEAT) {
        let v = c.get(k).unwrap();
        let values_table =
            k == "values" && v.as_table().is_some_and(|t| !t.is_empty() && t.values().all(Value::is_table));
        if values_table || v.is_table_array() {
            subs.push(k);
        } else {
            out.push(value_line(k, v, ""));
        }
    }
    for k in subs {
        let v = c.get(k).unwrap();
        if k == "values" && !v.is_table_array() {
            for (vid, spec) in v.as_table().unwrap().iter() {
                out.push(String::new());
                out.push(format!("{}[cheat.values.{}]", INDENT, key(vid)));
                let spec = spec.as_table().unwrap();
                for x in ordered(spec, &VALUE) {
                    out.push(value_line(x, spec.get(x).unwrap(), INDENT));
                }
            }
            continue;
        }
        for item in v.as_array().unwrap() {
            out.push(String::new());
            out.push(format!("{}[[cheat.{}]]", INDENT, key(k)));
            let item = item.as_table().unwrap();
            for x in ordered(item, op_order(k)) {
                out.push(value_line(x, item.get(x).unwrap(), INDENT));
            }
        }
    }
}

/// The text of a document.
pub fn dumps(doc: &Table) -> String {
    let mut out: Vec<String> = Vec::new();
    for k in ordered(doc, &TOP) {
        let v = doc.get(k).unwrap();
        let in_tables = TABLES.contains(&k);
        let as_value =
            (in_tables && !shaped(k, v)) || (!in_tables && !(v.is_table() && !is_inline(k)) && !v.is_table_array());
        if as_value {
            out.push(value_line(k, v, ""));
        }
    }
    let get = |k: &str| doc.get(k).filter(|v| shaped(k, v));
    if let Some(Value::Table(u)) = get("update") {
        plain(&mut out, "[update]", u, &UPDATE);
    }
    if let Some(Value::Array(changes)) = get("changes") {
        for c in changes {
            plain(&mut out, "[[changes]]", c.as_table().unwrap(), &CHANGES);
        }
    }
    if let Some(Value::Table(game)) = get("game") {
        out.push(String::new());
        out.push("[game]".into());
        for k in ordered(game, &GAME) {
            out.push(value_line(k, game.get(k).unwrap(), ""));
        }
    }
    if let Some(Value::Table(builds)) = get("builds") {
        for (bkey, b) in builds.iter() {
            out.push(String::new());
            out.push(format!("[builds.{}]", key(bkey)));
            let b = b.as_table().unwrap();
            for k in ordered(b, &BUILD) {
                out.push(value_line(k, b.get(k).unwrap(), ""));
            }
        }
    }
    if let Some(Value::Table(choices)) = get("choices") {
        for (name, t) in choices.iter() {
            out.push(String::new());
            out.push(format!("[choices.{}]", key(name)));
            for (k, v) in t.as_table().unwrap().iter() {
                out.push(value_line(k, v, ""));
            }
        }
    }
    if let Some(Value::Array(cheats)) = get("cheat") {
        for c in cheats {
            cheat(&mut out, c.as_table().unwrap());
        }
    }
    if let Some(Value::Array(presets)) = get("preset") {
        for p in presets {
            out.push(String::new());
            out.push("[[preset]]".into());
            let p = p.as_table().unwrap();
            for k in ordered(p, &PRESET) {
                out.push(value_line(k, p.get(k).unwrap(), ""));
            }
        }
    }
    if let Some(Value::Table(i18n)) = get("i18n") {
        section(&mut out, "i18n", i18n, false);
    }
    for (k, v) in doc.iter() {
        if TOP.contains(&k) || TABLES.contains(&k) {
            continue;
        }
        match v {
            Value::Table(t) if !is_inline(k) => section(&mut out, &key(k), t, false),
            Value::Array(items) if v.is_table_array() => {
                for item in items {
                    section(&mut out, &key(k), item.as_table().unwrap(), true);
                }
            }
            _ => {}
        }
    }
    let first = out.iter().position(|l| !l.is_empty()).unwrap_or(out.len());
    out[first..].join("\n") + "\n"
}

/// The text of a loaded file, in this layout, without its signature lines.
pub fn write_file(f: &MncfFile) -> String {
    dumps(&f.doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_what_it_reads() {
        let text = "format = \"mncf/1\"\nname = \"Example\"\n\n[game]\nplatform = \"switch\"\nid = \"0100000000ABC000\"\n\n\
                    [builds.\"1.0.0\"]\nmodules = { main = \"0123456789ABCDEF\" }\n\n[[cheat]]\nid = \"money\"\n\
                    name = \"Money\"\n\n  [[cheat.write]]\n  at = { region = \"heap\", offset = 0x118 }\n  type = \"u32\"\n  value = 0x1869F\n";
        let f = crate::load(text.as_bytes(), None).unwrap();
        assert_eq!(write_file(&f), text);
        assert_eq!(integer(0xFFFF_FFFF_8000_0000, false), "\"0xFFFFFFFF80000000\"");
        assert_eq!(number(4.0), "4.0");
    }
}
