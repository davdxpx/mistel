//! Checks a parsed file against the spec and builds the model.
//!
//! Problems outside a cheat make the whole file unusable (MncfError) or, for keys the spec does not define, a
//! warning. Problems inside a cheat turn only that cheat off: its `problem` becomes `unknown-key:<key>`,
//! `extension-missing:<name>` or `invalid:<key>`, where <key> is the key's path from the cheat with its parts joined
//! by dots.

use std::collections::HashSet;

use crate::encode;
use crate::model::*;
use crate::platforms::{is_py_space, Platform};
use crate::scalar::*;
use crate::update;
use crate::value::{Num, Table, Value};

pub const KNOWN_EXTENSIONS: [&str; 2] = ["raw/1", "arm64-imm/1"];

const FILE_KEYS: [&str; 18] = [
    "format",
    "name",
    "id",
    "authors",
    "about",
    "file_version",
    "language",
    "origin",
    "extensions",
    "signers",
    "update",
    "changes",
    "game",
    "builds",
    "cheat",
    "choices",
    "preset",
    "i18n",
];
const RUNS: [&str; 5] = ["on", "once", "action", "timed", "monitor"];
pub const OPS: [&str; 10] = ["==", "!=", "<", "<=", ">", ">=", "&", "!&", "between", "changed"];
const SECTIONS: [&str; 3] = ["code", "rodata", "data"];

/// The key tree of a cheat, for finding keys the spec does not define.
#[derive(Clone, Copy)]
enum Tree {
    Leaf,
    Table(&'static [(&'static str, Tree)]),
    Array(&'static [(&'static str, Tree)]),
    Map(&'static [(&'static str, Tree)]),
}

use Tree::Leaf;

const LOC: &[(&str, Tree)] = &[
    ("module", Leaf),
    ("offset", Leaf),
    ("offsets", Leaf),
    ("find", Leaf),
    ("section", Leaf),
    ("region", Leaf),
    ("address", Leaf),
    ("path", Leaf),
];
const VALUE: &[(&str, Tree)] = &[
    ("type", Leaf),
    ("min", Leaf),
    ("max", Leaf),
    ("step", Leaf),
    ("default", Leaf),
    ("unit", Leaf),
    ("display", Leaf),
    ("choices", Leaf),
    ("flags", Leaf),
];
const PATCH: &[(&str, Tree)] = &[
    ("at", Tree::Table(LOC)),
    ("expect", Leaf),
    ("bytes", Leaf),
    ("asm", Tree::Table(&[("expect", Leaf), ("bytes", Leaf)])),
    ("encode", Tree::Table(&[("insn", Leaf), ("width", Leaf), ("rd", Leaf), ("value", Leaf)])),
];
const WRITE: &[(&str, Tree)] = &[("at", Tree::Table(LOC)), ("type", Leaf), ("value", Leaf), ("expect", Leaf)];
const OVERRIDE: &[(&str, Tree)] =
    &[("function", Tree::Table(LOC)), ("action", Leaf), ("value", Leaf), ("expect", Leaf)];
const READ: &[(&str, Tree)] = &[("at", Tree::Table(LOC)), ("type", Leaf), ("label", Leaf)];
const WHEN: &[(&str, Tree)] = &[
    ("at", Tree::Table(LOC)),
    ("type", Leaf),
    ("op", Leaf),
    ("value", Tree::Table(&[("at", Tree::Table(LOC)), ("type", Leaf)])),
];
const RAW: &[(&str, Tree)] = &[("syntax", Leaf), ("build", Leaf), ("code", Leaf)];
const CHEAT_TREE: &[(&str, Tree)] = &[
    ("id", Leaf),
    ("name", Leaf),
    ("about", Leaf),
    ("group", Leaf),
    ("tags", Leaf),
    ("default", Leaf),
    ("master", Leaf),
    ("run", Leaf),
    ("duration", Leaf),
    ("hold", Leaf),
    ("toggle", Leaf),
    ("press", Leaf),
    ("requires", Leaf),
    ("excludes", Leaf),
    ("radio", Leaf),
    ("match", Leaf),
    ("trigger", Leaf),
    ("interval", Leaf),
    ("values", Tree::Map(VALUE)),
    ("patch", Tree::Array(PATCH)),
    ("write", Tree::Array(WRITE)),
    ("override", Tree::Array(OVERRIDE)),
    ("read", Tree::Array(READ)),
    ("when", Tree::Array(WHEN)),
    ("raw", Tree::Array(RAW)),
];

fn extension_key(path: &[String]) -> Option<&'static str> {
    match path {
        [a] if a == "raw" => Some("raw/1"),
        [a, b] if a == "patch" && b == "encode" => Some("arm64-imm/1"),
        _ => None,
    }
}

/// A rule broken inside a cheat: the reason.
type Problem = String;
type P<T> = Result<T, Problem>;

fn invalid(path: &str) -> Problem {
    if path.is_empty() {
        "invalid".into()
    } else {
        format!("invalid:{}", path)
    }
}

fn err<T>(code: impl Into<String>, message: impl Into<String>) -> Result<T, MncfError> {
    Err(MncfError::new(code, message))
}

/// Python's `str.split()`: runs of white space separate the words.
pub fn py_split(s: &str) -> Vec<&str> {
    s.split(is_py_space).filter(|w| !w.is_empty()).collect()
}

/// Python's `str.strip()`.
pub fn py_strip(s: &str) -> &str {
    s.trim_matches(is_py_space)
}

/// The checked parts of a parsed file, as a file without its bytes and signature.
pub struct Parts {
    pub doc: Table,
    pub name: String,
    pub platform: &'static Platform,
    pub game_id: String,
    pub game_name: Option<String>,
    pub authors: Vec<String>,
    pub about: Option<String>,
    pub file_version: Option<String>,
    pub language: Option<String>,
    pub id: Option<String>,
    pub signers: Vec<[u8; 32]>,
    pub update: Option<update::Update>,
    pub changes: Vec<update::Release>,
    pub origin: Option<Table>,
    pub required: Vec<String>,
    pub optional: Vec<String>,
    pub builds: Vec<Build>,
    pub choices: Vec<(String, ChoiceList)>,
    pub cheats: Vec<Cheat>,
    pub presets: Vec<Preset>,
    pub i18n: Table,
    pub warnings: Vec<String>,
}

/// The checked parts of a parsed file. Raises MncfError.
pub fn build_file(doc: Table) -> Result<Parts, MncfError> {
    if doc.first_key() != Some("format") {
        return err("format", "`format` must be the first key of the file");
    }
    if doc.get("format").and_then(Value::as_str) != Some("mncf/1") {
        return err("format", "the format is not \"mncf/1\", this reader reads \"mncf/1\"");
    }
    let mut warnings: Vec<String> =
        doc.keys().filter(|k| !FILE_KEYS.contains(k)).map(|k| format!("unknown-key:{}", k)).collect();

    let name = req_str(&doc, "name")?;
    let opt = |key: &str| -> Result<Option<String>, MncfError> {
        if doc.contains_key(key) {
            Ok(Some(req_str(&doc, key)?))
        } else {
            Ok(None)
        }
    };
    let about = opt("about")?;
    let file_version = opt("file_version")?;
    let language = opt("language")?;
    let authors = match doc.get("authors") {
        Some(v) => str_list(v, "authors")?,
        None => Vec::new(),
    };
    let signers = update::read_signers(&doc, &mut warnings);
    let keys = update::read_keys(&doc, &mut warnings, &update::is_cheat_id_item);

    let mut origin = None;
    if let Some(o) = doc.get("origin") {
        let ok = o.as_table().is_some_and(|t| {
            t.get("format").is_some_and(|f| f.as_str().is_some())
                && ["name", "site"].iter().all(|k| t.get(k).is_none_or(|v| v.as_str().is_some()))
        });
        if !ok {
            return err(
                "schema:origin",
                "`origin` must be a table with a `format` string and maybe `name` and `site` strings",
            );
        }
        let t = o.as_table().expect("checked");
        for k in t.keys() {
            if !["format", "name", "site"].contains(&k) {
                warnings.push(format!("unknown-key:origin.{}", k));
            }
        }
        origin = Some(t.clone());
    }
    let (mut required, mut optional) = (Vec::new(), Vec::new());
    if let Some(ext) = doc.get("extensions") {
        let Some(ext) = ext.as_table() else { return err("schema:extensions", "`extensions` must be a table") };
        for k in ext.keys() {
            if k != "required" && k != "optional" {
                warnings.push(format!("unknown-key:extensions.{}", k));
            }
        }
        let empty = Value::Array(Vec::new());
        required = str_list(ext.get("required").unwrap_or(&empty), "extensions.required")?;
        optional = str_list(ext.get("optional").unwrap_or(&empty), "extensions.optional")?;
        for n in required.iter().chain(&optional) {
            if !is_extension(n) {
                return err("schema:extensions", format!("{:?} is not an extension name with its version", n));
            }
        }
    }

    let Some(game) = doc.get("game").and_then(Value::as_table) else {
        return err("schema:game", "the `game` table is missing");
    };
    for k in game.keys() {
        if !["platform", "id", "name"].contains(&k) {
            warnings.push(format!("unknown-key:game.{}", k));
        }
    }
    let Some(plat_name) = game.get("platform").and_then(Value::as_str) else {
        return err("schema:game.platform", "`game.platform` must be a string");
    };
    let Some(plat) = crate::platforms::platform(plat_name) else {
        return err("platform", format!("the platform {:?} is not in Appendix A", plat_name));
    };
    let game_id = match game.get("id").and_then(Value::as_str) {
        Some(g) if plat.valid_game_id(g) => g.to_string(),
        _ => return err("schema:game.id", format!("`game.id` is not a game ID of the {} platform", plat_name)),
    };
    let game_name = match game.get("name") {
        None => None,
        Some(Value::Str(s)) => Some(s.clone()),
        Some(_) => return err("schema:game.name", "`game.name` must be a string"),
    };

    let mut builds: Vec<Build> = Vec::new();
    let empty_table = Value::Table(Table::new());
    let Some(raw_builds) = doc.get("builds").unwrap_or(&empty_table).as_table() else {
        return err("schema:builds", "`builds` must be a table");
    };
    for (key, b) in raw_builds.iter() {
        let Some(b) = b.as_table().filter(|_| !key.is_empty()) else {
            return err("schema:builds", format!("build {:?} must be a table with a non-empty key", key));
        };
        for k in b.keys() {
            if k != "version" && k != "modules" {
                warnings.push(format!("unknown-key:builds.{}.{}", key, k));
            }
        }
        let Some(mods) = b.get("modules").and_then(Value::as_table).filter(|m| !m.is_empty()) else {
            return err("schema:builds", format!("build {:?} needs a `modules` table", key));
        };
        let mut modules = Vec::new();
        for (m, ident) in mods.iter() {
            if (!plat.modules.is_empty() && !plat.modules.contains(&m)) || m.is_empty() {
                return err(
                    "schema:builds",
                    format!("build {:?}: {:?} is not a module of the {} platform", key, m, plat_name),
                );
            }
            match ident.as_str() {
                Some(s) if plat.valid_module_id(s) => modules.push((m.to_string(), s.to_string())),
                _ => {
                    return err(
                        "schema:builds",
                        format!("build {:?}: the identity of {:?} is not a module identity of {}", key, m, plat_name),
                    )
                }
            }
        }
        let version = match b.get("version") {
            None => key.to_string(),
            Some(Value::Str(s)) => s.clone(),
            Some(_) => return err("schema:builds", format!("build {:?}: `version` must be a string", key)),
        };
        builds.push(Build { key: key.to_string(), version, modules });
    }

    let mut choices = Vec::new();
    let Some(raw_choices) = doc.get("choices").unwrap_or(&empty_table).as_table() else {
        return err("schema:choices", "`choices` must be a table");
    };
    for (name, table) in raw_choices.iter() {
        match choice_list(table) {
            Some(list) => choices.push((name.to_string(), list)),
            None => return err("schema:choices", format!("choice list {:?} must map whole numbers to names", name)),
        }
    }

    let raw_cheats = match doc.get("cheat") {
        Some(Value::Array(a)) if !a.is_empty() && a.iter().all(Value::is_table) => a,
        _ => return err("schema:cheat", "the file needs at least one [[cheat]]"),
    };
    let mut ids: Vec<String> = Vec::new();
    for (i, c) in raw_cheats.iter().enumerate() {
        let cid = match c.as_table().and_then(|t| t.get("id")).and_then(Value::as_str) {
            Some(s) if is_id(s) => s,
            _ => return err("schema:cheat.id", format!("cheat {} has no valid `id`", i + 1)),
        };
        if ids.iter().any(|x| x == cid) {
            return err(format!("duplicate-id:{}", cid), format!("two cheats have the id {:?}", cid));
        }
        ids.push(cid.to_string());
    }
    let listed: Vec<String> = required.iter().chain(&optional).cloned().collect();
    let ctx = Context {
        platform: plat,
        builds: &builds,
        choices: &choices,
        ids: ids.iter().cloned().collect(),
        unknown_listed: listed.iter().filter(|e| !KNOWN_EXTENSIONS.contains(&e.as_str())).cloned().collect(),
        listed,
    };
    let cheats: Vec<Cheat> = raw_cheats
        .iter()
        .enumerate()
        .map(|(i, c)| check_cheat(i, c.as_table().expect("checked").clone(), &ctx))
        .collect();

    let mut presets: Vec<Preset> = Vec::new();
    let empty_array = Value::Array(Vec::new());
    let Some(raw_presets) = doc.get("preset").unwrap_or(&empty_array).as_array() else {
        return err("schema:preset", "`preset` must be an array of tables");
    };
    for (i, p) in raw_presets.iter().enumerate() {
        match preset(p, &cheats, &presets) {
            Some(x) => presets.push(x),
            None => {
                let label = match p.as_table().and_then(|t| t.get("id")) {
                    Some(Value::Str(s)) => s.clone(),
                    _ => (i + 1).to_string(),
                };
                warnings.push(format!("preset:{}", label));
            }
        }
    }

    let i18n = match doc.get("i18n") {
        None => Table::new(),
        Some(Value::Table(t)) if t.values().all(Value::is_table) => t.clone(),
        Some(_) => {
            warnings.push("i18n".into());
            Table::new()
        }
    };
    Ok(Parts {
        name,
        platform: plat,
        game_id,
        game_name,
        authors,
        about,
        file_version,
        language,
        id: keys.id,
        signers,
        update: keys.update,
        changes: keys.changes,
        origin,
        required,
        optional,
        builds,
        choices,
        cheats,
        presets,
        i18n,
        warnings,
        doc,
    })
}

fn req_str(table: &Table, key: &str) -> Result<String, MncfError> {
    match table.get(key) {
        Some(Value::Str(s)) => Ok(s.clone()),
        _ => err(format!("schema:{}", key), format!("`{}` must be a string", key)),
    }
}

fn str_list(v: &Value, key: &str) -> Result<Vec<String>, MncfError> {
    v.str_list()
        .ok_or_else(|| MncfError::new(format!("schema:{}", key), format!("`{}` must be an array of strings", key)))
}

/// A key of a choice list: ^(-?)(?:0x([0-9A-Fa-f]{1,16})|([0-9]{1,20}))\Z as a number.
fn choice_key(k: &str) -> Option<i128> {
    let (neg, body) = match k.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, k),
    };
    let n = if let Some(h) = body.strip_prefix("0x") {
        if h.is_empty() || h.len() > 16 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        i128::from_str_radix(h, 16).ok()?
    } else {
        if body.is_empty() || body.len() > 20 || !body.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        body.parse::<i128>().ok()?
    };
    Some(if neg { -n } else { n })
}

/// A choice list: a table mapping whole numbers to names. A number given twice keeps its first place and its last
/// name, as a Python dict does.
pub fn choice_list(v: &Value) -> Option<ChoiceList> {
    let t = v.as_table().filter(|t| !t.is_empty())?;
    let mut out: ChoiceList = Vec::new();
    for (k, v) in t.iter() {
        let n = choice_key(k)?;
        let name = v.as_str()?.to_string();
        match out.iter_mut().find(|(m, _)| *m == n) {
            Some(slot) => slot.1 = name,
            None => out.push((n, name)),
        }
    }
    Some(out)
}

fn preset(p: &Value, cheats: &[Cheat], seen: &[Preset]) -> Option<Preset> {
    let p = p.as_table()?;
    let pid = p.get("id")?.as_str()?;
    let name = p.get("name").and_then(Value::as_str);
    if !is_id(pid) || seen.iter().any(|x| x.id == pid) || name.is_none() {
        return None;
    }
    let by_id = |id: &str| cheats.iter().find(|c| c.id == id);
    let ids = match p.get("cheats") {
        None => Vec::new(),
        Some(v) => {
            let list = v.str_list()?;
            if !list.iter().all(|x| by_id(x).is_some()) {
                return None;
            }
            list
        }
    };
    let empty = Table::new();
    let values = match p.get("values") {
        None => &empty,
        Some(v) => v.as_table()?,
    };
    let mut numbers = Vec::new();
    for (k, v) in values.iter() {
        let (cid, vid) = k.split_once('.').unwrap_or((k, ""));
        let spec = by_id(cid).and_then(|c| c.value(vid))?;
        let n = value_number(&spec.typ, v)?;
        if !in_spec(spec, n) {
            return None;
        }
        numbers.push((k.to_string(), n));
    }
    if p.keys().any(|k| !["id", "name", "cheats", "values"].contains(&k)) {
        return None;
    }
    Some(Preset { id: pid.to_string(), name: name.expect("checked").to_string(), cheats: ids, values: numbers })
}

// ---- one cheat

struct Context<'a> {
    platform: &'static Platform,
    builds: &'a [Build],
    choices: &'a [(String, ChoiceList)],
    ids: HashSet<String>,
    listed: Vec<String>,
    unknown_listed: Vec<String>,
}

impl Context<'_> {
    fn has_build(&self, key: &str) -> bool {
        self.builds.iter().any(|b| b.key == key)
    }
}

fn check_cheat(index: usize, table: Table, ctx: &Context) -> Cheat {
    let id = table.get("id").and_then(Value::as_str).expect("checked").to_string();
    let mut cheat = Cheat::new(index, &id, table.clone());
    let result = check_keys(&table, CHEAT_TREE, &mut Vec::new(), ctx).and_then(|_| fill_cheat(&mut cheat, &table, ctx));
    if let Err(p) = result {
        cheat.problem = Some(p);
    }
    cheat
}

fn check_keys(table: &Table, tree: &[(&str, Tree)], path: &mut Vec<String>, ctx: &Context) -> P<()> {
    for (key, value) in table.iter() {
        path.push(key.to_string());
        let ext = extension_key(path);
        let node = tree.iter().find(|(k, _)| *k == key).map(|(_, n)| *n);
        let missing_ext = ext.is_some_and(|e| !ctx.listed.iter().any(|x| x == e));
        let Some(node) = node.filter(|_| !missing_ext) else {
            if let Some(first) = ctx.unknown_listed.first() {
                return Err(format!("extension-missing:{}", first));
            }
            return Err(format!("unknown-key:{}", path.join(".")));
        };
        match (node, value) {
            (Tree::Table(sub), Value::Table(t)) => check_keys(t, sub, path, ctx)?,
            (Tree::Array(sub), Value::Array(items)) => {
                for item in items {
                    if let Value::Table(t) = item {
                        check_keys(t, sub, path, ctx)?;
                    }
                }
            }
            (Tree::Map(sub), Value::Table(t)) => {
                for (name, item) in t.iter() {
                    if let Value::Table(it) = item {
                        path.push(name.to_string());
                        check_keys(it, sub, path, ctx)?;
                        path.pop();
                    }
                }
            }
            _ => {}
        }
        path.pop();
    }
    Ok(())
}

fn string(t: &Table, key: &str, required: bool) -> P<Option<String>> {
    match t.get(key) {
        None if required => Err(invalid(key)),
        None => Ok(None),
        Some(Value::Str(s)) => Ok(Some(s.clone())),
        Some(_) => Err(invalid(key)),
    }
}

fn boolean(t: &Table, key: &str) -> P<bool> {
    match t.get(key) {
        None => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(invalid(key)),
    }
}

fn buttons(v: &Value, path: &str, plat: &Platform) -> P<String> {
    let s = v.as_str().filter(|s| !s.is_empty()).ok_or_else(|| invalid(path))?;
    let names: Vec<&str> = s.split('+').collect();
    let unique: HashSet<&&str> = names.iter().collect();
    if names.iter().any(|n| !plat.valid_button(n)) || unique.len() != names.len() {
        return Err(invalid(path));
    }
    Ok(s.to_string())
}

fn fill_cheat(c: &mut Cheat, t: &Table, ctx: &Context) -> P<()> {
    let plat = ctx.platform;
    c.name = string(t, "name", true)?;
    c.about = string(t, "about", false)?;
    if let Some(g) = t.get("group") {
        match g.as_str() {
            Some(s) if !s.is_empty() && s.split('/').all(|p| !p.is_empty()) => c.group = Some(s.to_string()),
            _ => return Err(invalid("group")),
        }
    }
    if let Some(tags) = t.get("tags") {
        c.tags = tags.str_list().ok_or_else(|| invalid("tags"))?;
    }
    c.default = boolean(t, "default")?;
    c.master = boolean(t, "master")?;
    c.run = match t.get("run") {
        None => "on".into(),
        Some(Value::Str(s)) if RUNS.contains(&s.as_str()) => s.clone(),
        Some(_) => return Err(invalid("run")),
    };
    if t.contains_key("duration") || c.run == "timed" {
        let d = match t.get("duration") {
            Some(Value::Int(i)) => Some(*i as f64),
            Some(Value::Float(f)) => Some(*f),
            _ => None,
        };
        match d {
            Some(d) if c.run == "timed" && d.is_finite() && d > 0.0 => c.duration = Some(d),
            _ => return Err(invalid("duration")),
        }
    }
    for key in ["hold", "toggle", "press"] {
        if let Some(v) = t.get(key) {
            let b = buttons(v, key, plat)?;
            match key {
                "hold" => c.hold = Some(b),
                "toggle" => c.toggle = Some(b),
                _ => c.press = Some(b),
            }
        }
    }
    if (c.run == "action") != c.press.is_some() {
        return Err(invalid("press"));
    }
    for key in ["requires", "excludes"] {
        if let Some(v) = t.get(key) {
            let list = v.str_list().ok_or_else(|| invalid(key))?;
            if !list.iter().all(|x| ctx.ids.contains(x) && *x != c.id) {
                return Err(invalid(key));
            }
            if key == "requires" {
                c.requires = list;
            } else {
                c.excludes = list;
            }
        }
    }
    if let Some(r) = t.get("radio") {
        match r.as_str() {
            Some(s) if !s.is_empty() => c.radio = Some(s.to_string()),
            _ => return Err(invalid("radio")),
        }
    }
    c.match_ = match t.get("match") {
        None => "all".into(),
        Some(Value::Str(s)) if s == "all" || s == "any" => s.clone(),
        Some(_) => return Err(invalid("match")),
    };
    c.trigger = match t.get("trigger") {
        None => "while".into(),
        Some(Value::Str(s)) if s == "while" || s == "enter" => s.clone(),
        Some(_) => return Err(invalid("trigger")),
    };
    c.interval = match t.get("interval") {
        None => 1,
        Some(Value::Int(i)) if *i >= 1 => *i,
        Some(_) => return Err(invalid("interval")),
    };

    if let Some(v) = t.get("values") {
        let vt = v.as_table().ok_or_else(|| invalid("values"))?;
        for (vid, spec) in vt.iter() {
            let s = value_spec(vid, spec, ctx)?;
            match c.values.iter_mut().find(|x| x.id == vid) {
                Some(slot) => *slot = s,
                None => c.values.push(s),
            }
        }
    }

    let mut ops = Vec::new();
    for (key, value) in t.iter() {
        if !["patch", "write", "override", "read", "when", "raw"].contains(&key) {
            continue;
        }
        let items = match value {
            Value::Array(a) if !a.is_empty() && a.iter().all(Value::is_table) => a,
            _ => return Err(invalid(key)),
        };
        for item in items {
            let it = item.as_table().expect("checked");
            match key {
                "patch" => ops.push(Op::Patch(patch(it, c, ctx)?)),
                "write" => ops.push(Op::Write(write(it, c, ctx)?)),
                "override" => ops.push(Op::Override(override_(it, c, ctx)?)),
                "read" => ops.push(Op::Read(read(it, ctx)?)),
                "when" => ops.push(Op::Condition(condition(it, c, ctx)?)),
                _ => c.raw.push(raw(it, ctx)?),
            }
        }
    }
    c.ops = ops;
    let has = |f: fn(&Op) -> bool| c.ops.iter().any(f);
    let changes = has(|o| matches!(o, Op::Patch(_) | Op::Write(_) | Op::Override(_)));
    let reads = has(|o| matches!(o, Op::Read(_)));
    if c.run == "monitor" {
        if changes || !reads {
            return Err(invalid("run"));
        }
    } else if c.run == "once" && has(|o| matches!(o, Op::Patch(_) | Op::Override(_))) {
        return Err(invalid("run"));
    } else if reads {
        return Err(invalid("read"));
    }
    if !c.has_core_ops() && c.raw.is_empty() {
        return Err(invalid(""));
    }
    Ok(())
}

/// A number of the file as a value of type t, or None if it is not one that fits.
pub fn value_number(t: &str, v: &Value) -> Option<Num> {
    if t == "bool" {
        return v.as_bool().map(Num::Bool);
    }
    if is_int_type(t) {
        let n = integer(v)?;
        return if fits(t, Num::Int(n)) { Some(Num::Int(n)) } else { None };
    }
    if is_float_type(t) {
        let n = match v {
            Value::Int(i) => Num::Int(*i),
            Value::Float(f) => Num::Float(*f),
            _ => return None,
        };
        return if !n.is_nan() && fits(t, n) { Some(n) } else { None };
    }
    None
}

/// Whether a number is one a player can choose for this value: inside its range and among its choices.
pub fn in_spec(s: &ValueSpec, n: Num) -> bool {
    !(s.min.is_some_and(|m| n.lt(m)) || s.max.is_some_and(|m| n.gt(m)) || !s.has_choice(n))
}

fn value_spec(vid: &str, spec: &Value, ctx: &Context) -> P<ValueSpec> {
    let path = format!("values.{}", vid);
    let spec = spec.as_table().filter(|_| is_id(vid)).ok_or_else(|| invalid(&path))?;
    let t = match spec.get("type") {
        Some(Value::Str(s)) if is_value_type(s) => s.clone(),
        _ => return Err(invalid(&format!("{}.type", path))),
    };
    let mut s = ValueSpec {
        id: vid.to_string(),
        typ: t.clone(),
        default: Num::Int(0),
        min: None,
        max: None,
        step: None,
        unit: None,
        display: "dec".into(),
        choices: None,
        flags: None,
    };
    for key in ["min", "max", "step"] {
        if let Some(v) = spec.get(key) {
            let p = format!("{}.{}", path, key);
            if t == "bool" {
                return Err(invalid(&p));
            }
            let n = value_number(&t, v).ok_or_else(|| invalid(&p))?;
            if key == "step" && n.le(Num::Int(0)) {
                return Err(invalid(&p));
            }
            match key {
                "min" => s.min = Some(n),
                "max" => s.max = Some(n),
                _ => s.step = Some(n),
            }
        }
    }
    if let (Some(lo), Some(hi)) = (s.min, s.max) {
        if lo.gt(hi) {
            return Err(invalid(&format!("{}.max", path)));
        }
    }
    if let Some(u) = spec.get("unit") {
        s.unit = Some(u.as_str().ok_or_else(|| invalid(&format!("{}.unit", path)))?.to_string());
    }
    if let Some(d) = spec.get("display") {
        match d.as_str() {
            Some(x) if x == "dec" || x == "hex" => s.display = x.to_string(),
            _ => return Err(invalid(&format!("{}.display", path))),
        }
    }
    if let Some(ch) = spec.get("choices") {
        let parsed = match ch {
            Value::Str(name) => ctx.choices.iter().find(|(n, _)| n == name).map(|(_, l)| l.clone()),
            other => choice_list(other),
        };
        match parsed {
            Some(list) if is_int_type(&t) && list.iter().all(|(k, _)| fits(&t, Num::Int(*k))) => s.choices = Some(list),
            _ => return Err(invalid(&format!("{}.choices", path))),
        }
    }
    if let Some(fl) = spec.get("flags") {
        let parsed = if fl.is_table() { choice_list(fl) } else { None };
        let bits = 8 * type_size(&t).unwrap_or(0) as i128;
        match parsed {
            Some(list) if is_int_type(&t) && list.iter().all(|(b, _)| 0 <= *b && *b < bits) => s.flags = Some(list),
            _ => return Err(invalid(&format!("{}.flags", path))),
        }
    }
    let dpath = format!("{}.default", path);
    let d = spec.get("default").ok_or_else(|| invalid(&dpath))?;
    let d = value_number(&t, d).ok_or_else(|| invalid(&dpath))?;
    if s.min.is_some_and(|m| d.lt(m)) || s.max.is_some_and(|m| d.gt(m)) || !s.has_choice(d) {
        return Err(invalid(&dpath));
    }
    s.default = d;
    Ok(s)
}

/// A player value: its name, None where `v` is not one; refuses one the cheat lacks or whose type is not in `kinds`.
fn player_ref(v: &Value, c: &Cheat, path: &str, kinds: Option<&dyn Fn(&str) -> bool>) -> P<Option<String>> {
    let Some(name) = v.as_str().and_then(player_value) else { return Ok(None) };
    match c.value(name) {
        Some(spec) if kinds.is_none_or(|k| k(&spec.typ)) => Ok(Some(name.to_string())),
        _ => Err(invalid(path)),
    }
}

/// A checked location (section 6.2).
fn location(v: Option<&Value>, path: &str, ctx: &Context) -> P<Location> {
    let v = v.and_then(Value::as_table).ok_or_else(|| invalid(path))?;
    let bases: Vec<&str> = ["module", "region", "address"].into_iter().filter(|k| v.contains_key(k)).collect();
    if bases.len() != 1 {
        return Err(invalid(path));
    }
    let base = bases[0];
    let mut loc = Location::new(match base {
        "module" => LocKind::Module,
        "region" => LocKind::Region,
        _ => LocKind::Address,
    });
    if let Some(p) = v.get("path") {
        let steps: Option<Vec<i128>> =
            p.as_array().filter(|a| !a.is_empty()).and_then(|a| a.iter().map(integer).collect());
        loc.path = steps.ok_or_else(|| invalid(&format!("{}.path", path)))?;
    }
    if base == "address" {
        if !ctx.platform.addresses {
            return Err(invalid(&format!("{}.address", path)));
        }
        for k in ["offset", "offsets", "find", "section"] {
            if v.contains_key(k) {
                return Err(invalid(&format!("{}.{}", path, k)));
            }
        }
        match v.get("address").and_then(integer) {
            Some(a) if a >= 0 => loc.address = a,
            _ => return Err(invalid(&format!("{}.address", path))),
        }
        return Ok(loc);
    }
    let name = match v.get(base) {
        Some(Value::Str(s)) if !s.is_empty() => s.clone(),
        _ => return Err(invalid(&format!("{}.{}", path, base))),
    };
    if base == "module" {
        loc.module = Some(name);
    } else {
        loc.region = Some(name);
    }
    if let Some(f) = v.get("find") {
        if base != "module" {
            return Err(invalid(&format!("{}.find", path)));
        }
        if v.contains_key("offsets") {
            return Err(invalid(&format!("{}.offsets", path)));
        }
        loc.find = parse_pattern(f).ok_or_else(|| invalid(&format!("{}.find", path)))?;
        loc.kind = LocKind::Pattern;
        if let Some(o) = v.get("offset") {
            loc.offset = o.as_int().ok_or_else(|| invalid(&format!("{}.offset", path)))?;
        }
        if let Some(s) = v.get("section") {
            match s.as_str() {
                Some(x) if SECTIONS.contains(&x) => loc.section = Some(x.to_string()),
                _ => return Err(invalid(&format!("{}.section", path))),
            }
        }
        return Ok(loc);
    }
    if v.contains_key("section") {
        return Err(invalid(&format!("{}.section", path)));
    }
    if v.contains_key("offset") == v.contains_key("offsets") {
        return Err(invalid(path));
    }
    if let Some(o) = v.get("offset") {
        match integer(o) {
            Some(n) if n >= 0 => loc.offset = n,
            _ => return Err(invalid(&format!("{}.offset", path))),
        }
        return Ok(loc);
    }
    let opath = format!("{}.offsets", path);
    let offs = v.get("offsets").and_then(Value::as_table).filter(|t| !t.is_empty()).ok_or_else(|| invalid(&opath))?;
    for (key, n) in offs.iter() {
        match integer(n) {
            Some(n) if n >= 0 && ctx.has_build(key) => loc.offsets.push((key.to_string(), n)),
            _ => return Err(invalid(&opath)),
        }
    }
    loc.kind = if base == "module" { LocKind::ModuleBuilds } else { LocKind::RegionBuilds };
    Ok(loc)
}

fn patch(t: &Table, c: &Cheat, ctx: &Context) -> P<Patch> {
    let at = location(t.get("at"), "patch.at", ctx)?;
    let expect = t.get("expect").and_then(parse_bytes).ok_or_else(|| invalid("patch.expect"))?;
    if t.contains_key("bytes") == t.contains_key("encode") {
        return Err(invalid("patch.bytes"));
    }
    let mut p = Patch { at, expect, bytes: None, encode: None, asm: None };
    if let Some(b) = t.get("bytes") {
        let b = parse_bytes(b).ok_or_else(|| invalid("patch.bytes"))?;
        if b.len() != p.expect.len() {
            return Err(invalid("patch.expect"));
        }
        p.bytes = Some(b);
    } else {
        let e = t.get("encode").and_then(Value::as_table).ok_or_else(|| invalid("patch.encode"))?;
        let insn = match e.get("insn") {
            Some(Value::Str(s)) if encode::arm64_imm_size(s).is_some() => s.clone(),
            _ => return Err(invalid("patch.encode.insn")),
        };
        let width = match e.get("width") {
            Some(Value::Int(w)) if *w == 32 || *w == 64 => *w as u32,
            _ => return Err(invalid("patch.encode.width")),
        };
        let rd = match e.get("rd") {
            Some(Value::Int(r)) if (0..=31).contains(r) => *r as u32,
            _ => return Err(invalid("patch.encode.rd")),
        };
        let raw_value = e.get("value").cloned().unwrap_or(Value::Bool(false));
        let value = match player_ref(&raw_value, c, "patch.encode.value", Some(&|t: &str| is_number_type(t)))? {
            Some(r) => Amount::Ref(r),
            None => {
                let n = match e.get("value") {
                    Some(Value::Int(i)) => Num::Int(*i),
                    Some(Value::Float(f)) => Num::Float(*f),
                    _ => return Err(invalid("patch.encode.value")),
                };
                if encode::arm64_imm(&insn, width, rd, n).is_none() {
                    return Err(invalid("patch.encode.value"));
                }
                Amount::Num(n)
            }
        };
        if Some(p.expect.len()) != encode::arm64_imm_size(&insn) {
            p.encode = None;
            return Err(invalid("patch.expect"));
        }
        p.encode = Some(Encode { insn, width, rd, value });
    }
    if let Some(a) = t.get("asm") {
        match a.as_table() {
            Some(at) if ["expect", "bytes"].iter().all(|k| at.get(k).is_none_or(|v| v.as_str().is_some())) => {
                p.asm = Some(at.clone())
            }
            _ => return Err(invalid("patch.asm")),
        }
    }
    Ok(p)
}

fn write(t: &Table, c: &Cheat, ctx: &Context) -> P<Write> {
    let at = location(t.get("at"), "write.at", ctx)?;
    let typ = match t.get("type") {
        Some(Value::Str(s)) if is_write_type(s) => s.clone(),
        _ => return Err(invalid("write.type")),
    };
    let v = t.get("value").ok_or_else(|| invalid("write.value"))?;
    if typ == "bytes" {
        let value = parse_bytes(v).ok_or_else(|| invalid("write.value"))?;
        let mut expect = None;
        if let Some(e) = t.get("expect") {
            match parse_bytes(e) {
                Some(b) if b.len() == value.len() => expect = Some(WriteExpect::Bytes(b)),
                _ => return Err(invalid("write.expect")),
            }
        }
        return Ok(Write { at, typ, value: WriteValue::Bytes(value), expect });
    }
    let r = player_ref(v, c, "write.value", Some(&|t: &str| is_value_type(t)))?;
    let value = match r {
        Some(name) => {
            if is_int_type(&typ) && is_float_type(&c.value(&name).expect("checked").typ) {
                return Err(invalid("write.value"));
            }
            WriteValue::Ref(name)
        }
        None => WriteValue::Num(value_number(&typ, v).ok_or_else(|| invalid("write.value"))?),
    };
    let mut expect = None;
    if let Some(e) = t.get("expect") {
        expect = Some(WriteExpect::Num(value_number(&typ, e).ok_or_else(|| invalid("write.expect"))?));
    }
    Ok(Write { at, typ, value, expect })
}

fn override_(t: &Table, c: &Cheat, ctx: &Context) -> P<Override> {
    let function = location(t.get("function"), "override.function", ctx)?;
    let action = match t.get("action") {
        Some(Value::Str(s)) if s == "return" || s == "skip" => s.clone(),
        _ => return Err(invalid("override.action")),
    };
    let mut o = Override { function, action, value: None, expect: None };
    if o.action == "return" {
        let v = t.get("value").ok_or_else(|| invalid("override.value"))?;
        o.value = Some(match player_ref(v, c, "override.value", Some(&|t: &str| is_int_type(t) || t == "bool"))? {
            Some(name) => Amount::Ref(name),
            None => match integer(v) {
                Some(n) if (-(1i128 << 63)..1i128 << 64).contains(&n) => Amount::Num(Num::Int(n)),
                _ => return Err(invalid("override.value")),
            },
        });
    } else if t.contains_key("value") {
        return Err(invalid("override.value"));
    }
    if let Some(e) = t.get("expect") {
        o.expect = Some(parse_bytes(e).ok_or_else(|| invalid("override.expect"))?);
    }
    Ok(o)
}

fn read(t: &Table, ctx: &Context) -> P<Read> {
    let at = location(t.get("at"), "read.at", ctx)?;
    let typ = match t.get("type") {
        Some(Value::Str(s)) if is_number_type(s) => s.clone(),
        _ => return Err(invalid("read.type")),
    };
    let label = match t.get("label") {
        None => None,
        Some(Value::Str(s)) => Some(s.clone()),
        Some(_) => return Err(invalid("read.label")),
    };
    Ok(Read { at, typ, label })
}

fn condition(t: &Table, c: &Cheat, ctx: &Context) -> P<Condition> {
    let at = location(t.get("at"), "when.at", ctx)?;
    let typ = match t.get("type") {
        Some(Value::Str(s)) if is_number_type(s) => s.clone(),
        _ => return Err(invalid("when.type")),
    };
    let op = match t.get("op") {
        Some(Value::Str(s)) if OPS.contains(&s.as_str()) => s.clone(),
        _ => return Err(invalid("when.op")),
    };
    let bitwise = op == "&" || op == "!&";
    if bitwise && !is_int_type(&typ) {
        return Err(invalid("when.type"));
    }
    let mut cond = Condition { at, typ, op, value: CondValue::None };
    if cond.op == "changed" {
        if t.contains_key("value") {
            return Err(invalid("when.value"));
        }
        return Ok(cond);
    }
    let v = t.get("value").ok_or_else(|| invalid("when.value"))?;
    if cond.op == "between" {
        let pair = v.as_array().filter(|a| a.len() == 2).ok_or_else(|| invalid("when.value"))?;
        let low = value_number(&cond.typ, &pair[0]);
        let high = value_number(&cond.typ, &pair[1]);
        match (low, high) {
            (Some(l), Some(h)) if !l.gt(h) => cond.value = CondValue::Range(l, h),
            _ => return Err(invalid("when.value")),
        }
        return Ok(cond);
    }
    if let Value::Table(vt) = v {
        if !vt.contains_key("at") {
            return Err(invalid("when.value.at"));
        }
        let place_at = location(vt.get("at"), "when.value.at", ctx)?;
        match vt.get("type") {
            Some(Value::Str(s)) if is_number_type(s) && (!bitwise || is_int_type(s)) => {
                cond.value = CondValue::Place(place_at, s.clone())
            }
            _ => return Err(invalid("when.value.type")),
        }
        return Ok(cond);
    }
    let kinds: &dyn Fn(&str) -> bool =
        if bitwise { &|t: &str| is_int_type(t) || t == "bool" } else { &|t: &str| is_value_type(t) };
    cond.value = match player_ref(v, c, "when.value", Some(kinds))? {
        Some(name) => CondValue::Ref(name),
        None => CondValue::Num(value_number(&cond.typ, v).ok_or_else(|| invalid("when.value"))?),
    };
    Ok(cond)
}

fn raw(t: &Table, ctx: &Context) -> P<Raw> {
    let syntax = match t.get("syntax") {
        Some(Value::Str(s)) if !s.is_empty() => s.clone(),
        _ => return Err(invalid("raw.syntax")),
    };
    let build = match t.get("build") {
        Some(Value::Str(s)) if ctx.has_build(s) => s.clone(),
        _ => return Err(invalid("raw.build")),
    };
    let code = match t.get("code") {
        Some(Value::Str(s)) if !py_strip(s).is_empty() => s.clone(),
        _ => return Err(invalid("raw.code")),
    };
    if syntax == "atmosphere"
        && py_split(&code).iter().any(|tok| tok.len() != 8 || !tok.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(invalid("raw.code"));
    }
    Ok(Raw { syntax, build, code })
}
