//! The editor's work on one `.mncf` file: read it into what the form shows, change one key through the format
//! library's writer, check it against each build (and against a dump's code where the player has one), and save it.
//!
//! The text is what the editor holds. A form change parses the text, sets one key and writes the whole document
//! again with `mncf::write::dumps`, so a file in the library's layout stays the same apart from that key.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use mistel_core::library::{self, Dump, FitState, Modules};
use mncf::model::{Amount, Cheat, CondValue, LocKind, Location, Op, WriteExpect, WriteValue};
use mncf::value::{float_repr, Num, Table, Value};
use mncf::{MncfFile, Module};
use serde::{Deserialize, Serialize};
use yaxpeax_arch::{Decoder, U8Reader};
use yaxpeax_arm::armv8::a64::InstDecoder;

/// What the form shows of a file.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub name: String,
    pub game_id: String,
    pub game_name: Option<String>,
    pub builds: Vec<BuildView>,
    pub cheats: Vec<CheatView>,
    pub presets: Vec<Named>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildView {
    pub key: String,
    pub version: String,
    /// The main module's build ID, where the build names one.
    pub main: Option<String>,
}

/// A value and its name: a preset, an entry of a choice list, a bit flag.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Named {
    pub value: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheatView {
    pub index: usize,
    pub id: String,
    /// The name, or the id where the cheat has none.
    pub name: String,
    pub about: Option<String>,
    pub group: Option<String>,
    pub tags: Vec<String>,
    pub master: bool,
    pub run: String,
    pub duration: Option<String>,
    pub hold: Option<String>,
    pub toggle: Option<String>,
    pub press: Option<String>,
    pub requires: Vec<String>,
    pub excludes: Vec<String>,
    pub radio: Option<String>,
    /// The reason the cheat is refused whatever the runtime (`invalid:patch.expect`), or None.
    pub problem: Option<String>,
    pub values: Vec<ValueView>,
}

/// A value the player sets. Numbers are text as the file writes them, so nothing is rounded on the way.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValueView {
    pub id: String,
    pub typ: String,
    pub default: String,
    pub min: Option<String>,
    pub max: Option<String>,
    pub step: Option<String>,
    pub unit: Option<String>,
    pub choices: Option<Vec<Named>>,
    pub flags: Option<Vec<Named>>,
    /// What writes it, in words: "fmov", "u32 write", "override return".
    pub written: Vec<String>,
    /// The instruction of an `encode` that writes it (`fmov`, `movz`, `movz-movk`).
    pub encode: Option<String>,
    /// For `fmov`: the values next to the default that the instruction can hold, in order.
    pub steps: Vec<String>,
}

/// Why a text cannot be read at all.
#[derive(Debug, Serialize, Clone, PartialEq, Eq)]
pub struct FileError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct Parsed {
    pub model: Option<Model>,
    pub error: Option<FileError>,
}

fn num_text(n: Num, hex: bool) -> String {
    match n {
        Num::Int(i) if hex && i >= 0 => format!("0x{:X}", i),
        Num::Int(i) => i.to_string(),
        Num::Float(f) => float_repr(f),
        Num::Bool(b) => b.to_string(),
    }
}

/// Positive values `fmov` can hold, (16 + m) / 16 * 2^e with e from -3 to 4, for every m that is a multiple of
/// `every` (1 gives all 128 of them).
fn fmov_values(every: i32) -> Vec<f64> {
    let mut out: Vec<f64> = (-3..=4)
        .flat_map(|e| {
            (0..16)
                .filter(move |m| m % every == 0)
                .map(move |m| (16 + m) as f64 / 16.0 * 2f64.powi(e))
        })
        .collect();
    out.sort_by(f64::total_cmp);
    out
}

/// The `fmov` values a player picks from: quarter steps of each power of two around `around`, inside min and max,
/// and `around` itself where `fmov` holds it.
pub fn fmov_steps(around: f64, min: Option<f64>, max: Option<f64>, count: usize) -> Vec<f64> {
    let sign = if around < 0.0 { -1.0 } else { 1.0 };
    let mut all: Vec<f64> = fmov_values(4).into_iter().map(|v| v * sign).collect();
    all.sort_by(f64::total_cmp);
    all.retain(|v| min.is_none_or(|m| *v >= m) && max.is_none_or(|m| *v <= m));
    if all.is_empty() {
        return all;
    }
    let near = (0..all.len())
        .min_by(|&a, &b| (all[a] - around).abs().total_cmp(&(all[b] - around).abs()))
        .unwrap_or(0);
    let start = near
        .saturating_sub(count / 2)
        .min(all.len().saturating_sub(count));
    let mut out = all[start..(start + count).min(all.len())].to_vec();
    if fmov_values(1).contains(&around.abs()) && !out.contains(&around) {
        out.push(around);
        out.sort_by(f64::total_cmp);
    }
    out
}

fn refers(a: &Amount, id: &str) -> bool {
    matches!(a, Amount::Ref(r) if r.trim_start_matches('$') == id)
}

fn value_view(c: &Cheat, v: &mncf::model::ValueSpec) -> ValueView {
    let hex = v.display == "hex";
    let named = |list: &mncf::model::ChoiceList| {
        list.iter()
            .map(|(k, n)| Named {
                value: k.to_string(),
                name: n.clone(),
            })
            .collect::<Vec<_>>()
    };
    let mut written = Vec::new();
    let mut encode = None;
    for op in &c.ops {
        match op {
            Op::Patch(p) => {
                if let Some(e) = p.encode.as_ref().filter(|e| refers(&e.value, &v.id)) {
                    written.push(e.insn.clone());
                    encode = Some(e.insn.clone());
                }
            }
            Op::Write(w) if matches!(&w.value, WriteValue::Ref(r) if r.trim_start_matches('$') == v.id) =>
            {
                written.push(format!("{} write", w.typ));
            }
            Op::Override(o) if o.value.as_ref().is_some_and(|a| refers(a, &v.id)) => {
                written.push("override return".into());
            }
            Op::Condition(w) if matches!(&w.value, CondValue::Ref(r) if r.trim_start_matches('$') == v.id) =>
            {
                written.push("condition".into());
            }
            _ => {}
        }
    }
    let steps = if encode.as_deref() == Some("fmov") {
        let f = |n: Option<Num>| n.map(Num::as_f64);
        fmov_steps(v.default.as_f64(), f(v.min), f(v.max), 9)
            .into_iter()
            .map(float_repr)
            .collect()
    } else {
        Vec::new()
    };
    ValueView {
        id: v.id.clone(),
        typ: v.typ.clone(),
        default: num_text(v.default, hex),
        min: v.min.map(|n| num_text(n, hex)),
        max: v.max.map(|n| num_text(n, hex)),
        step: v.step.map(|n| num_text(n, hex)),
        unit: v.unit.clone(),
        choices: v.choices.as_ref().map(named),
        flags: v.flags.as_ref().map(named),
        written,
        encode,
        steps,
    }
}

fn model(f: &MncfFile) -> Model {
    let cheats = f
        .cheats
        .iter()
        .map(|c| CheatView {
            index: c.index,
            id: c.id.clone(),
            name: c.name.clone().unwrap_or_else(|| c.id.clone()),
            about: c.about.clone(),
            group: c.group.clone(),
            tags: c.tags.clone(),
            master: c.master,
            run: c.run.clone(),
            duration: c.duration.map(float_repr),
            hold: c.hold.clone(),
            toggle: c.toggle.clone(),
            press: c.press.clone(),
            requires: c.requires.clone(),
            excludes: c.excludes.clone(),
            radio: c.radio.clone(),
            problem: c.problem.clone(),
            values: c.values.iter().map(|v| value_view(c, v)).collect(),
        })
        .collect();
    Model {
        name: f.name.clone(),
        game_id: f.game_id.clone(),
        game_name: f.game_name.clone(),
        builds: f
            .builds
            .iter()
            .map(|b| BuildView {
                key: b.key.clone(),
                version: b.version.clone(),
                main: b.module("main").map(str::to_uppercase),
            })
            .collect(),
        cheats,
        presets: f
            .presets
            .iter()
            .map(|p| Named {
                value: p.id.clone(),
                name: p.name.clone(),
            })
            .collect(),
    }
}

/// Reads a text into what the form shows, or says why it cannot be read.
pub fn parse(text: &str) -> Parsed {
    match mncf::load(text.as_bytes(), None) {
        Ok(f) => Parsed {
            model: Some(model(&f)),
            error: None,
        },
        Err(e) => Parsed {
            model: None,
            error: Some(FileError {
                code: e.code,
                message: e.message,
            }),
        },
    }
}

/// A value the form sets. Numbers come as text and become integers or floats by the value's type.
#[derive(Debug, Deserialize)]
#[serde(tag = "t", content = "v", rename_all = "camelCase")]
pub enum Val {
    Str(String),
    Num(String),
    Bool(bool),
    Strs(Vec<String>),
}

/// One change the form makes.
#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Edit {
    /// Sets the key at this path inside a cheat's table (`["values", "speed", "default"]`), or removes it (None).
    Set {
        cheat: usize,
        key: Vec<String>,
        value: Option<Val>,
    },
    /// Adds a cheat with a new id at the end, in this group.
    AddCheat { group: Option<String> },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Edited {
    pub text: String,
    pub parsed: Parsed,
    /// The cheat the change was made in.
    pub cheat: usize,
    /// The text was not in the library's layout before, so more than the one key changed (comments, order, spacing).
    pub reformatted: bool,
}

fn parse_int(s: &str) -> Option<i128> {
    let (neg, body) = s.strip_prefix('-').map_or((false, s), |b| (true, b));
    let n = match body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        Some(h) => i128::from_str_radix(h, 16).ok()?,
        None if !body.is_empty() && body.bytes().all(|b| b.is_ascii_digit()) => {
            body.parse().ok()?
        }
        None => return None,
    };
    Some(if neg { -n } else { n })
}

/// A number typed into the form: a float where the value's type is a float, else a whole number where it is one.
fn number(s: &str, float: bool) -> Result<Value, String> {
    let s = s.trim().replace('_', "");
    if !float {
        if let Some(n) = parse_int(&s) {
            return Ok(Value::Int(n));
        }
    }
    s.parse::<f64>()
        .ok()
        .filter(|f| f.is_finite())
        .map(Value::Float)
        .ok_or_else(|| format!("{} is not a number", s))
}

fn cheats_mut(doc: &mut Table) -> Result<&mut Vec<Value>, String> {
    if !doc.contains_key("cheat") {
        doc.insert("cheat", Value::Array(Vec::new()));
    }
    match doc.get_mut("cheat") {
        Some(Value::Array(a)) => Ok(a),
        _ => Err("cheat is not a list of cheats".into()),
    }
}

/// Applies one form change to a text and writes it again in the library's layout.
pub fn edit(text: &str, change: Edit) -> Result<Edited, String> {
    let mut doc = mncf::parse_toml(text).map_err(|e| {
        format!(
            "The source does not read, so the form cannot change it: {}",
            e.message
        )
    })?;
    let reformatted = mncf::write::dumps(&doc) != text;
    let cheats = cheats_mut(&mut doc)?;
    let cheat = match change {
        Edit::AddCheat { group } => {
            let taken = |id: &str| {
                cheats.iter().any(|c| {
                    c.as_table()
                        .and_then(|t| t.get("id"))
                        .and_then(Value::as_str)
                        == Some(id)
                })
            };
            let id = (1..)
                .map(|n| {
                    if n == 1 {
                        "new-cheat".to_string()
                    } else {
                        format!("new-cheat-{}", n)
                    }
                })
                .find(|id| !taken(id))
                .unwrap_or_default();
            let mut t = Table::new();
            t.insert("id", Value::Str(id));
            t.insert("name", Value::Str("New cheat".into()));
            if let Some(g) = group.filter(|g| !g.is_empty()) {
                t.insert("group", Value::Str(g));
            }
            cheats.push(Value::Table(t));
            cheats.len() - 1
        }
        Edit::Set { cheat, key, value } => {
            let Some(Value::Table(t)) = cheats.get_mut(cheat) else {
                return Err(format!("the file has no cheat {}", cheat));
            };
            let mut t: &mut Table = t;
            let (last, path) = key.split_last().ok_or("no key to set")?;
            for k in path {
                if !t.contains_key(k) {
                    t.insert(k.clone(), Value::Table(Table::new()));
                }
                t = match t.get_mut(k) {
                    Some(Value::Table(inner)) => inner,
                    _ => return Err(format!("{} is not a table", k)),
                };
            }
            match value {
                None => {
                    t.remove(last);
                }
                Some(v) => {
                    let float =
                        matches!(t.get("type").and_then(Value::as_str), Some("f32" | "f64"))
                            || (last == "duration" && path.is_empty());
                    let v = match v {
                        Val::Str(s) => Value::Str(s),
                        Val::Bool(b) => Value::Bool(b),
                        Val::Strs(list) => Value::Array(list.into_iter().map(Value::Str).collect()),
                        Val::Num(s) => number(&s, float)?,
                    };
                    t.insert(last.clone(), v);
                }
            }
            cheat
        }
    };
    let text = mncf::write::dumps(&doc);
    let parsed = parse(&text);
    Ok(Edited {
        text,
        parsed,
        cheat,
        reformatted,
    })
}

/// What the live check asks for: the text as it is in the editor, the cheat in front and the build picked.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckRequest {
    pub text: String,
    pub cheat: Option<usize>,
    pub build: Option<String>,
    pub dumps: Vec<PathBuf>,
}

/// One entry of the problems list.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// The cheat's index, or None for the file itself.
    pub cheat: Option<usize>,
    pub name: String,
    /// `error` (the cheat breaks the spec, or the file cannot be read) or `warning` (it stays off in some builds).
    pub severity: &'static str,
    /// The spec's reason code (Appendix B), or empty for a warning of the file.
    pub reason: String,
    /// The versions the reason holds in; empty where it holds whatever the build.
    pub builds: Vec<String>,
    /// The versions the cheat fits.
    pub fits: Vec<String>,
    /// A port to another version can fix it: the cheat has offsets for some builds and not these.
    pub port: bool,
    /// Words of the library for a file warning or error.
    pub text: Option<String>,
}

/// One row of the places table: one operation of the cheat in one build.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceRow {
    pub build: String,
    pub op: usize,
    pub kind: String,
    pub at: String,
    pub expect: String,
    pub writes: String,
    pub ok: bool,
}

/// One line of the listing around a patch.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AsmLine {
    pub addr: String,
    pub text: String,
    /// `game` for the game's instruction at the place, `cheat` for what the cheat writes there.
    pub mark: Option<&'static str>,
}

/// One operation of the cheat in front, checked against the code of the build picked.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpDetail {
    pub op: usize,
    pub kind: String,
    /// "found once", "not found", "found 3 times"; None where the place is no pattern.
    pub pattern: Option<String>,
    pub pattern_ok: bool,
    pub place: Option<String>,
    /// "bytes are there", "already patched", "other bytes there".
    pub expect: Option<String>,
    pub expect_ok: bool,
    pub listing: Vec<AsmLine>,
    /// Why there is no listing.
    pub note: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildState {
    pub key: String,
    pub version: String,
    /// A dump of this build is in the dump folders.
    pub dump: bool,
}

#[derive(Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub errors: usize,
    pub warnings: usize,
    pub problems: Vec<Problem>,
    pub builds: Vec<BuildState>,
    /// The build the code was checked in; None without a dump of the build picked.
    pub checked: Option<String>,
    pub places: Vec<PlaceRow>,
    pub detail: Vec<OpDetail>,
    /// Why the cheat in front has no listing at all (no dump, no build), or None.
    pub note: Option<String>,
}

/// The folders looked into, when, and the dumps found in them.
type FoundDumps = (Vec<PathBuf>, Instant, Vec<Dump>);

/// What the check keeps between runs: the dumps found in the folders, and the modules of the dump used last.
#[derive(Default)]
pub struct EditorState {
    dumps: Mutex<Option<FoundDumps>>,
    modules: Mutex<Option<(PathBuf, Modules)>>,
}

/// How long a look into the dump folders holds before the next check looks again.
const DUMPS_FRESH: Duration = Duration::from_secs(30);

impl EditorState {
    fn dumps(&self, folders: &[PathBuf]) -> Vec<Dump> {
        let mut cache = self.dumps.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((f, at, d)) = cache.as_ref() {
            if f == folders && at.elapsed() < DUMPS_FRESH {
                return d.clone();
            }
        }
        let mut problems = Vec::new();
        let found = library::find_dumps(folders, &mut problems);
        *cache = Some((folders.to_vec(), Instant::now(), found.clone()));
        found
    }

    /// The modules of a dump. Only the dump used last stays in memory: modules are large.
    fn modules(&self, dump: &Dump) -> Modules {
        let mut cache = self.modules.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((p, m)) = cache.as_ref() {
            if p == &dump.path {
                return m.clone();
            }
        }
        *cache = None;
        let (m, _) = library::read_dump(dump);
        *cache = Some((dump.path.clone(), m.clone()));
        m
    }
}

/// ARM64 instructions as text, one per 4 bytes; branch targets as module offsets.
pub fn disasm(bytes: &[u8], at: usize) -> Vec<String> {
    let decoder = InstDecoder::default();
    bytes
        .chunks(4)
        .enumerate()
        .map(|(i, w)| {
            if w.len() < 4 {
                return mncf::scalar::hex_bytes(w);
            }
            let mut r = U8Reader::new(w);
            let pc = (at + 4 * i) as i128;
            match decoder.decode(&mut r) {
                Ok(insn) => {
                    let text = insn.to_string();
                    let word = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
                    match (text.find("$"), mncf::arm64::pc_relative_target(word, pc)) {
                        (Some(k), Some(t)) if !mncf::arm64::is_adrp(word) => {
                            let end = text[k..].find([',', ' ']).map_or(text.len(), |e| k + e);
                            format!("{}0x{:X}{}", &text[..k], t, &text[end..])
                        }
                        _ => text,
                    }
                }
                Err(_) => format!(
                    ".word 0x{:08x}",
                    u32::from_le_bytes([w[0], w[1], w[2], w[3]])
                ),
            }
        })
        .collect()
}

fn asm_text(bytes: &[u8]) -> String {
    disasm(bytes, 0).join("; ")
}

fn hex(n: i128) -> String {
    if n < 0 {
        format!("-0x{:X}", -n)
    } else {
        format!("0x{:X}", n)
    }
}

/// Where a place is: (words, offset in the module where it resolves to one, ok, pattern words).
struct Resolved {
    text: String,
    offset: Option<usize>,
    ok: bool,
    pattern: Option<(String, bool)>,
}

fn resolve(loc: &Location, build: Option<&str>, module: Option<&Module>) -> Resolved {
    let base = loc
        .module
        .as_deref()
        .or(loc.region.as_deref())
        .unwrap_or("main");
    let path = if loc.path.is_empty() {
        String::new()
    } else {
        format!(
            ", path {}",
            loc.path
                .iter()
                .map(|p| hex(*p))
                .collect::<Vec<_>>()
                .join(" ")
        )
    };
    let at = |off: i128| format!("{}+{}{}", base, hex(off), path);
    let mut r = Resolved {
        text: String::new(),
        offset: None,
        ok: true,
        pattern: None,
    };
    match loc.kind {
        LocKind::Pattern => match module {
            None => r.text = format!("{}, pattern", base),
            Some(m) => {
                let found = mncf::find_all(m, &loc.find, loc.section.as_deref(), Some(2));
                match found.as_slice() {
                    [one] => {
                        let off = *one as i128 + loc.offset;
                        r.text = format!("{}, pattern", at(off));
                        r.offset = usize::try_from(off).ok();
                        r.pattern = Some(("found once".into(), true));
                    }
                    [] => {
                        r.text = format!("{}, pattern not found", base);
                        r.ok = false;
                        r.pattern = Some(("not found".into(), false));
                    }
                    _ => {
                        r.text = format!("{}, pattern found more than once", base);
                        r.ok = false;
                        r.pattern = Some(("found more than once".into(), false));
                    }
                }
            }
        },
        LocKind::ModuleBuilds | LocKind::RegionBuilds => {
            match build.and_then(|b| loc.offset_for(b)) {
                Some(off) => {
                    r.text = at(off);
                    r.offset = usize::try_from(off)
                        .ok()
                        .filter(|_| loc.kind == LocKind::ModuleBuilds);
                }
                None => {
                    r.text = format!("{}, no offset for this build", base);
                    r.ok = false;
                }
            }
        }
        LocKind::Module => {
            r.text = at(loc.offset);
            r.offset = usize::try_from(loc.offset).ok();
        }
        LocKind::Region => r.text = at(loc.offset),
        LocKind::Address => r.text = format!("{}{}", hex(loc.address), path),
    }
    if !loc.path.is_empty() {
        r.offset = None; // the place after a pointer path is only known while the game runs
    }
    r
}

fn amount(c: &Cheat, a: &Amount) -> Option<Num> {
    match a {
        Amount::Num(n) => Some(*n),
        Amount::Ref(r) => c.value(r.trim_start_matches('$')).map(|v| v.default),
    }
}

/// The bytes a patch or override writes, with its values at their defaults, or None where they do not fit.
fn new_bytes(c: &Cheat, op: &Op) -> Option<Vec<u8>> {
    match op {
        Op::Patch(p) => match (&p.bytes, &p.encode) {
            (Some(b), _) => Some(b.clone()),
            (None, Some(e)) => {
                mncf::encode::arm64_imm(&e.insn, e.width, e.rd, amount(c, &e.value)?)
            }
            _ => None,
        },
        Op::Override(o) => {
            let v = o
                .value
                .as_ref()
                .and_then(|a| amount(c, a))
                .and_then(Num::int)
                .unwrap_or(0);
            Some(mncf::encode::arm64_stub(&o.action, v))
        }
        _ => None,
    }
}

fn op_words(c: &Cheat, op: &Op) -> (String, String, String) {
    let shown = |a: &Amount| match a {
        Amount::Num(n) => n.to_string(),
        Amount::Ref(r) => format!("${}", r.trim_start_matches('$')),
    };
    match op {
        Op::Patch(p) => {
            let writes = match new_bytes(c, op) {
                Some(b) => asm_text(&b),
                None => "value-out-of-range".into(),
            };
            ("patch".into(), asm_text(&p.expect), writes)
        }
        Op::Write(w) => {
            let value = match &w.value {
                WriteValue::Bytes(b) => mncf::scalar::hex_bytes(b),
                WriteValue::Num(n) => n.to_string(),
                WriteValue::Ref(r) => format!("${}", r.trim_start_matches('$')),
            };
            let expect = match &w.expect {
                Some(WriteExpect::Bytes(b)) => mncf::scalar::hex_bytes(b),
                Some(WriteExpect::Num(n)) => n.to_string(),
                None => String::new(),
            };
            ("write".into(), expect, format!("{} {}", w.typ, value))
        }
        Op::Override(o) => {
            let writes = match &o.value {
                Some(v) => format!("{} {}", o.action, shown(v)),
                None => o.action.clone(),
            };
            (
                "override".into(),
                o.expect.as_deref().map(asm_text).unwrap_or_default(),
                writes,
            )
        }
        Op::Read(r) => (
            "read".into(),
            String::new(),
            format!("reads {} {}", r.typ, r.label.as_deref().unwrap_or("")),
        ),
        Op::Condition(w) => {
            let value = match &w.value {
                CondValue::None => String::new(),
                CondValue::Num(n) => n.to_string(),
                CondValue::Ref(r) => format!("${}", r.trim_start_matches('$')),
                CondValue::Range(a, b) => format!("{} to {}", a, b),
                CondValue::Place(_, t) => format!("another {}", t),
            };
            (
                "when".into(),
                String::new(),
                format!("when {} {} {}", w.typ, w.op, value),
            )
        }
    }
}

fn addr(off: usize) -> String {
    format!("{:06X}", off)
}

/// The listing around a place: two instructions before, the game's and the cheat's, four after.
fn listing(module: &Module, off: usize, game_len: usize, new: &[u8]) -> Vec<AsmLine> {
    let image: &[u8] = module.data.as_deref().map_or(&[][..], |v| v.as_slice());
    let line = |at: usize, text: String, mark| AsmLine {
        addr: addr(at),
        text,
        mark,
    };
    let mut out = Vec::new();
    let before = off.saturating_sub(8) & !3;
    if before < off {
        let b = &image[before.min(image.len())..off.min(image.len())];
        out.extend(
            disasm(b, before)
                .into_iter()
                .enumerate()
                .map(|(i, t)| line(before + 4 * i, t, None)),
        );
    }
    let game = &image[off.min(image.len())..(off + game_len).min(image.len())];
    out.extend(
        disasm(game, off)
            .into_iter()
            .enumerate()
            .map(|(i, t)| line(off + 4 * i, t, Some("game"))),
    );
    out.extend(
        disasm(new, off)
            .into_iter()
            .enumerate()
            .map(|(i, t)| line(off + 4 * i, t, Some("cheat"))),
    );
    let after = off + game_len.max(new.len());
    let a = &image[after.min(image.len())..(after + 16).min(image.len())];
    out.extend(
        disasm(a, after)
            .into_iter()
            .enumerate()
            .map(|(i, t)| line(after + 4 * i, t, None)),
    );
    out
}

/// Whether a cheat fits a version. Without a dump a required cheat with a pattern counts as fitting, while the
/// evaluation leaves the cheat that needs it off with `requires:<id>`: that one fits as well.
fn fits_in(f: &MncfFile, vf: &library::VersionFit, i: usize) -> bool {
    let fit = &vf.cheats[i];
    fit.state == FitState::Fits
        || fit.reason.strip_prefix("requires:").is_some_and(|id| {
            f.cheat_index(id)
                .is_some_and(|j| j != i && vf.cheats[j].state == FitState::Fits)
        })
}

fn problems(f: &MncfFile, checked: Option<(&str, &Modules)>) -> Vec<Problem> {
    let mut out: Vec<Problem> = f
        .warnings
        .iter()
        .map(|w| Problem {
            cheat: None,
            name: f.name.clone(),
            severity: "warning",
            reason: String::new(),
            builds: vec![],
            fits: vec![],
            port: false,
            text: Some(w.clone()),
        })
        .collect();
    let fits: Vec<(String, library::VersionFit)> = f
        .builds
        .iter()
        .filter_map(|b| {
            let main = b.module("main")?;
            let modules = checked
                .filter(|(k, _)| *k == b.key)
                .map(|(_, m)| m.as_slice());
            Some((b.version.clone(), library::fit(f, main, modules)))
        })
        .collect();
    for (i, c) in f.cheats.iter().enumerate() {
        let name = c.name.clone().unwrap_or_else(|| c.id.clone());
        if let Some(p) = &c.problem {
            out.push(Problem {
                cheat: Some(i),
                name,
                severity: "error",
                reason: p.clone(),
                builds: vec![],
                fits: vec![],
                port: false,
                text: None,
            });
            continue;
        }
        let ok: Vec<String> = fits
            .iter()
            .filter(|(_, vf)| fits_in(f, vf, i))
            .map(|(v, _)| v.clone())
            .collect();
        let mut by_reason: Vec<Problem> = Vec::new();
        for (version, vf) in &fits {
            let fit = &vf.cheats[i];
            if !matches!(fit.state, FitState::StaysOff | FitState::NeedsPort) {
                continue;
            }
            if fits_in(f, vf, i) {
                continue;
            }
            let port = fit.state == FitState::NeedsPort;
            match by_reason
                .iter_mut()
                .find(|p| p.reason == fit.reason && p.port == port)
            {
                Some(p) => p.builds.push(version.clone()),
                None => by_reason.push(Problem {
                    cheat: Some(i),
                    name: name.clone(),
                    severity: "warning",
                    reason: fit.reason.clone(),
                    builds: vec![version.clone()],
                    fits: ok.clone(),
                    port,
                    text: None,
                }),
            }
        }
        out.extend(by_reason);
    }
    out
}

/// The live check of a text: problems of every cheat in every build, the places of the cheat in front, and with a
/// dump of the build picked, its patterns, `expect` bytes and the listing at each place.
pub fn check(state: &EditorState, req: &CheckRequest) -> Check {
    let f = match mncf::load(req.text.as_bytes(), None) {
        Ok(f) => f,
        Err(e) => {
            return Check {
                errors: 1,
                problems: vec![Problem {
                    cheat: None,
                    name: "The file".into(),
                    severity: "error",
                    reason: e.code,
                    builds: vec![],
                    fits: vec![],
                    port: false,
                    text: Some(e.message),
                }],
                ..Check::default()
            }
        }
    };
    let dumps = if req.dumps.is_empty() {
        Vec::new()
    } else {
        state.dumps(&req.dumps)
    };
    let dump_of = |key: &str| {
        let main = f.build(key)?.module("main")?;
        dumps
            .iter()
            .find(|d| f.platform.module_id_matches(main, &d.build_id))
    };
    let picked = req
        .build
        .clone()
        .filter(|b| f.build(b).is_some())
        .or_else(|| f.builds.first().map(|b| b.key.clone()));
    let modules = picked
        .as_deref()
        .and_then(dump_of)
        .map(|d| state.modules(d));
    let checked = picked.as_deref().zip(modules.as_ref());

    let mut out = Check {
        builds: f
            .builds
            .iter()
            .map(|b| BuildState {
                key: b.key.clone(),
                version: b.version.clone(),
                dump: dump_of(&b.key).is_some(),
            })
            .collect(),
        checked: checked.map(|(k, _)| k.to_string()),
        problems: problems(&f, checked),
        ..Check::default()
    };
    out.errors = out
        .problems
        .iter()
        .filter(|p| p.severity == "error")
        .count();
    out.warnings = out.problems.len() - out.errors;

    let Some(c) = req.cheat.and_then(|i| f.cheats.get(i)) else {
        return out;
    };
    let module_of = |key: Option<&str>, loc: &Location| -> Option<Module> {
        let (k, ms) = checked?;
        if key != Some(k) {
            return None;
        }
        let name = loc.module.as_deref()?;
        ms.iter()
            .find(|(n, _)| n == name)
            .map(|(_, m)| m.reader_module(0))
    };
    let builds: Vec<Option<&mncf::model::Build>> = if f.builds.is_empty() {
        vec![None]
    } else {
        f.builds.iter().map(Some).collect()
    };
    for (oi, op) in c.ops.iter().enumerate() {
        let (kind, expect, writes) = op_words(c, op);
        for b in &builds {
            let key = b.map(|b| b.key.as_str());
            let m = module_of(key, op.at());
            let r = resolve(op.at(), key, m.as_ref());
            out.places.push(PlaceRow {
                build: b.map(|b| b.version.clone()).unwrap_or_default(),
                op: oi,
                kind: kind.clone(),
                at: r.text,
                expect: expect.clone(),
                writes: writes.clone(),
                ok: r.ok && writes != "value-out-of-range",
            });
        }
    }

    let Some(key) = picked.as_deref() else {
        out.note = Some(
            "The file names no builds, so there is no dump to check its places against.".into(),
        );
        return out;
    };
    let version = f.build(key).map_or(key, |b| b.version.as_str());
    if checked.is_none() {
        out.note = Some(if req.dumps.is_empty() {
            format!("No dump folder is set, so there is no code of {} to list. The places in the table come from the file.", version)
        } else {
            format!("No dump of {} is in your dump folders, so there is no code to list. The places in the table come from the file.", version)
        });
        return out;
    }
    for (oi, op) in c.ops.iter().enumerate() {
        if !matches!(op, Op::Patch(_) | Op::Override(_)) {
            continue;
        }
        let (kind, _, _) = op_words(c, op);
        let mut d = OpDetail {
            op: oi,
            kind,
            pattern: None,
            pattern_ok: true,
            place: None,
            expect: None,
            expect_ok: true,
            listing: vec![],
            note: None,
        };
        let Some(m) = module_of(Some(key), op.at()) else {
            d.note = Some(format!(
                "The dump of {} has no module {}.",
                version,
                op.at().module.as_deref().unwrap_or("of that name")
            ));
            out.detail.push(d);
            continue;
        };
        let r = resolve(op.at(), Some(key), Some(&m));
        if let Some((words, ok)) = r.pattern {
            d.pattern = Some(words);
            d.pattern_ok = ok;
        }
        let expect = match op {
            Op::Patch(p) => Some(p.expect.clone()),
            Op::Override(o) => o.expect.clone(),
            _ => None,
        };
        let Some(off) = r.offset else {
            d.note = Some(if r.ok {
                "The place is only known while the game runs.".into()
            } else {
                r.text.clone()
            });
            out.detail.push(d);
            continue;
        };
        d.place = Some(format!(
            "{}+0x{:X}",
            op.at().module.as_deref().unwrap_or("main"),
            off
        ));
        let new = new_bytes(c, op).unwrap_or_default();
        let len = expect.as_ref().map_or(new.len(), Vec::len);
        let image: &[u8] = m.data.as_deref().map_or(&[][..], |v| v.as_slice());
        if off + len > image.len() {
            d.expect = Some("the place is outside the module".into());
            d.expect_ok = false;
            out.detail.push(d);
            continue;
        }
        let there = &image[off..off + len];
        if let Some(e) = &expect {
            (d.expect, d.expect_ok) = if there == e.as_slice() {
                (Some("bytes are there".into()), true)
            } else if there == new.as_slice() {
                (Some("already patched".into()), true)
            } else {
                (Some("other bytes there: expect-mismatch".into()), false)
            };
        }
        d.listing = listing(&m, off, len, &new);
        out.detail.push(d);
    }
    out
}

/// A cheat file as the editor opens it.
#[derive(Debug, Serialize)]
pub struct FileText {
    pub text: String,
    /// When the file was last changed, in ms since 1970, where the system says.
    pub modified: Option<u64>,
}

/// Reads a cheat file as text. The editor works on text; bytes that are no text cannot be edited.
pub fn read_text(path: &Path) -> Result<FileText, String> {
    let data = std::fs::read(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    if data.len() > mncf::MAX_FILE {
        return Err(format!(
            "{} is larger than a cheat file can be",
            path.display()
        ));
    }
    let text = mncf::decode(&data).map_err(|e| e.message)?;
    let modified = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64);
    Ok(FileText { text, modified })
}

/// Saves the text: to a file beside it first, then in its place, so a failed write leaves the old file whole.
pub fn save(path: &Path, text: &str) -> Result<(), String> {
    let name = path
        .file_name()
        .ok_or("the path names no file")?
        .to_string_lossy();
    let tmp = path.with_file_name(format!(".{}.saving", name));
    std::fs::write(&tmp, text.as_bytes()).map_err(|e| format!("{}: {}", tmp.display(), e))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {}", path.display(), e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made up: title, build IDs, patterns and bytes.
    const FILE: &str = "format = \"mncf/1\"\nname = \"Lumen Drift cheats\"\nextensions = { optional = [\"arm64-imm/1\"] }\n\n[game]\nplatform = \"switch\"\nid = \"0100000000ABC000\"\n\n\
[builds.\"1.0.0\"]\nmodules = { main = \"A1B2C3D4E5F60718\" }\n\n[builds.\"1.0.2\"]\nmodules = { main = \"1122334455667788\" }\n\n\
[[cheat]]\nid = \"speed\"\nname = \"Run speed\"\ngroup = \"Player\"\nhold = \"ZL\"\n\n  [cheat.values.speed]\n  type = \"f32\"\n  default = 2.0\n\n  [[cheat.patch]]\n\
\x20 at = { module = \"main\", find = \"00 10 2E 1E ?? ?? ?? 1E\" }\n  expect = \"00 10 2E 1E\"\n  encode = { insn = \"fmov\", width = 32, rd = 0, value = \"$speed\" }\n\n\
[[cheat]]\nid = \"items\"\nname = \"Item counts\"\ngroup = \"Items\"\nrequires = [\"speed\"]\n\n  [[cheat.write]]\n  at = { module = \"main\", offsets = { \"1.0.2\" = 0x3BC2000 }, path = [0x18] }\n  type = \"u16\"\n  value = 99\n";

    fn set(cheat: usize, key: &[&str], value: Option<Val>) -> Edit {
        Edit::Set {
            cheat,
            key: key.iter().map(|k| k.to_string()).collect(),
            value,
        }
    }

    #[test]
    fn the_file_is_in_the_library_layout() {
        assert_eq!(mncf::write::dumps(&mncf::parse_toml(FILE).unwrap()), FILE);
    }

    #[test]
    fn parse_gives_the_form_its_cheats() {
        let m = parse(FILE).model.unwrap();
        assert_eq!(m.builds.len(), 2);
        let speed = &m.cheats[0];
        assert_eq!(
            (
                speed.name.as_str(),
                speed.hold.as_deref(),
                speed.run.as_str()
            ),
            ("Run speed", Some("ZL"), "on")
        );
        let v = &speed.values[0];
        assert_eq!(
            (v.default.as_str(), v.encode.as_deref()),
            ("2.0", Some("fmov"))
        );
        assert_eq!(
            v.steps,
            ["1.0", "1.25", "1.5", "1.75", "2.0", "2.5", "3.0", "3.5", "4.0"]
        );
        assert!(parse("name = ").error.is_some());
    }

    #[test]
    fn fmov_steps_hold_only_what_fmov_can() {
        let steps = fmov_steps(2.0, None, None, 9);
        assert_eq!(steps.len(), 9);
        assert!(steps.contains(&2.0));
        for s in &steps {
            assert!(
                mncf::encode::fmov_imm8(Num::Float(*s)).is_some(),
                "{} is no fmov value",
                s
            );
        }
        assert!(!fmov_values(1).contains(&2.1));
        assert_eq!(fmov_steps(1.0, Some(0.5), Some(1.0), 9).last(), Some(&1.0));
        assert!(fmov_steps(1.0625, None, None, 9).contains(&1.0625)); // the default stays pickable
        assert!(fmov_steps(-2.0, None, None, 9).iter().all(|v| *v < 0.0));
    }

    #[test]
    fn a_form_change_moves_only_its_line() {
        let e = edit(FILE, set(0, &["name"], Some(Val::Str("Run faster".into())))).unwrap();
        assert!(!e.reformatted);
        assert_eq!(
            e.text,
            FILE.replace("name = \"Run speed\"", "name = \"Run faster\"")
        );
        assert_eq!(e.parsed.model.unwrap().cheats[0].name, "Run faster");
        // and the source reads back into the same form
        assert_eq!(parse(&e.text).model.unwrap().cheats[0].name, "Run faster");
    }

    #[test]
    fn values_keys_and_removal() {
        let e = edit(
            FILE,
            set(
                0,
                &["values", "speed", "default"],
                Some(Val::Num("1".into())),
            ),
        )
        .unwrap();
        assert!(e.text.contains("  default = 1.0\n"), "{}", e.text);
        let e = edit(&e.text, set(0, &["hold"], None)).unwrap();
        assert!(!e.text.contains("hold"));
        let e = edit(&e.text, set(0, &["run"], Some(Val::Str("timed".into())))).unwrap();
        let e = edit(&e.text, set(0, &["duration"], Some(Val::Num("10".into())))).unwrap();
        assert!(
            e.text.contains("run = \"timed\"\nduration = 10.0\n"),
            "{}",
            e.text
        );
        let e = edit(
            &e.text,
            set(0, &["tags"], Some(Val::Strs(vec!["cosmetic".into()]))),
        )
        .unwrap();
        assert_eq!(e.parsed.model.unwrap().cheats[0].tags, ["cosmetic"]);
        let e = edit(&e.text, set(1, &["write"], None)).unwrap();
        assert_eq!(
            e.parsed.model.unwrap().cheats[1].problem.as_deref(),
            Some("invalid")
        );
        assert!(edit(FILE, set(5, &["name"], None)).is_err());
        assert!(edit(
            FILE,
            set(
                0,
                &["values", "speed", "default"],
                Some(Val::Num("fast".into()))
            )
        )
        .is_err());
        assert!(edit("name = ", set(0, &["name"], None)).is_err());
    }

    #[test]
    fn add_cheat_takes_a_free_id() {
        let e = edit(
            FILE,
            Edit::AddCheat {
                group: Some("Player".into()),
            },
        )
        .unwrap();
        assert_eq!(e.cheat, 2);
        let e = edit(&e.text, Edit::AddCheat { group: None }).unwrap();
        let m = e.parsed.model.unwrap();
        assert_eq!(
            (m.cheats[2].id.as_str(), m.cheats[3].id.as_str()),
            ("new-cheat", "new-cheat-2")
        );
        assert_eq!(m.cheats[2].group.as_deref(), Some("Player"));
        assert_eq!(m.cheats[3].problem.as_deref(), Some("invalid")); // no operation yet
    }

    #[test]
    fn hand_written_text_is_told_when_the_layout_changes_it() {
        let hand = FILE.replace(
            "name = \"Lumen Drift cheats\"\n",
            "name = \"Lumen Drift cheats\" # made up\n",
        );
        let e = edit(&hand, set(0, &["name"], Some(Val::Str("Run".into())))).unwrap();
        assert!(e.reformatted);
        assert!(!e.text.contains("# made up"));
    }

    #[test]
    fn check_without_dumps_lists_places_and_problems() {
        let st = EditorState::default();
        let c = check(
            &st,
            &CheckRequest {
                text: FILE.into(),
                cheat: Some(1),
                build: None,
                dumps: vec![],
            },
        );
        assert_eq!((c.errors, c.checked.as_deref()), (0, None));
        let p = c.problems.iter().find(|p| p.cheat == Some(1)).unwrap();
        assert_eq!(
            (p.reason.as_str(), p.builds.as_slice(), p.port),
            ("build-unknown", &["1.0.0".to_string()][..], true)
        );
        assert_eq!(p.fits, ["1.0.2"]);
        // speed has a pattern, so without a dump it fits, and so does what requires it
        assert!(
            !c.problems.iter().any(|p| p.reason.starts_with("requires:")),
            "{:?}",
            c.problems
        );
        assert_eq!(c.places.len(), 2);
        assert_eq!(c.places[1].at, "main+0x3BC2000, path 0x18");
        assert!(!c.places[0].ok);
        assert!(c.note.as_deref().unwrap().contains("No dump folder"));

        let c = check(
            &st,
            &CheckRequest {
                text: FILE.into(),
                cheat: Some(0),
                build: Some("1.0.2".into()),
                dumps: vec![],
            },
        );
        assert_eq!(c.places[0].at, "main, pattern");
        assert_eq!(c.places[0].expect, "fmov s0, #1.0");
        assert_eq!(c.places[0].writes, "fmov s0, #2.0");

        let bad = check(
            &st,
            &CheckRequest {
                text: "name = ".into(),
                cheat: None,
                build: None,
                dumps: vec![],
            },
        );
        assert_eq!((bad.errors, bad.problems[0].severity), (1, "error"));
    }

    /// A made-up NSO with an uncompressed text segment, in a dump folder `<tmp>/0100000000ABC000/exefs/main`.
    fn dump(dir: &Path, build_id: [u8; 8], code: &[u8]) {
        let exefs = dir.join("0100000000ABC000").join("exefs");
        std::fs::create_dir_all(&exefs).unwrap();
        let mut nso = vec![0u8; 0x100];
        nso[..4].copy_from_slice(b"NSO0");
        let size = code.len() as u32;
        // text segment: file offset 0x100, memory offset 0, size; rodata and data empty after it
        nso[0x10..0x14].copy_from_slice(&0x100u32.to_le_bytes());
        nso[0x18..0x1C].copy_from_slice(&size.to_le_bytes());
        for h in [0x20usize, 0x30] {
            nso[h..h + 4].copy_from_slice(&(0x100 + size).to_le_bytes());
            nso[h + 4..h + 8].copy_from_slice(&size.to_le_bytes());
        }
        nso[0x40..0x48].copy_from_slice(&build_id);
        nso.extend_from_slice(code);
        std::fs::write(exefs.join("main"), nso).unwrap();
    }

    #[test]
    fn check_with_a_dump_lists_the_code() {
        let tmp = std::env::temp_dir().join(format!("mistel-editor-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let mut code = Vec::new();
        for w in [
            0xBD402E61u32,
            0x1E202028,
            0x1E2E1000,
            0x1E200821,
            0xBD002E61,
            0x94000010,
            0xD65F03C0,
        ] {
            code.extend_from_slice(&w.to_le_bytes());
        }
        code.resize(0x100, 0);
        dump(
            &tmp,
            [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88],
            &code,
        );
        let st = EditorState::default();
        let c = check(
            &st,
            &CheckRequest {
                text: FILE.into(),
                cheat: Some(0),
                build: Some("1.0.2".into()),
                dumps: vec![tmp.clone()],
            },
        );
        let _ = std::fs::remove_dir_all(&tmp);
        assert_eq!(c.checked.as_deref(), Some("1.0.2"), "{:?}", c.note);
        assert!(c.builds.iter().any(|b| b.key == "1.0.2" && b.dump));
        let d = &c.detail[0];
        assert_eq!(
            (
                d.pattern.as_deref(),
                d.place.as_deref(),
                d.expect.as_deref()
            ),
            (
                Some("found once"),
                Some("main+0x8"),
                Some("bytes are there")
            )
        );
        let lines: Vec<(&str, &str, Option<&str>)> = d
            .listing
            .iter()
            .map(|l| (l.addr.as_str(), l.text.as_str(), l.mark))
            .collect();
        assert_eq!(lines[0], ("000000", "ldr s1, [x19, #0x2c]", None));
        assert_eq!(lines[2], ("000008", "fmov s0, #1.0", Some("game")));
        assert_eq!(lines[3], ("000008", "fmov s0, #2.0", Some("cheat")));
        assert_eq!(lines[6], ("000014", "bl 0x54", None));
        assert_eq!(
            c.places.iter().find(|p| p.build == "1.0.2").unwrap().at,
            "main+0x8, pattern"
        );
    }

    #[test]
    fn save_writes_the_text_whole() {
        let tmp =
            std::env::temp_dir().join(format!("mistel-editor-save-{}.mncf", std::process::id()));
        std::fs::write(&tmp, "old").unwrap();
        save(&tmp, FILE).unwrap();
        assert_eq!(read_text(&tmp).unwrap().text, FILE);
        std::fs::write(&tmp, b"a\r\nb").unwrap();
        assert!(read_text(&tmp).is_err());
        let _ = std::fs::remove_file(&tmp);
    }
}
