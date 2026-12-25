//! Typed `profile/runtime.toml` (`pnk-runtime/1`), `[abi].engine_baseline`/`engine_holds`, and
//! `profile/patches.toml` (`patch-ops/1`) editor + dump `expect` verifier for Kit Studio.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use mncf::module::{module_from_bytes, CodeModule};
use mncf::write::{key as toml_key, string as toml_string};
use mncf::{Table, Value};
use pnk::patches::{parse_patches, PatchSite, TypedPatchOp};
use pnk::{
    compile_profile_bin, parse_runtime_config, parse_runtime_toml, serialize_runtime_toml, verify_profile_bin,
    RuntimeConfig, RuntimeProfile, ENGINE_FAMILIES, MEM_MODES,
};
use serde::{Deserialize, Serialize};
use toml_edit as te;

use crate::error::{io_error, read, write_atomic, Error, Result};
use crate::project::{
    load_project, parse_legacy_kit_project_bytes, parse_mistel_project_bytes, EngineHoldSpec, ProjectSourceFormat,
};
use crate::text::Text;

/// Editable runtime policy + engine baseline configuration for a kit project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeConfigDoc {
    pub present: bool,
    pub engine_family: String,
    #[serde(default)]
    pub engine_preset: Option<String>,
    #[serde(default)]
    pub mem_mode: Option<String>,
    #[serde(default)]
    pub app_pool_bytes: Option<u64>,
    #[serde(default)]
    pub heap_size_bytes: Option<u64>,
    #[serde(default)]
    pub stack_size_kb: Option<u32>,
    #[serde(default)]
    pub spin_budget_us: Option<u32>,
    #[serde(default)]
    pub policies_gpu: BTreeMap<String, String>,
    #[serde(default)]
    pub policies_nvn: BTreeMap<String, String>,
    #[serde(default)]
    pub policies_host: BTreeMap<String, String>,
    #[serde(default)]
    pub policies_power: BTreeMap<String, String>,
    #[serde(default)]
    pub driver_overrides: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(default)]
    pub legacy_env: BTreeMap<String, String>,
    #[serde(default)]
    pub engine_baseline: Option<u32>,
    #[serde(default)]
    pub engine_holds: Vec<EngineHoldSpec>,
}

/// Result of writing `profile/runtime.toml` and syncing `engine_baseline`/`engine_holds`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeSaveReport {
    pub ok: bool,
    pub runtime_path: String,
    pub manifest_path: String,
    pub manifest_updated: bool,
    pub toml: String,
}

/// One typed patch op or raw code cut checked against the project's linked dump.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchCheckItem {
    pub id: Option<String>,
    pub kind: String,
    pub op_name: String,
    pub module: String,
    pub site_desc: String,
    pub resolved_offset: Option<u64>,
    pub status: String,
    pub expected_hex: Option<String>,
    pub actual_hex: Option<String>,
    pub detail: String,
}

/// Validation + dump `expect` verification summary for `profile/patches.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchesCheckReport {
    pub present: bool,
    pub valid: bool,
    pub parse_error: Option<String>,
    pub typed_op_count: usize,
    pub raw_cut_count: usize,
    pub dump_checked: bool,
    pub matched_count: usize,
    pub failed_count: usize,
    pub items: Vec<PatchCheckItem>,
    pub raw_toml: String,
}

/// Result of compiling and verifying `profile/runtime.toml` into a binary `profile.bin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompileProfileReport {
    pub ok: bool,
    pub runtime_path: String,
    pub output_path: Option<String>,
    pub written: bool,
    pub byte_len: usize,
    pub sha256: String,
    pub magic: String,
    pub format_version: u32,
    pub engine_family: String,
    pub mem_mode: String,
    pub spin_budget_us: u32,
    pub driver_override_count: usize,
    pub legacy_env_count: usize,
}

fn default_engine_family(game_engine: &str) -> String {
    if ENGINE_FAMILIES.contains(&game_engine) {
        game_engine.to_string()
    } else {
        "custom".to_string()
    }
}

fn from_pnk_runtime(rc: &RuntimeConfig, baseline: Option<u32>, holds: Vec<EngineHoldSpec>) -> RuntimeConfigDoc {
    RuntimeConfigDoc {
        present: true,
        engine_family: rc.engine_family.clone(),
        engine_preset: rc.engine_preset.clone(),
        mem_mode: rc.memory.mem_mode.clone(),
        app_pool_bytes: rc.memory.app_pool_bytes,
        heap_size_bytes: rc.memory.heap_size_bytes,
        stack_size_kb: rc.memory.stack_size_kb,
        spin_budget_us: rc.spin_budget_us,
        policies_gpu: rc.policies_gpu.clone(),
        policies_nvn: rc.policies_nvn.clone(),
        policies_host: rc.policies_host.clone(),
        policies_power: rc.policies_power.clone(),
        driver_overrides: rc.driver_overrides.clone(),
        legacy_env: rc.legacy_env.clone(),
        engine_baseline: baseline,
        engine_holds: holds,
    }
}

/// Loads `profile/runtime.toml` (when present) and `[targets.peanuts]`/`[abi]` engine baseline state.
pub fn load_runtime_profile(project_dir: &Path) -> Result<RuntimeConfigDoc> {
    let project = load_project(project_dir)?;
    let baseline = project.peanuts.as_ref().and_then(|p| p.engine_baseline);
    let holds = project.peanuts.as_ref().map(|p| p.engine_holds.clone()).unwrap_or_default();
    let rt_path = project_dir.join("profile").join("runtime.toml");
    if !rt_path.is_file() {
        return Ok(RuntimeConfigDoc {
            present: false,
            engine_family: default_engine_family(&project.game.engine),
            engine_baseline: baseline,
            engine_holds: holds,
            ..RuntimeConfigDoc::default()
        });
    }
    let bytes = read(&rt_path)?;
    let parsed = parse_runtime_config(&bytes).map_err(|e| {
        Error::Value(format!("the Peanuts app would refuse profile/runtime.toml, fix it in the file first: {e}"))
    })?;
    Ok(from_pnk_runtime(&parsed, baseline, holds))
}

/// The `[policies]` table of the app's default runtime profile: each known policy key with a value of the
/// type the app's typed reader wants, so the editor writes `"1"` as text where the app reads text.
fn typed_policy_defaults() -> Table {
    let text = serialize_runtime_toml(&RuntimeProfile::default()).unwrap_or_default();
    match mncf::toml::parse(&text).ok().and_then(|doc| doc.get("policies").cloned()) {
        Some(Value::Table(t)) => t,
        _ => Table::new(),
    }
}

/// Writes one policy value as TOML. A key the app knows keeps the app's type; any other key is a
/// boolean, a number or else text.
fn format_scalar_value(raw: &str, typed: Option<&Value>, path: &str) -> Result<String> {
    let t = raw.trim();
    match typed {
        Some(Value::Str(_)) => Ok(toml_string(t)),
        Some(Value::Bool(_)) if t == "true" || t == "false" => Ok(t.to_string()),
        Some(Value::Bool(_)) => Err(Error::Value(format!("{path} must be true or false, not {t:?}"))),
        Some(Value::Int(_)) if t.parse::<i64>().is_ok() => Ok(t.to_string()),
        Some(Value::Int(_)) => Err(Error::Value(format!("{path} must be a whole number, not {t:?}"))),
        _ if t == "true" || t == "false" => Ok(t.to_string()),
        _ if !t.is_empty() && (t.parse::<i64>().is_ok() || (t.contains('.') && t.parse::<f64>().is_ok())) => {
            Ok(t.to_string())
        }
        _ => Ok(toml_string(t)),
    }
}

/// Writes one `[policies.<section>]` or `[driver_overrides.<backend>]` table; `typed` holds the keys the app reads with a fixed type.
fn push_kv_table(
    out: &mut String,
    header: &str,
    entries: &BTreeMap<String, String>,
    typed: Option<&Table>,
    path: &str,
) -> Result<()> {
    let items: Vec<(&String, &String)> =
        entries.iter().filter(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty()).collect();
    if items.is_empty() {
        return Ok(());
    }
    out.push('\n');
    out.push_str(header);
    out.push('\n');
    for (k, v) in items {
        let k = k.trim();
        let value = format_scalar_value(v, typed.and_then(|t| t.get(k)), &format!("{path}.{k}"))?;
        out.push_str(&format!("{} = {}\n", toml_key(k), value));
    }
    Ok(())
}

/// Renders a canonical LF-only `profile/runtime.toml` (`pnk-runtime/1`) string from [`RuntimeConfigDoc`].
pub fn format_runtime_toml(doc: &RuntimeConfigDoc) -> Result<String> {
    let family = doc.engine_family.trim();
    if !ENGINE_FAMILIES.contains(&family) {
        return Err(Error::Value(format!("engine_family {:?} must be one of: {}", family, ENGINE_FAMILIES.join(", "))));
    }
    if let Some(ref mode) = doc.mem_mode {
        let trimmed = mode.trim();
        if !trimmed.is_empty() && !MEM_MODES.contains(&trimmed) {
            return Err(Error::Value(format!("mem_mode {:?} must be one of: {}", trimmed, MEM_MODES.join(", "))));
        }
    }

    let mut out = String::from("format = \"pnk-runtime/1\"\n\n[engine]\n");
    out.push_str(&format!("family = {}\n", toml_string(family)));
    if let Some(ref preset) = doc.engine_preset {
        let trimmed = preset.trim();
        if !trimmed.is_empty() {
            out.push_str(&format!("preset = {}\n", toml_string(trimmed)));
        }
    }

    let mem_mode = doc.mem_mode.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if mem_mode.is_some()
        || doc.app_pool_bytes.is_some()
        || doc.heap_size_bytes.is_some()
        || doc.stack_size_kb.is_some()
    {
        out.push_str("\n[memory]\n");
        if let Some(v) = doc.app_pool_bytes {
            out.push_str(&format!("app_pool_bytes = {v}\n"));
        }
        if let Some(v) = doc.heap_size_bytes {
            out.push_str(&format!("heap_size_bytes = {v}\n"));
        }
        if let Some(v) = doc.stack_size_kb {
            out.push_str(&format!("stack_size_kb = {v}\n"));
        }
        if let Some(m) = mem_mode {
            out.push_str(&format!("mem_mode = {}\n", toml_string(m)));
        }
    }

    let typed = typed_policy_defaults();
    let section = |name: &str| match typed.get(name) {
        Some(Value::Table(t)) => Some(t),
        _ => None,
    };
    push_kv_table(&mut out, "[policies.gpu]", &doc.policies_gpu, section("gpu"), "policies.gpu")?;
    push_kv_table(&mut out, "[policies.nvn]", &doc.policies_nvn, section("nvn"), "policies.nvn")?;
    // `spin_budget_us` has its own field and it decides; the loaded host map holds the key too.
    let mut host = doc.policies_host.clone();
    host.retain(|k, _| k.trim() != "spin_budget_us");
    if let Some(spin) = doc.spin_budget_us {
        host.insert("spin_budget_us".to_string(), spin.to_string());
    }
    push_kv_table(&mut out, "[policies.host]", &host, section("host"), "policies.host")?;
    push_kv_table(&mut out, "[policies.power]", &doc.policies_power, section("power"), "policies.power")?;

    for (backend, map) in &doc.driver_overrides {
        let trimmed = backend.trim();
        if !trimmed.is_empty() {
            let path = format!("driver_overrides.{trimmed}");
            // The app reads every override value as text, so text is written as is.
            let mut text = Table::new();
            for k in map.keys() {
                text.insert(k.trim(), Value::Str(String::new()));
            }
            push_kv_table(&mut out, &format!("[driver_overrides.{}]", toml_key(trimmed)), map, Some(&text), &path)?;
        }
    }
    let legacy_items: Vec<(&String, &String)> =
        doc.legacy_env.iter().filter(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty()).collect();
    if !legacy_items.is_empty() {
        out.push_str("\n[legacy_env]\n");
        for (k, v) in legacy_items {
            out.push_str(&format!("{} = {}\n", toml_key(k.trim()), toml_string(v.trim())));
        }
    }

    // The same reader the app installs a kit with: what it refuses is never saved.
    parse_runtime_config(out.as_bytes())
        .map_err(|e| Error::Value(format!("the Peanuts app would refuse this runtime profile: {e}")))?;
    Ok(out)
}

/// A scalar as the app's readers render it as text (`1`, `true`, `"1"` and `0x01` all read `1`); `None` for anything else.
fn scalar_text(v: &te::Value) -> Option<String> {
    match v {
        te::Value::String(s) => Some(s.value().clone()),
        te::Value::Integer(i) => Some(i.value().to_string()),
        te::Value::Boolean(b) => Some(b.value().to_string()),
        te::Value::Float(f) => Some(f.value().to_string()),
        _ => None,
    }
}

/// Makes the keys of `dst` that the editor owns (`keys`, or every key when `None`) hold what `src` holds.
/// Other keys, comments and layout stay, and so does a value the editor reads the same as before.
fn sync_keys(dst: &mut dyn te::TableLike, src: Option<&dyn te::TableLike>, keys: Option<&[&str]>) {
    let owned = |k: &str| keys.is_none_or(|ks| ks.contains(&k));
    let stale: Vec<String> =
        dst.iter().map(|(k, _)| k.to_string()).filter(|k| owned(k) && src.and_then(|s| s.get(k)).is_none()).collect();
    for k in stale {
        dst.remove(&k);
    }
    let Some(src) = src else {
        return;
    };
    for (k, item) in src.iter() {
        let Some(new) = item.as_value().filter(|_| owned(k)) else {
            continue;
        };
        match dst.get_mut(k).and_then(|i| i.as_value_mut()) {
            Some(old) if scalar_text(old).is_some() && scalar_text(old) == scalar_text(new) => {}
            Some(old) => {
                let decor = old.decor().clone();
                *old = new.clone();
                *old.decor_mut() = decor;
            }
            None => {
                dst.insert(k, te::Item::Value(new.clone()));
            }
        }
    }
}

/// Syncs the table at `path` of `out` with the one in `new`, creating it when `new` has keys there. A table the
/// editor owns whole (`keys` is `None`) that ends up empty is removed.
fn sync_table(out: &mut te::Table, new: &te::Table, path: &[&str], keys: Option<&[&str]>) {
    let src = path.iter().try_fold(new as &dyn te::TableLike, |t, k| t.get(k)?.as_table_like());
    let create = src.is_some_and(|s| !s.is_empty());
    let (leaf, parents) = path.split_last().expect("a table path is never empty");
    let mut parent: &mut dyn te::TableLike = out;
    for k in parents {
        if !parent.contains_key(k) {
            if !create {
                return;
            }
            let mut t = te::Table::new();
            t.set_implicit(true);
            parent.insert(k, te::Item::Table(t));
        }
        match parent.get_mut(k).and_then(|i| i.as_table_like_mut()) {
            Some(t) => parent = t,
            None => return,
        }
    }
    if !parent.contains_key(leaf) {
        if !create {
            return;
        }
        parent.insert(leaf, te::Item::Table(te::Table::new()));
    }
    let Some(dst) = parent.get_mut(leaf).and_then(|i| i.as_table_like_mut()) else {
        return;
    };
    sync_keys(dst, src, keys);
    if keys.is_none() && dst.is_empty() {
        parent.remove(leaf);
    }
}

/// Writes the editor's tables of `fresh` into the `profile/runtime.toml` text `existing`. What the editor does not
/// show stays as it was: `[pacing]`, `[display_defaults]`, `[metadata]`, `[[options]]`, `[[driver_rules]]`, other
/// `[engine]` and `[memory]` keys, comments and layout.
fn merge_runtime_toml(existing: &str, fresh: &str) -> Result<String> {
    let bad = |e: te::TomlError| Error::Value(format!("profile/runtime.toml is not valid TOML: {e}"));
    let mut out: te::DocumentMut = existing.parse().map_err(bad)?;
    let new: te::DocumentMut = fresh.parse().map_err(bad)?;
    let (out_root, new_root) = (out.as_table_mut(), new.as_table());

    sync_table(out_root, new_root, &["engine"], Some(&["family", "preset"]));
    sync_table(
        out_root,
        new_root,
        &["memory"],
        Some(&["app_pool_bytes", "heap_size_bytes", "stack_size_kb", "mem_mode"]),
    );
    for section in ["gpu", "nvn", "host", "power"] {
        sync_table(out_root, new_root, &["policies", section], None);
    }
    let backend_names = |t: &te::Table| -> Vec<String> {
        t.get("driver_overrides")
            .and_then(|i| i.as_table_like())
            .map(|d| d.iter().map(|(k, _)| k.to_string()).collect())
            .unwrap_or_default()
    };
    let mut backends = backend_names(out_root);
    backends.extend(backend_names(new_root));
    for backend in &backends {
        sync_table(out_root, new_root, &["driver_overrides", backend], None);
    }
    sync_table(out_root, new_root, &["legacy_env"], None);
    Ok(out.to_string())
}

fn remove_key_in_table(t: &mut Text, head: &str, k: &str) {
    let Some(h) = t.find_header(head) else {
        return;
    };
    let end = t.first_header(h + 1);
    for idx in ((h + 1)..end).rev() {
        let line = &t.lines[idx];
        if line.trim_start().strip_prefix(k).is_some_and(|rest| rest.trim_start().starts_with('=')) {
            t.lines.remove(idx);
        }
    }
}

/// Validates and atomically saves `profile/runtime.toml` plus `engine_baseline`/`engine_holds`.
pub fn save_runtime_profile(project_dir: &Path, doc: &RuntimeConfigDoc) -> Result<RuntimeSaveReport> {
    let project = load_project(project_dir)?;
    let rt_path = project_dir.join("profile").join("runtime.toml");
    let fresh = format_runtime_toml(doc)?;
    let toml_text = if rt_path.is_file() {
        let merged = merge_runtime_toml(&mncf::decode(&read(&rt_path)?)?, &fresh)?;
        parse_runtime_config(merged.as_bytes())
            .map_err(|e| Error::Value(format!("the Peanuts app would refuse this runtime profile: {e}")))?;
        merged
    } else {
        fresh
    };

    for (idx, hold) in doc.engine_holds.iter().enumerate() {
        if hold.gate.trim().is_empty() {
            return Err(Error::Value(format!("engine_holds[{idx}].gate must be a non-empty string")));
        }
    }
    if doc.engine_baseline == Some(0) {
        return Err(Error::Value("engine_baseline must be a positive integer".into()));
    }

    let manifest_path = match project.source_format {
        ProjectSourceFormat::MistelProject1 => project_dir.join("mistel.toml"),
        ProjectSourceFormat::LegacyPnk1 => project_dir.join("kit.toml"),
    };
    let old_manifest = read(&manifest_path)?;
    let normalized = mncf::decode(&old_manifest)?;
    let mut text = Text::new(&normalized);
    let target_table = match project.source_format {
        ProjectSourceFormat::MistelProject1 => "[targets.peanuts]",
        ProjectSourceFormat::LegacyPnk1 => "[abi]",
    };

    match doc.engine_baseline {
        Some(baseline) => text.set_in_table(target_table, "engine_baseline", &baseline.to_string()),
        None => remove_key_in_table(&mut text, target_table, "engine_baseline"),
    }

    if doc.engine_holds.is_empty() {
        remove_key_in_table(&mut text, target_table, "engine_holds");
    } else {
        let items: Vec<String> = doc
            .engine_holds
            .iter()
            .map(|h| format!("{{ gate = {}, reason = {} }}", toml_string(h.gate.trim()), toml_string(h.reason.trim())))
            .collect();
        text.set_in_table(target_table, "engine_holds", &format!("[{}]", items.join(", ")));
    }

    if !project.capabilities.runtime_tuning {
        text.set_in_table("[capabilities]", "runtime_tuning", "true");
    }

    let new_manifest_str = text.text();
    let new_manifest_bytes = new_manifest_str.as_bytes();
    match project.source_format {
        ProjectSourceFormat::MistelProject1 => {
            parse_mistel_project_bytes(new_manifest_bytes)?;
        }
        ProjectSourceFormat::LegacyPnk1 => {
            parse_legacy_kit_project_bytes(new_manifest_bytes)?;
        }
    }

    write_atomic(&rt_path, toml_text.as_bytes())?;

    let manifest_updated = new_manifest_bytes != old_manifest.as_slice();
    if manifest_updated {
        write_atomic(&manifest_path, new_manifest_bytes)?;
    }

    Ok(RuntimeSaveReport {
        ok: true,
        runtime_path: rt_path.display().to_string(),
        manifest_path: manifest_path.display().to_string(),
        manifest_updated,
        toml: toml_text,
    })
}

fn format_hex_spaced(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

fn format_site(site: &PatchSite) -> String {
    match site {
        PatchSite::Offset(off) => format!("0x{off:X}"),
        PatchSite::Pattern { find, offset, section } => {
            let pat: String = find
                .iter()
                .map(|b| match b {
                    Some(v) => format!("{v:02X}"),
                    None => "??".to_string(),
                })
                .collect::<Vec<_>>()
                .join(" ");
            match section {
                Some(sec) => format!("pattern({pat}, {offset:+#x}, {sec})"),
                None => format!("pattern({pat}, {offset:+#x})"),
            }
        }
        _ => "unknown site".to_string(),
    }
}

fn op_label(op: &TypedPatchOp) -> &'static str {
    match op {
        TypedPatchOp::Nop { .. } => "nop",
        TypedPatchOp::RetConst { .. } => "ret_const",
        TypedPatchOp::MovImm { .. } => "mov_imm",
        TypedPatchOp::FmovConst { .. } => "fmov_const",
        TypedPatchOp::BranchSkip { .. } => "branch_skip",
        TypedPatchOp::FpsInterval { .. } => "fps_interval",
        TypedPatchOp::FpsStep { .. } => "fps_step",
        TypedPatchOp::AspectFloat { .. } => "aspect_float",
        TypedPatchOp::DrsBound { .. } => "drs_bound",
        TypedPatchOp::ObsAnchor { .. } => "obs_anchor",
        TypedPatchOp::EngineRule { .. } => "engine_rule",
        _ => "unknown",
    }
}

fn load_dump_module(dump_dir: &Path, module: &str) -> std::result::Result<CodeModule, String> {
    if module.contains("..") || module.contains('/') || module.contains('\\') {
        return Err(format!("invalid module name {module:?}"));
    }
    let path = dump_dir.join("exefs").join(module);
    if !path.is_file() {
        return Err(format!("module {} not found in dump", path.display()));
    }
    let data = std::fs::read(&path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    module_from_bytes(&data).map_err(|e| e.0)
}

fn find_pattern_matches(mod_img: &CodeModule, find: &[Option<u8>], section: Option<&str>) -> Vec<usize> {
    if find.is_empty() {
        return Vec::new();
    }
    let (start, end) = match section {
        Some("code") => {
            mod_img.section("code").or_else(|| mod_img.section(".text")).unwrap_or((0, mod_img.image.len()))
        }
        Some("rodata") => {
            mod_img.section("rodata").or_else(|| mod_img.section(".rodata")).unwrap_or((0, mod_img.image.len()))
        }
        Some("data") => {
            mod_img.section("data").or_else(|| mod_img.section(".data")).unwrap_or((0, mod_img.image.len()))
        }
        _ => (0, mod_img.image.len()),
    };
    let slice_end = end.min(mod_img.image.len());
    if start >= slice_end || find.len() > slice_end - start {
        return Vec::new();
    }
    let hay = &mod_img.image[start..slice_end];
    let mut hits = Vec::new();
    for pos in 0..=(hay.len() - find.len()) {
        if find.iter().enumerate().all(|(i, pat)| match pat {
            Some(b) => hay[pos + i] == *b,
            None => true,
        }) {
            hits.push(start + pos);
            if hits.len() > 4 {
                break;
            }
        }
    }
    hits
}

struct RuleTarget<'a> {
    id: Option<String>,
    kind: &'a str,
    op_name: String,
    module: String,
    site: Option<&'a PatchSite>,
    expect: Option<&'a [u8]>,
}

fn verify_entry_against_dump(
    target: RuleTarget<'_>,
    dump_dir: Option<&Path>,
    cache: &mut HashMap<String, std::result::Result<CodeModule, String>>,
) -> PatchCheckItem {
    let RuleTarget { id, kind, op_name, module, site, expect } = target;
    let site_desc = site.map(format_site).unwrap_or_else(|| "none".to_string());
    let expected_hex = expect.map(format_hex_spaced);

    let Some(site) = site else {
        return PatchCheckItem {
            id,
            kind: kind.to_string(),
            op_name,
            module,
            site_desc,
            resolved_offset: None,
            status: "no_site".to_string(),
            expected_hex,
            actual_hex: None,
            detail: "Rule has no fixed offset or byte pattern.".to_string(),
        };
    };

    let Some(dump) = dump_dir else {
        return PatchCheckItem {
            id,
            kind: kind.to_string(),
            op_name,
            module,
            site_desc,
            resolved_offset: None,
            status: "no_dump".to_string(),
            expected_hex,
            actual_hex: None,
            detail: "Link a game dump to verify expect bytes.".to_string(),
        };
    };

    if !cache.contains_key(&module) {
        let loaded = load_dump_module(dump, &module);
        cache.insert(module.clone(), loaded);
    }
    let mod_img = match cache.get(&module).expect("inserted") {
        Ok(m) => m,
        Err(msg) => {
            return PatchCheckItem {
                id,
                kind: kind.to_string(),
                op_name,
                module,
                site_desc,
                resolved_offset: None,
                status: "module_missing".to_string(),
                expected_hex,
                actual_hex: None,
                detail: msg.clone(),
            };
        }
    };

    let resolved: usize = match site {
        PatchSite::Offset(off) => match usize::try_from(*off) {
            Ok(v) => v,
            Err(_) => {
                return PatchCheckItem {
                    id,
                    kind: kind.to_string(),
                    op_name,
                    module,
                    site_desc,
                    resolved_offset: None,
                    status: "out_of_bounds".to_string(),
                    expected_hex,
                    actual_hex: None,
                    detail: "Site offset exceeds addressable module size.".to_string(),
                };
            }
        },
        PatchSite::Pattern { find, offset, section } => {
            let hits = find_pattern_matches(mod_img, find, section.as_deref());
            if hits.is_empty() {
                return PatchCheckItem {
                    id,
                    kind: kind.to_string(),
                    op_name,
                    module,
                    site_desc,
                    resolved_offset: None,
                    status: "pattern_not_found".to_string(),
                    expected_hex,
                    actual_hex: None,
                    detail: "Pattern did not match anywhere in module.".to_string(),
                };
            }
            if hits.len() > 1 {
                return PatchCheckItem {
                    id,
                    kind: kind.to_string(),
                    op_name,
                    module,
                    site_desc,
                    resolved_offset: None,
                    status: "pattern_ambiguous".to_string(),
                    expected_hex,
                    actual_hex: None,
                    detail: format!("Pattern matched {} locations; refine wildcards.", hits.len()),
                };
            }
            let base = hits[0] as i128 + i128::from(*offset);
            if base < 0 || base > usize::MAX as i128 {
                return PatchCheckItem {
                    id,
                    kind: kind.to_string(),
                    op_name,
                    module,
                    site_desc,
                    resolved_offset: None,
                    status: "out_of_bounds".to_string(),
                    expected_hex,
                    actual_hex: None,
                    detail: "Adjusted pattern offset fell outside module bounds.".to_string(),
                };
            }
            base as usize
        }
        _ => {
            return PatchCheckItem {
                id,
                kind: kind.to_string(),
                op_name,
                module,
                site_desc,
                resolved_offset: None,
                status: "unsupported_site".to_string(),
                expected_hex,
                actual_hex: None,
                detail: "Site kind is not supported by this version of Mistel.".to_string(),
            };
        }
    };

    let Some(exp) = expect else {
        return PatchCheckItem {
            id,
            kind: kind.to_string(),
            op_name,
            module,
            site_desc,
            resolved_offset: Some(resolved as u64),
            status: "ok".to_string(),
            expected_hex: None,
            actual_hex: None,
            detail: format!("Site resolved at 0x{resolved:X}."),
        };
    };

    let end = resolved.saturating_add(exp.len());
    if end > mod_img.image.len() {
        return PatchCheckItem {
            id,
            kind: kind.to_string(),
            op_name,
            module,
            site_desc,
            resolved_offset: Some(resolved as u64),
            status: "out_of_bounds".to_string(),
            expected_hex,
            actual_hex: None,
            detail: format!(
                "Expected {} bytes at 0x{resolved:X}, module length is 0x{:X}.",
                exp.len(),
                mod_img.image.len()
            ),
        };
    }

    let actual = &mod_img.image[resolved..end];
    let actual_hex = Some(format_hex_spaced(actual));
    if actual == exp {
        PatchCheckItem {
            id,
            kind: kind.to_string(),
            op_name,
            module,
            site_desc,
            resolved_offset: Some(resolved as u64),
            status: "ok".to_string(),
            expected_hex,
            actual_hex,
            detail: format!("Matched expect bytes at 0x{resolved:X}."),
        }
    } else {
        PatchCheckItem {
            id,
            kind: kind.to_string(),
            op_name,
            module,
            site_desc,
            resolved_offset: Some(resolved as u64),
            status: "expect_mismatch".to_string(),
            expected_hex,
            actual_hex,
            detail: format!("Bytes at 0x{resolved:X} do not match expect."),
        }
    }
}

/// Loads `profile/patches.toml` (`patch-ops/1`) and optionally verifies all sites against a local dump.
pub fn load_and_check_patches(project_dir: &Path, dump_dir: Option<&Path>) -> Result<PatchesCheckReport> {
    let _project = load_project(project_dir)?;
    let path = project_dir.join("profile").join("patches.toml");
    if !path.is_file() {
        return Ok(PatchesCheckReport {
            present: false,
            valid: true,
            parse_error: None,
            typed_op_count: 0,
            raw_cut_count: 0,
            dump_checked: dump_dir.is_some(),
            matched_count: 0,
            failed_count: 0,
            items: Vec::new(),
            raw_toml: "format = \"patch-ops/1\"\n".to_string(),
        });
    }

    let bytes = read(&path)?;
    let raw_toml = String::from_utf8_lossy(&bytes).into_owned();
    let parsed = match parse_patches(&bytes) {
        Ok(pm) => pm,
        Err(e) => {
            return Ok(PatchesCheckReport {
                present: true,
                valid: false,
                parse_error: Some(e.to_string()),
                typed_op_count: 0,
                raw_cut_count: 0,
                dump_checked: dump_dir.is_some(),
                matched_count: 0,
                failed_count: 1,
                items: Vec::new(),
                raw_toml,
            });
        }
    };

    let mut cache = HashMap::new();
    let mut items = Vec::with_capacity(parsed.ops.len() + parsed.raw_cuts.len());
    for op in &parsed.ops {
        items.push(verify_entry_against_dump(
            RuleTarget {
                id: op.id.clone(),
                kind: "op",
                op_name: op_label(&op.op).to_string(),
                module: op.module.clone(),
                site: op.site.as_ref(),
                expect: op.expect.as_deref(),
            },
            dump_dir,
            &mut cache,
        ));
    }
    for cut in &parsed.raw_cuts {
        items.push(verify_entry_against_dump(
            RuleTarget {
                id: cut.id.clone(),
                kind: "raw_cut",
                op_name: cut.reason.clone(),
                module: cut.module.clone(),
                site: Some(&cut.site),
                expect: Some(&cut.expect),
            },
            dump_dir,
            &mut cache,
        ));
    }

    let matched_count = items.iter().filter(|i| i.status == "ok").count();
    let failed_count = items
        .iter()
        .filter(|i| {
            matches!(
                i.status.as_str(),
                "expect_mismatch" | "pattern_not_found" | "pattern_ambiguous" | "out_of_bounds" | "module_missing"
            )
        })
        .count();

    Ok(PatchesCheckReport {
        present: true,
        valid: failed_count == 0,
        parse_error: None,
        typed_op_count: parsed.ops.len(),
        raw_cut_count: parsed.raw_cuts.len(),
        dump_checked: dump_dir.is_some(),
        matched_count,
        failed_count,
        items,
        raw_toml,
    })
}

/// Validates and atomically writes `profile/patches.toml` (`patch-ops/1`), then checks against `dump_dir`.
pub fn save_patches_toml(project_dir: &Path, toml_text: &str, dump_dir: Option<&Path>) -> Result<PatchesCheckReport> {
    let _project = load_project(project_dir)?;
    let mut normalized = toml_text.replace("\r\n", "\n");
    if !normalized.ends_with('\n') {
        normalized.push('\n');
    }
    parse_patches(normalized.as_bytes()).map_err(|e| Error::Value(e.to_string()))?;
    let path = project_dir.join("profile").join("patches.toml");
    write_atomic(&path, normalized.as_bytes())?;
    load_and_check_patches(project_dir, dump_dir)
}

/// Applies a dotted key update (for example `memory.mem_mode` or `policies.host.spin_budget_us`)
/// to a loaded [`RuntimeConfigDoc`].
pub fn set_runtime_doc_key(doc: &mut RuntimeConfigDoc, key_path: &str, value: &str) -> Result<()> {
    let clear_opt = value.is_empty() || value.eq_ignore_ascii_case("none");
    let set_map = |map: &mut BTreeMap<String, String>, k: &str, v: &str| -> Result<()> {
        let trimmed = k.trim();
        if trimmed.is_empty() {
            return Err(Error::Value("key name cannot be empty".into()));
        }
        if v.is_empty() || v.eq_ignore_ascii_case("none") {
            map.remove(trimmed);
        } else {
            map.insert(trimmed.to_string(), v.to_string());
        }
        Ok(())
    };
    match key_path {
        "engine.family" | "engine_family" => {
            if !ENGINE_FAMILIES.contains(&value) {
                return Err(Error::Value(format!(
                    "invalid engine family {value:?} (expected one of: {})",
                    ENGINE_FAMILIES.join(", ")
                )));
            }
            doc.engine_family = value.to_string();
        }
        "engine.preset" | "engine_preset" => {
            doc.engine_preset = if clear_opt { None } else { Some(value.to_string()) };
        }
        "memory.mem_mode" | "mem_mode" => {
            if !clear_opt && !MEM_MODES.contains(&value) {
                return Err(Error::Value(format!(
                    "invalid mem_mode {value:?} (expected one of: {})",
                    MEM_MODES.join(", ")
                )));
            }
            doc.mem_mode = if clear_opt { None } else { Some(value.to_string()) };
        }
        "memory.app_pool_bytes" | "app_pool_bytes" => {
            doc.app_pool_bytes = if clear_opt {
                None
            } else {
                Some(
                    value
                        .parse::<u64>()
                        .map_err(|_| Error::Value(format!("invalid integer {value:?} for app_pool_bytes")))?,
                )
            };
        }
        "memory.heap_size_bytes" | "heap_size_bytes" => {
            doc.heap_size_bytes = if clear_opt {
                None
            } else {
                Some(
                    value
                        .parse::<u64>()
                        .map_err(|_| Error::Value(format!("invalid integer {value:?} for heap_size_bytes")))?,
                )
            };
        }
        "memory.stack_size_kb" | "stack_size_kb" => {
            doc.stack_size_kb = if clear_opt {
                None
            } else {
                Some(
                    value
                        .parse::<u32>()
                        .map_err(|_| Error::Value(format!("invalid integer {value:?} for stack_size_kb")))?,
                )
            };
        }
        "policies.host.spin_budget_us" | "spin_budget_us" => {
            doc.spin_budget_us = if clear_opt {
                None
            } else {
                Some(
                    value
                        .parse::<u32>()
                        .map_err(|_| Error::Value(format!("invalid integer {value:?} for spin_budget_us")))?,
                )
            };
        }
        "abi.engine_baseline" | "targets.peanuts.engine_baseline" | "engine_baseline" => {
            doc.engine_baseline = if clear_opt {
                None
            } else {
                let n = value
                    .parse::<u32>()
                    .map_err(|_| Error::Value(format!("invalid integer {value:?} for engine_baseline")))?;
                if n == 0 {
                    return Err(Error::Value("engine_baseline must be >= 1".into()));
                }
                Some(n)
            };
        }
        _ => {
            if let Some(k) = key_path.strip_prefix("policies.gpu.") {
                set_map(&mut doc.policies_gpu, k, value)?;
            } else if let Some(k) = key_path.strip_prefix("policies.nvn.") {
                set_map(&mut doc.policies_nvn, k, value)?;
            } else if let Some(k) = key_path.strip_prefix("policies.host.") {
                set_map(&mut doc.policies_host, k, value)?;
            } else if let Some(k) = key_path.strip_prefix("policies.power.") {
                set_map(&mut doc.policies_power, k, value)?;
            } else if let Some(k) = key_path.strip_prefix("legacy_env.") {
                set_map(&mut doc.legacy_env, k, value)?;
            } else if let Some(rest) = key_path.strip_prefix("driver_overrides.") {
                let Some((backend, k)) = rest.split_once('.') else {
                    return Err(Error::Value(format!(
                        "driver_overrides key must have form driver_overrides.<backend>.<key>, got {key_path:?}"
                    )));
                };
                if backend.trim().is_empty() || k.trim().is_empty() {
                    return Err(Error::Value(format!("invalid key {key_path:?}")));
                }
                let map = doc.driver_overrides.entry(backend.trim().to_string()).or_default();
                set_map(map, k, value)?;
            } else {
                return Err(Error::Value(format!(
                    "unknown profile key {key_path:?} (expected engine.*, memory.*, policies.<gpu|nvn|host|power>.*, driver_overrides.<backend>.*, legacy_env.*, or engine_baseline)"
                )));
            }
        }
    }
    Ok(())
}

/// Appends one typed `[[op]]` block to `profile/patches.toml`, validates it, and checks optional `dump_dir`.
#[allow(clippy::too_many_arguments)]
pub fn append_patch_op(
    project_dir: &Path,
    op_name: &str,
    offset_raw: &str,
    bytes_raw: &str,
    module_name: &str,
    expect_raw: Option<&str>,
    op_id: Option<&str>,
    dump_dir: Option<&Path>,
) -> Result<PatchesCheckReport> {
    const VALID_OPS: [&str; 11] = [
        "nop",
        "ret_const",
        "mov_imm",
        "fmov_const",
        "branch_skip",
        "fps_interval",
        "fps_step",
        "aspect_float",
        "drs_bound",
        "obs_anchor",
        "engine_rule",
    ];
    if !VALID_OPS.contains(&op_name) {
        return Err(Error::Value(format!(
            "unknown patch-ops/1 operation {op_name:?} (expected one of: {})",
            VALID_OPS.join(", ")
        )));
    }
    let trimmed_off = offset_raw.trim();
    let off_hex = trimmed_off.strip_prefix("0x").or_else(|| trimmed_off.strip_prefix("0X")).unwrap_or(trimmed_off);
    let offset =
        u64::from_str_radix(off_hex, 16).map_err(|_| Error::Value(format!("invalid hex offset {offset_raw:?}")))?;
    let parse_hex_bytes = |raw: &str, field: &str| -> Result<Vec<u8>> {
        let cleaned: String = raw.chars().filter(|c| !c.is_ascii_whitespace() && *c != '_').collect();
        if cleaned.is_empty() || cleaned.len() % 2 != 0 || !cleaned.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::Value(format!("invalid hex byte string {raw:?} for {field}")));
        }
        (0..cleaned.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&cleaned[i..i + 2], 16).map_err(|_| Error::Value("invalid hex".into())))
            .collect()
    };
    let patch_bytes = parse_hex_bytes(bytes_raw, "bytes")?;
    let expect_bytes = match expect_raw {
        Some(raw) => parse_hex_bytes(raw, "expect")?,
        None => vec![0u8; if patch_bytes.len() % 4 == 0 { patch_bytes.len() } else { 4 }],
    };
    let fmt_hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ");

    let _project = load_project(project_dir)?;
    let profile_dir = project_dir.join("profile");
    std::fs::create_dir_all(&profile_dir).map_err(|e| io_error(&profile_dir, &e))?;
    let patches_path = profile_dir.join("patches.toml");
    let mut doc = if patches_path.is_file() {
        mncf::decode(&read(&patches_path)?)?
    } else {
        "format = \"patch-ops/1\"\n".to_string()
    };
    while doc.ends_with("\n\n") {
        doc.pop();
    }
    if !doc.ends_with('\n') {
        doc.push('\n');
    }
    doc.push('\n');

    let mut block = String::from("[[op]]\n");
    if let Some(id) = op_id.map(str::trim).filter(|s| !s.is_empty()) {
        block.push_str(&format!("id = {}\n", toml_string(id)));
    }
    block.push_str(&format!("op = {}\n", toml_string(op_name)));
    block.push_str(&format!("module = {}\n", toml_string(module_name.trim())));
    block.push_str(&format!("site = 0x{offset:X}\n"));
    block.push_str(&format!("expect = {}\n", toml_string(&fmt_hex(&expect_bytes))));
    block.push_str(&format!("bytes = {}\n", toml_string(&fmt_hex(&patch_bytes))));
    match op_name {
        "nop" => block.push_str(&format!("count = {}\n", (expect_bytes.len() / 4).clamp(1, 8))),
        "ret_const" => block.push_str("value = 1\n"),
        "mov_imm" => {
            block.push_str("reg = \"w0\"\n");
            block.push_str("value = 1\n");
        }
        "fmov_const" => {
            block.push_str("reg = \"s0\"\n");
            block.push_str("value = 1.0\n");
        }
        "branch_skip" => block.push_str("delta_insns = 1\n"),
        "fps_interval" => block.push_str("mode = \"from_target_fps\"\n"),
        "fps_step" => {
            block.push_str("step_kind = \"dt_clamp\"\n");
            block.push_str("target_fps = 60\n");
        }
        "aspect_float" => block.push_str("formula = \"ratio\"\n"),
        "drs_bound" => {
            block.push_str("min_scale = 0.5\n");
            block.push_str("max_scale = 1.0\n");
        }
        "obs_anchor" => block.push_str("name = \"game.frame.present\"\n"),
        "engine_rule" => {
            block.push_str("rule_name = \"default\"\n");
            block.push_str("expected_count = 1\n");
        }
        _ => {}
    }
    doc.push_str(&block);
    save_patches_toml(project_dir, &doc, dump_dir)
}

/// Compiles `profile/runtime.toml` (`pnk-runtime/1`) into a CRC-verified `profile.bin` blob and optionally
/// writes it atomically to `output_path`.
pub fn compile_runtime_profile(project_dir: &Path, output_path: Option<&Path>) -> Result<CompileProfileReport> {
    let project = load_project(project_dir)?;
    let rt_path = project_dir.join("profile").join("runtime.toml");
    let bytes = read(&rt_path)?;
    let config = parse_runtime_config(&bytes)?;
    let mut profile = parse_runtime_toml(&bytes)?;
    if profile.metadata.title_id.is_empty() {
        profile.metadata.title_id = project.title_id;
    }
    if profile.metadata.name.is_empty() {
        profile.metadata.name = project.name;
    }
    let engine_baseline = project.peanuts.as_ref().and_then(|p| p.engine_baseline).unwrap_or(0);
    let bin = compile_profile_bin(&profile, engine_baseline);
    let hdr = verify_profile_bin(&bin).map_err(|e| Error::Value(e.to_string()))?;

    let mut written = false;
    if let Some(out) = output_path {
        if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
        }
        write_atomic(out, &bin)?;
        written = true;
    }

    let magic = format!("{}\\x{:02X}", String::from_utf8_lossy(&bin[..7]), bin[7]);
    let mem_mode = config.memory.mem_mode.unwrap_or_else(|| "standard".to_string());
    let spin_budget_us = config.spin_budget_us.unwrap_or_else(|| u32::from(profile.policies.host.spin_budget_us));

    Ok(CompileProfileReport {
        ok: true,
        runtime_path: rt_path.display().to_string(),
        output_path: output_path.map(|p| p.display().to_string()),
        written,
        byte_len: bin.len(),
        sha256: mncf::signature::sha256_hex(&bin),
        magic,
        format_version: hdr.version,
        engine_family: config.engine_family,
        mem_mode,
        spin_budget_us,
        driver_override_count: config.driver_overrides.len(),
        legacy_env_count: config.legacy_env.len(),
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::project::{init_from_dump, ProjectInitOptions};

    use super::*;

    fn synthetic_nso_with_code(code: &[u8]) -> Vec<u8> {
        let mut buf = vec![0u8; 0x100 + code.len()];
        buf[0..4].copy_from_slice(b"NSO0");
        // .text file_off = 0x100, mem_off = 0, size = code.len()
        buf[0x10..0x14].copy_from_slice(&0x100u32.to_le_bytes());
        buf[0x18..0x1C].copy_from_slice(&(code.len() as u32).to_le_bytes());
        // .rodata and .data empty at end in memory too so total image covers .text
        let end = 0x100 + code.len();
        buf[0x20..0x24].copy_from_slice(&(end as u32).to_le_bytes());
        buf[0x24..0x28].copy_from_slice(&(code.len() as u32).to_le_bytes());
        buf[0x30..0x34].copy_from_slice(&(end as u32).to_le_bytes());
        buf[0x34..0x38].copy_from_slice(&(code.len() as u32).to_le_bytes());
        // Build ID at 0x40
        buf[0x40..0x50].copy_from_slice(&[
            0xA1, 0xB2, 0xC3, 0xD4, 0xE5, 0xF6, 0x07, 0x18, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF, 0x00,
        ]);
        buf[0x100..].copy_from_slice(code);
        buf
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mistel-profile-edit-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn runtime_profile_roundtrips_with_baseline_and_holds() {
        let root = temp_dir("runtime");
        let dump = root.join("dump").join("0100000000ABC000");
        std::fs::create_dir_all(dump.join("exefs")).unwrap();
        std::fs::create_dir_all(dump.join("romfs")).unwrap();
        std::fs::write(dump.join("exefs").join("main"), synthetic_nso_with_code(&[0; 0x40])).unwrap();

        let proj = root.join("proj");
        init_from_dump(&dump, &proj, &ProjectInitOptions::default()).unwrap();

        let initial = load_runtime_profile(&proj).unwrap();
        assert!(!initial.present);

        let mut policies_gpu = BTreeMap::new();
        policies_gpu.insert("tex_residency".to_string(), "balanced".to_string());
        let mut turnip = BTreeMap::new();
        turnip.insert("pso_prewarm".to_string(), "true".to_string());
        let mut driver_overrides = BTreeMap::new();
        driver_overrides.insert("turnip".to_string(), turnip);

        let doc = RuntimeConfigDoc {
            present: true,
            engine_family: "ue4".to_string(),
            engine_preset: Some("ue4_lean_v1".to_string()),
            mem_mode: Some("standard".to_string()),
            app_pool_bytes: None,
            heap_size_bytes: None,
            stack_size_kb: None,
            spin_budget_us: Some(500),
            policies_gpu,
            policies_nvn: BTreeMap::new(),
            policies_host: BTreeMap::new(),
            policies_power: BTreeMap::new(),
            driver_overrides,
            legacy_env: BTreeMap::new(),
            engine_baseline: Some(4),
            engine_holds: vec![EngineHoldSpec { gate: "audio_pacing".into(), reason: "Wait for tick".into() }],
        };

        let saved = save_runtime_profile(&proj, &doc).unwrap();
        assert!(saved.ok && saved.manifest_updated);
        assert!(!std::fs::read(proj.join("profile").join("runtime.toml")).unwrap().contains(&b'\r'));

        let reloaded = load_runtime_profile(&proj).unwrap();
        assert!(reloaded.present);
        assert_eq!(reloaded.engine_preset.as_deref(), Some("ue4_lean_v1"));
        assert_eq!(reloaded.mem_mode.as_deref(), Some("standard"));
        assert_eq!(reloaded.spin_budget_us, Some(500));
        assert_eq!(reloaded.engine_baseline, Some(4));
        assert_eq!(reloaded.engine_holds.len(), 1);
        assert_eq!(reloaded.driver_overrides["turnip"]["pso_prewarm"], "true");

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn runtime_toml_keeps_the_app_types_and_refuses_what_the_app_refuses() {
        let mut doc = RuntimeConfigDoc {
            present: true,
            engine_family: "ue4".to_string(),
            spin_budget_us: Some(500),
            ..RuntimeConfigDoc::default()
        };
        doc.policies_gpu.insert("tex_residency".into(), "1".into());
        doc.policies_gpu.insert("render_cond".into(), "false".into());
        doc.policies_gpu.insert("tex_soft_mips".into(), "3".into());
        doc.policies_gpu.insert("custom_knob".into(), "2".into());
        let text = format_runtime_toml(&doc).unwrap();
        for line in ["tex_residency = \"1\"\n", "render_cond = false\n", "tex_soft_mips = 3\n", "custom_knob = 2\n"] {
            assert!(text.contains(line), "{line:?} missing in:\n{text}");
        }
        // A loaded file holds spin_budget_us in the host table too; saving it again writes it once.
        let reloaded = from_pnk_runtime(&parse_runtime_config(text.as_bytes()).unwrap(), None, Vec::new());
        assert_eq!(format_runtime_toml(&reloaded).unwrap(), text);
        // Clearing the field clears the key, also when the loaded host table still holds it.
        let cleared = RuntimeConfigDoc { spin_budget_us: None, ..reloaded };
        assert!(!format_runtime_toml(&cleared).unwrap().contains("spin_budget_us"));
        // Override values stay text: "1.50" is not turned into the number 1.5.
        let mut overrides = doc.clone();
        overrides.driver_overrides.insert("turnip".into(), BTreeMap::from([("lod_bias".into(), "1.50".into())]));
        assert!(format_runtime_toml(&overrides).unwrap().contains("lod_bias = \"1.50\"\n"));

        for (key, value, message) in [
            ("render_cond", "off", "policies.gpu.render_cond must be true or false"),
            ("tex_soft_mips", "many", "policies.gpu.tex_soft_mips must be a whole number"),
            ("tex_soft_mips", "300", "the Peanuts app would refuse this runtime profile"),
        ] {
            let mut bad = doc.clone();
            bad.policies_gpu.insert(key.into(), value.into());
            let err = format_runtime_toml(&bad).unwrap_err().to_string();
            assert!(err.contains(message), "{key} = {value}: {err}");
        }
        let mut bad = doc.clone();
        bad.spin_budget_us = Some(70_000);
        let err = format_runtime_toml(&bad).unwrap_err().to_string();
        assert!(err.contains("the Peanuts app would refuse this runtime profile"), "{err}");
    }

    #[test]
    fn saving_keeps_what_the_editor_does_not_show() {
        let root = temp_dir("keep-sections");
        let proj = root.join("proj");
        let opts = ProjectInitOptions {
            title_id: Some("0100000000ABC000".into()),
            targets: vec!["peanuts".into()],
            ..ProjectInitOptions::default()
        };
        crate::project::init_blank(&proj, &opts).unwrap();
        let original = r#"format = "pnk-runtime/1"
# Tuned on a test handheld.

[engine]
family = "ue4"
preset = "ue4_lean_v1" # in step with the packer

[memory]
mem_reserve = 0x100000000
mem_mode = "standard"

[pacing]
fps_limit = 60
fps_modes = [30, 60]

[display_defaults]
screen_mode = "native_fill"
avc_low_latency = false

[metadata]
title_id = "0100000000ABC000"
builds = ["1.0.0"]

[[options]]
id = "fps60"
label = "60 FPS"
description = "Unlocks 60 FPS."
default = true

[[driver_rules]]
recommend = "turnip"
[driver_rules.when]
any = true

[policies.gpu]
# The app reads tex_residency as text.
tex_residency = "1"
render_cond = false
custom_knob = "2"

[policies.host]
spin_budget_us = 0x20

[driver_overrides.turnip]
pso_prewarm = true

[legacy_env]
EXAMPLE_FLAG = 1
"#;
        let rt_path = proj.join("profile").join("runtime.toml");
        std::fs::write(&rt_path, original).unwrap();

        // One value changed in the editor: only that line changes.
        let mut doc = load_runtime_profile(&proj).unwrap();
        doc.policies_gpu.insert("render_cond".into(), "true".into());
        save_runtime_profile(&proj, &doc).unwrap();
        let saved = std::fs::read_to_string(&rt_path).unwrap();
        assert_eq!(saved, original.replace("render_cond = false", "render_cond = true"));
        let typed = parse_runtime_toml(saved.as_bytes()).unwrap();
        assert!(typed.policies.gpu.render_cond);
        assert_eq!(typed.pacing.fps_modes, vec![30, 60]);
        assert_eq!(typed.options.len(), 1);
        assert_eq!(typed.driver_rules.len(), 1);

        // Keys and tables the editor removes go; the rest stays.
        let mut doc = load_runtime_profile(&proj).unwrap();
        doc.spin_budget_us = None;
        doc.policies_host.clear();
        doc.driver_overrides.clear();
        doc.mem_mode = None;
        save_runtime_profile(&proj, &doc).unwrap();
        let saved = std::fs::read_to_string(&rt_path).unwrap();
        for gone in ["spin_budget_us", "[policies.host]", "[driver_overrides.turnip]", "mem_mode"] {
            assert!(!saved.contains(gone), "{gone} still in:\n{saved}");
        }
        for kept in [
            "# Tuned on a test handheld.",
            "# in step with the packer",
            "mem_reserve = 0x100000000",
            "[pacing]",
            "[display_defaults]",
            "[metadata]",
            "[[options]]",
            "[driver_rules.when]",
            "# The app reads",
            "EXAMPLE_FLAG = 1",
        ] {
            assert!(saved.contains(kept), "{kept} missing in:\n{saved}");
        }
        parse_runtime_toml(saved.as_bytes()).unwrap();

        // Tables the file lacks are added under their own headers.
        let mut doc = load_runtime_profile(&proj).unwrap();
        doc.spin_budget_us = Some(40);
        doc.policies_nvn.insert("dirty_block_kb".into(), "64".into());
        save_runtime_profile(&proj, &doc).unwrap();
        let saved = std::fs::read_to_string(&rt_path).unwrap();
        assert!(saved.starts_with("format = \"pnk-runtime/1\"\n"), "{saved}");
        assert!(saved.contains("[policies.host]\nspin_budget_us = 40\n"), "{saved}");
        assert!(saved.contains("[policies.nvn]\ndirty_block_kb = 64\n"), "{saved}");
        assert!(!saved.contains("[policies]\n"), "{saved}");
        let typed = parse_runtime_toml(saved.as_bytes()).unwrap();
        assert_eq!((typed.policies.host.spin_budget_us, typed.policies.nvn.dirty_block_kb), (40, 64));

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn patches_checker_verifies_offset_pattern_and_mismatch_and_refuses_bad_save() {
        let root = temp_dir("patches");
        let dump = root.join("dump").join("0100000000ABC000");
        std::fs::create_dir_all(dump.join("exefs")).unwrap();
        std::fs::create_dir_all(dump.join("romfs")).unwrap();
        // Bytes at 0x00: 1F 20 03 D5 | at 0x10: AA BB CC DD
        let mut code = vec![0u8; 0x40];
        code[0x00..0x04].copy_from_slice(&[0x1F, 0x20, 0x03, 0xD5]);
        code[0x10..0x14].copy_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD]);
        std::fs::write(dump.join("exefs").join("main"), synthetic_nso_with_code(&code)).unwrap();

        let proj = root.join("proj");
        init_from_dump(&dump, &proj, &ProjectInitOptions::default()).unwrap();

        let good_toml = r#"format = "patch-ops/1"

[[op]]
id = "ok-offset"
op = "fps_interval"
site = 0x0
expect = "1F 20 03 D5"
mode = "from_target_fps"

[[op]]
id = "ok-pattern"
op = "nop"
site = { find = "AA ?? CC DD", offset = 0, section = "code" }
count = 1
expect = "AA BB CC DD"

[[op]]
id = "bad-expect"
op = "nop"
site = 0x10
count = 1
expect = "00 00 00 00"
"#;
        let rep = save_patches_toml(&proj, good_toml, Some(&dump)).unwrap();
        assert!(rep.present);
        assert!(!rep.valid);
        assert_eq!(rep.matched_count, 2);
        assert_eq!(rep.failed_count, 1);
        assert_eq!(rep.items[0].status, "ok");
        assert_eq!(rep.items[1].status, "ok");
        assert_eq!(rep.items[1].resolved_offset, Some(0x10));
        assert_eq!(rep.items[2].status, "expect_mismatch");

        let before = std::fs::read_to_string(proj.join("profile").join("patches.toml")).unwrap();
        assert!(save_patches_toml(&proj, "not valid toml [\n", Some(&dump)).is_err());
        assert_eq!(std::fs::read_to_string(proj.join("profile").join("patches.toml")).unwrap(), before);

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn compile_runtime_profile_previews_and_writes_verified_profile_bin() {
        let root = temp_dir("compile-profile");
        let dump = root.join("dump").join("0100000000ABC000");
        std::fs::create_dir_all(dump.join("exefs")).unwrap();
        std::fs::create_dir_all(dump.join("romfs")).unwrap();
        std::fs::write(dump.join("exefs").join("main"), synthetic_nso_with_code(&[0; 0x40])).unwrap();

        let proj = root.join("proj");
        init_from_dump(&dump, &proj, &ProjectInitOptions::default()).unwrap();

        let mut turnip = BTreeMap::new();
        turnip.insert("pso_prewarm".to_string(), "true".to_string());
        let mut driver_overrides = BTreeMap::new();
        driver_overrides.insert("turnip".to_string(), turnip);
        let mut legacy_env = BTreeMap::new();
        legacy_env.insert("DM_OLD_FLAG".to_string(), "1".to_string());

        let doc = RuntimeConfigDoc {
            present: true,
            engine_family: "ue4".to_string(),
            engine_preset: Some("ue4_lean_v1".to_string()),
            mem_mode: Some("large_pool".to_string()),
            app_pool_bytes: Some(2_147_483_648),
            heap_size_bytes: None,
            stack_size_kb: Some(256),
            spin_budget_us: Some(45),
            policies_gpu: BTreeMap::new(),
            policies_nvn: BTreeMap::new(),
            policies_host: BTreeMap::new(),
            policies_power: BTreeMap::new(),
            driver_overrides,
            legacy_env,
            engine_baseline: Some(4),
            engine_holds: Vec::new(),
        };
        save_runtime_profile(&proj, &doc).unwrap();

        let preview = compile_runtime_profile(&proj, None).unwrap();
        assert!(preview.ok);
        assert!(!preview.written);
        assert!(preview.output_path.is_none());
        assert_eq!(preview.magic, "PNKPROF\\x01");
        assert_eq!(preview.format_version, 1);
        assert_eq!(preview.engine_family, "ue4");
        assert_eq!(preview.mem_mode, "large_pool");
        assert_eq!(preview.spin_budget_us, 45);
        assert_eq!(preview.driver_override_count, 1);
        assert_eq!(preview.legacy_env_count, 1);
        assert!(preview.byte_len >= 94);

        let bin_out = root.join("out").join("profile.bin");
        let written = compile_runtime_profile(&proj, Some(&bin_out)).unwrap();
        assert!(written.ok && written.written);
        assert_eq!(written.sha256, preview.sha256);
        let raw_bin = std::fs::read(&bin_out).unwrap();
        let hdr = verify_profile_bin(&raw_bin).unwrap();
        assert_eq!(hdr.version, 1);
        assert_eq!(hdr.engine_baseline, 4);
        assert_eq!(hdr.title_id, "0100000000ABC000");
        assert_eq!(hdr.engine_preset, "ue4_lean_v1");

        std::fs::remove_dir_all(&root).unwrap();
    }
}
