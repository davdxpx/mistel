// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx

//! Non-destructive `toml_edit` helpers that preserve comments, formatting, unknown keys,
//! unknown tables, and multi-line arrays across round-trip edits.

use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, Value};

use crate::error::{Error, Result};

/// Parses a TOML document preserving all comments, whitespace, and table ordering.
/// Normalizes CRLF to LF before parsing.
pub fn parse_doc(text: &str) -> Result<DocumentMut> {
    let normalized = text.replace("\r\n", "\n");
    normalized.parse::<DocumentMut>().map_err(|e| Error::Value(format!("invalid TOML: {e}")))
}

/// Renders a [`DocumentMut`] with LF line endings and a trailing newline.
pub fn render_doc(doc: &DocumentMut) -> String {
    let mut out = doc.to_string().replace("\r\n", "\n");
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Ensures a top-level `[name]` table exists and returns a mutable reference to it.
pub fn ensure_table<'a>(doc: &'a mut DocumentMut, name: &str) -> Result<&'a mut Table> {
    if !doc.contains_key(name) {
        let mut tbl = Table::new();
        tbl.set_implicit(false);
        doc.insert(name, Item::Table(tbl));
    }
    doc.get_mut(name).and_then(Item::as_table_mut).ok_or_else(|| Error::Value(format!("[{name}] must be a TOML table")))
}

/// Ensures a nested `[parent.child]` table exists and returns a mutable reference to it.
pub fn ensure_nested_table<'a>(doc: &'a mut DocumentMut, parent: &str, child: &str) -> Result<&'a mut Table> {
    let p = ensure_table(doc, parent)?;
    if !p.contains_key(child) {
        let mut tbl = Table::new();
        tbl.set_implicit(false);
        p.insert(child, Item::Table(tbl));
    }
    p.get_mut(child)
        .and_then(Item::as_table_mut)
        .ok_or_else(|| Error::Value(format!("[{parent}.{child}] must be a TOML table")))
}

/// Sets or removes `key` inside `table`, preserving the existing entry's inline comments/decor
/// whenever an existing value is replaced.
pub fn set_or_remove_value(table: &mut Table, key: &str, value: Option<Value>) {
    match value {
        None => {
            table.remove(key);
        }
        Some(mut new_val) => {
            if let Some(existing) = table.get_mut(key).and_then(Item::as_value_mut) {
                let decor = existing.decor().clone();
                *new_val.decor_mut() = decor;
                *existing = new_val;
            } else {
                table.insert(key, Item::Value(new_val));
            }
        }
    }
}

/// Sets a `u64`/`i64` integer or removes the key when `None`.
pub fn set_or_remove_int(table: &mut Table, key: &str, value: Option<i64>) {
    set_or_remove_value(table, key, value.map(Value::from));
}

/// Sets a boolean or removes the key when `None`.
pub fn set_or_remove_bool(table: &mut Table, key: &str, value: Option<bool>) {
    set_or_remove_value(table, key, value.map(Value::from));
}

/// Sets a string or removes the key when `None`.
pub fn set_or_remove_str(table: &mut Table, key: &str, value: Option<&str>) {
    set_or_remove_value(table, key, value.map(Value::from));
}

/// Sets a key inside a top-level table `[section]`, creating the table only when `value` is `Some`.
pub fn set_or_remove_in_table(doc: &mut DocumentMut, section: &str, key: &str, value: Option<Value>) -> Result<()> {
    if value.is_none() {
        if let Some(tbl) = doc.get_mut(section).and_then(Item::as_table_mut) {
            tbl.remove(key);
        }
        return Ok(());
    }
    let tbl = ensure_table(doc, section)?;
    set_or_remove_value(tbl, key, value);
    Ok(())
}

/// Sets a key inside a nested table `[parent.child]`, creating tables only when `value` is `Some`.
pub fn set_or_remove_in_nested_table(
    doc: &mut DocumentMut,
    parent: &str,
    child: &str,
    key: &str,
    value: Option<Value>,
) -> Result<()> {
    if value.is_none() {
        if let Some(p) = doc.get_mut(parent).and_then(Item::as_table_mut) {
            if let Some(c) = p.get_mut(child).and_then(Item::as_table_mut) {
                c.remove(key);
            }
        }
        return Ok(());
    }
    let c = ensure_nested_table(doc, parent, child)?;
    set_or_remove_value(c, key, value);
    Ok(())
}

/// Returns a mutable `[[array_name]]` array of tables, creating it if missing.
pub fn ensure_array_of_tables<'a>(doc: &'a mut DocumentMut, array_name: &str) -> Result<&'a mut ArrayOfTables> {
    if !doc.contains_key(array_name) {
        doc.insert(array_name, Item::ArrayOfTables(ArrayOfTables::new()));
    }
    doc.get_mut(array_name)
        .and_then(Item::as_array_of_tables_mut)
        .ok_or_else(|| Error::Value(format!("[[{array_name}]] must be an array of tables")))
}

/// Upserts an entry inside `[[array_name]]` matched by string field `id_key == id_val`.
/// Preserves all other entries, their comments, and formatting verbatim.
/// Returns `true` when an existing entry was updated, `false` when a new entry was appended.
pub fn upsert_array_table_by_id(
    doc: &mut DocumentMut,
    array_name: &str,
    id_key: &str,
    id_val: &str,
    entry: Table,
) -> Result<bool> {
    let arr = ensure_array_of_tables(doc, array_name)?;
    for idx in 0..arr.len() {
        let matches = arr
            .get(idx)
            .and_then(|t| t.get(id_key))
            .and_then(Item::as_value)
            .and_then(Value::as_str)
            .is_some_and(|s| s == id_val);
        if matches {
            if let Some(dst) = arr.get_mut(idx) {
                // Keep entry decor (leading comments) and any unknown keys not replaced by `entry`.
                let decor = dst.decor().clone();
                for (k, item) in entry.iter() {
                    match item {
                        Item::Value(new_v) => {
                            let mut v = new_v.clone();
                            if let Some(old_v) = dst.get(k).and_then(Item::as_value) {
                                *v.decor_mut() = old_v.decor().clone();
                            }
                            dst.insert(k, Item::Value(v));
                        }
                        other => {
                            dst.insert(k, other.clone());
                        }
                    }
                }
                *dst.decor_mut() = decor;
            }
            return Ok(true);
        }
    }
    arr.push(entry);
    Ok(false)
}

/// Removes every entry in `[[array_name]]` where string field `id_key == id_val`.
/// Returns the number of removed entries.
pub fn remove_array_table_by_id(doc: &mut DocumentMut, array_name: &str, id_key: &str, id_val: &str) -> usize {
    let Some(arr) = doc.get_mut(array_name).and_then(Item::as_array_of_tables_mut) else {
        return 0;
    };
    let mut removed = 0usize;
    let mut i = 0usize;
    while i < arr.len() {
        let matches = arr
            .get(i)
            .and_then(|t| t.get(id_key))
            .and_then(Item::as_value)
            .and_then(Value::as_str)
            .is_some_and(|s| s == id_val);
        if matches {
            arr.remove(i);
            removed += 1;
        } else {
            i += 1;
        }
    }
    removed
}

/// Replaces the owned scalar keys inside `dst` with `src`, leaving untouched keys and comments intact.
pub fn sync_owned_keys(dst: &mut Table, src: &Table, owned_keys: Option<&[&str]>) {
    let is_owned = |k: &str| owned_keys.is_none_or(|ks| ks.contains(&k));
    let stale: Vec<String> =
        dst.iter().map(|(k, _)| k.to_string()).filter(|k| is_owned(k) && !src.contains_key(k)).collect();
    for k in stale {
        dst.remove(&k);
    }
    for (k, item) in src.iter() {
        if !is_owned(k) {
            continue;
        }
        if let Some(new_v) = item.as_value() {
            set_or_remove_value(dst, k, Some(new_v.clone()));
        } else {
            dst.insert(k, item.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_preserves_header_comments_multiline_arrays_and_unknown_tables() {
        let input = r#"format = "pnk/1"
# Keep this file comment
name = "Synthetic"

[abi] # trailing comment on header
core_api = 2
min_app = "0.3.0"
profile_schema = 8
shader_chain = 2
engine_baseline = 4 # keep inline comment
engine_holds = [
  { gate = "old_gate", reason = "keep multiline until replaced" },
]
unknown_abi_key = "preserve-me"

[custom_unknown_table]
answer = 42
"#;
        let mut doc = parse_doc(input).unwrap();
        set_or_remove_in_table(&mut doc, "abi", "engine_baseline", Some(Value::from(5))).unwrap();
        set_or_remove_in_table(&mut doc, "abi", "engine_holds", None).unwrap();
        let out = render_doc(&doc);

        assert!(out.contains("[abi] # trailing comment on header"), "lost header comment:\n{out}");
        assert!(out.contains("engine_baseline = 5 # keep inline comment"), "lost inline comment:\n{out}");
        assert!(!out.contains("old_gate"), "multiline array left orphaned lines:\n{out}");
        assert!(out.contains("unknown_abi_key = \"preserve-me\""), "lost unknown key:\n{out}");
        assert!(out.contains("[custom_unknown_table]\nanswer = 42"), "lost unknown table:\n{out}");
        assert_eq!(out.matches("[abi]").count(), 1, "duplicated [abi] header:\n{out}");
    }

    #[test]
    fn upsert_and_remove_array_table_keep_other_entries_and_comments() {
        let input = r#"format = "patch-ops/1"

# First op comment
[[op]]
id = "keep-me"
op = "nop"
site = 0x1000
count = 1

[[op]]
id = "update-me"
op = "fps_interval"
site = 0x2000
mode = "from_target_fps"
extra_note = "stay"
"#;
        let mut doc = parse_doc(input).unwrap();
        let mut entry = Table::new();
        entry.insert("id", Item::Value(Value::from("update-me")));
        entry.insert("op", Item::Value(Value::from("fps_interval")));
        entry.insert("site", Item::Value(Value::from(0x2040_i64)));
        entry.insert("mode", Item::Value(Value::from("from_target_fps")));
        assert!(upsert_array_table_by_id(&mut doc, "op", "id", "update-me", entry).unwrap());

        let mut added = Table::new();
        added.insert("id", Item::Value(Value::from("new-op")));
        added.insert("op", Item::Value(Value::from("ret_const")));
        added.insert("site", Item::Value(Value::from(0x3000_i64)));
        added.insert("value", Item::Value(Value::from(1_i64)));
        assert!(!upsert_array_table_by_id(&mut doc, "op", "id", "new-op", added).unwrap());

        let out = render_doc(&doc);
        assert!(out.contains("# First op comment"));
        assert!(out.contains("id = \"keep-me\""));
        assert!(out.contains("extra_note = \"stay\""));
        assert!(out.contains("id = \"new-op\""));

        assert_eq!(remove_array_table_by_id(&mut doc, "op", "id", "new-op"), 1);
        assert!(!render_doc(&doc).contains("new-op"));
    }
}
