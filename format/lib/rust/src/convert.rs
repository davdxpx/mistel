//! Converts Atmosphère cheat files to `.mncf`, IPS, IPS32 and IPSwitch patch files to `.mncf`, and `.mncf` back to
//! Atmosphère for one build (spec, section 15).
//!
//! Every cheat keeps its code as a `raw/1` entry. Where the code is plain writes, it also gets core operations: a
//! write into the main module's code becomes a patch, one into data or a region a write, a pointer chain a `path`, a
//! button block `hold`, a memory condition `when`, a `movz` or `fmov` a value the player sets (`arm64-imm/1`). With
//! the code module, patches get `expect` from it and a pattern instead of a fixed offset wherever the bytes mean the
//! same at another place. Several files for builds of the same game become one file with all their builds.
//!
//! The `asm` fields of the Python converter need a disassembler; this converter fills them only where the caller gives
//! one ([`Options::disasm`]), and leaves them out otherwise, as the Python one does without Capstone.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

use regex::bytes::Regex;

use crate::arm64;
use crate::atmosphere::{self as atm, Derived, Entry, Place as AtmPlace, Store, Unclear};
use crate::encode;
use crate::evaluate::{find_all, value_of, Choices};
use crate::model::{Amount, CondValue, LocKind, Location, MncfFile, Op, WriteValue};
use crate::module::CodeModule;
use crate::patches;
use crate::pattern::make_pattern;
use crate::scalar::{self, fits, hex_bytes, type_size};
use crate::value::{py_eq, repr_eq, Num, Table, Value};
use crate::write::dumps;

/// Sources that cannot become one file. `code` is `source`, `atmosphere` (a file that is not an Atmosphère cheat
/// file), `patch` (one that is no patch file), or `error` for arguments a caller got wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvertError {
    pub code: String,
    pub message: String,
}

impl ConvertError {
    fn new(code: &str, message: impl Into<String>) -> ConvertError {
        ConvertError { code: code.to_string(), message: message.into() }
    }
}

impl std::fmt::Display for ConvertError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ConvertError {}

type R<T> = Result<T, ConvertError>;

fn rx(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("a valid pattern"))
}

// The patterns of the Python converter, with its flags re.I and re.A: ASCII classes and ASCII case.
fn restore_name() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i-u)\b(restore|restores|original|vanilla)\b|\boff\W*\z")
}
fn credit_name() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(
        &C,
        r"(?i-u)credit|made by|created by|written by|cheats? by|codes? by|patch(?:es)? by|thanks|www\.|https?:|\.com\b|\.org\b|\.net\b|discord|patreon|\bTID\s*=|\bBID\s*=",
    )
}
fn link() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i-u)^(?:www\.|https?:|\.com\b|\.org\b|\.net\b)")
}
fn author() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i-u)\bby\s+(.+)|\bcredits?\s*[:=]\s*(.+)")
}
fn platform_rx() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i-u)^(.+?)\s*(?:\s(?:on|at|from)\s|@|\()\s*(.+?)\)?\z")
}
fn site() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i-u)(?:https?://)?(?:www\.)?([A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,})")
}
fn decoration() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i-u)^[\s\-=*~#_.:+<>|]+|[\s\-=*~#_.:+<>|]+\z")
}
fn edizon() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i-u)^--\s*section\s*(start|end)\s*:\s*(.*?)\s*--\z")
}
fn not_a_name() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?i-u)^(all credited|all credits?|everyone|everybody|unknown|anonymous|various|(the )?community|n/?a)\z")
}
fn and_split() -> &'static Regex {
    static C: OnceLock<Regex> = OnceLock::new();
    rx(&C, r"(?-u)\s+&\s+|\s+and\s+")
}

fn search(r: &Regex, text: &str) -> bool {
    r.is_match(text.as_bytes())
}

fn group(caps: &regex::bytes::Captures, i: usize) -> Option<String> {
    caps.get(i).map(|m| String::from_utf8_lossy(m.as_bytes()).into_owned())
}

/// The text with the decoration at its start and end taken away.
fn undecorate(text: &str) -> String {
    String::from_utf8_lossy(&decoration().replace_all(text.as_bytes(), &b""[..])).into_owned()
}

/// Python's `str.strip(chars)`.
fn strip_chars<'a>(s: &'a str, chars: &str) -> &'a str {
    s.trim_matches(|c| chars.contains(c))
}

const GROUP_END: [u32; 1] = [0x2000_0001];

/// One Atmosphère cheat file: the build ID of the main module it is for, its text, and what else is known.
#[derive(Debug, Clone)]
pub struct Source {
    pub build_id: String,
    pub text: String,
    /// The version the player sees, which also names the build in the file.
    pub version: Option<String>,
    /// The main module of that build, for expect and patterns.
    pub module: Option<CodeModule>,
    /// The build's name in the file; default: the version, else the build ID.
    pub build_key: Option<String>,
}

/// ARM64 instructions as text for the bytes at an offset of the module, `None` where they are not whole instructions:
/// the caller's disassembler, for the `asm` fields.
pub type Disasm = fn(&[u8], u64) -> Option<String>;

/// What a conversion gives the converted file.
#[derive(Debug, Clone)]
pub struct Options {
    pub game_id: String,
    pub platform: String,
    pub game_name: Option<String>,
    /// The file's title.
    pub name: Option<String>,
    /// Where the files came from, such as a ZIP or folder name.
    pub origin: Option<String>,
    /// The authors to name where the files credit nobody.
    pub authors: Option<Vec<String>>,
    /// Fill `asm` fields, where `disasm` is given.
    pub asm: bool,
    /// The disassembler for the `asm` fields; this library has none of its own.
    pub disasm: Option<Disasm>,
    /// Turn movz and fmov patches into values the player sets.
    pub values: bool,
}

impl Options {
    pub fn new(game_id: &str) -> Options {
        Options {
            game_id: game_id.to_string(),
            platform: "switch".into(),
            game_name: None,
            name: None,
            origin: None,
            authors: None,
            asm: true,
            disasm: None,
            values: true,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CheatReport {
    pub id: String,
    pub name: String,
    pub build: String,
    /// pattern, build, raw, restore or unreadable.
    pub outcome: String,
    pub why: String,
    pub patterns: usize,
    /// Operations that keep offsets for this build.
    pub fixed: usize,
    pub values: usize,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub cheats: Vec<CheatReport>,
    pub groups: Vec<String>,
    pub credits: Vec<String>,
    pub warnings: Vec<String>,
    /// Lines of the sources that are neither names nor code.
    pub notes: Vec<String>,
    /// Names of entries whose code could not be read.
    pub unreadable: Vec<String>,
}

impl Report {
    pub fn count(&self, outcome: &str) -> usize {
        self.cheats.iter().filter(|c| c.outcome == outcome).count()
    }
}

#[derive(Debug, Clone)]
pub struct Conversion {
    pub doc: Table,
    pub text: String,
    pub report: Report,
}

pub fn slug(name: &str, taken: &mut HashSet<String>) -> String {
    let mut base = String::new();
    let mut dash = false;
    for ch in name.to_lowercase().chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            base.push(ch);
            dash = false;
        } else if !dash {
            base.push('-');
            dash = true;
        }
    }
    let mut base = base.trim_matches('-').to_string();
    if base.is_empty() {
        base = "cheat".into();
    }
    if !base.starts_with(|c: char| c.is_ascii_lowercase()) {
        base = format!("cheat-{}", base);
    }
    let base: String = base.chars().take(48).collect::<String>().trim_end_matches('-').to_string();
    let mut out = base.clone();
    let mut n = 2;
    while taken.contains(&out) {
        out = format!("{}-{}", base, n);
        n += 1;
    }
    taken.insert(out.clone());
    out
}

/// The people that credit lines name: what follows "by" or "credits:", up to a comma or the end. A person named
/// with the platform they posted on ("Ann on GBAtemp", "Ann @ GBAtemp") is written "Ann (GBAtemp)".
pub fn authors_of(credits: &[String]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for line in credits {
        let Some(m) = author().captures(line.as_bytes()) else { continue };
        let found = group(&m, 1).or_else(|| group(&m, 2)).unwrap_or_default();
        let text = found.split([',', '!', ';', '|']).next().unwrap_or("").trim_matches(crate::platforms::is_py_space);
        let parts: Vec<String> =
            and_split().split(text.as_bytes()).map(|p| String::from_utf8_lossy(p).into_owned()).collect();
        for part in parts {
            let mut name = strip_chars(&part, " .").to_string();
            if let Some(on) = platform_rx().captures(name.as_bytes()) {
                let who = group(&on, 1).unwrap_or_default();
                let place = group(&on, 2).unwrap_or_default();
                name = format!("{} ({})", who.trim_matches(crate::platforms::is_py_space), strip_chars(&place, " .()"));
            }
            if !name.is_empty() && !search(link(), &name) && !search(not_a_name(), &name) && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// The website the credit lines name, as a lower-case domain without www, or None.
pub fn site_of(credits: &[String]) -> Option<String> {
    credits
        .iter()
        .find_map(|line| site().captures(line.as_bytes()).and_then(|m| group(&m, 1)))
        .map(|s| s.to_ascii_lowercase())
}

// ---- one file

struct Item {
    name: String,
    master: bool,
    group: Option<String>,
    entry: Entry,
    derived: Result<Derived, Unclear>,
}

/// The entries of a file with code, their groups, and the credit lines.
fn read_items(src: &Source, report: &mut Report, key: &str) -> R<Vec<Item>> {
    let mut items = Vec::new();
    let mut group: Option<String> = None;
    let mut notes = Vec::new();
    let entries = atm::parse(&src.text, Some(&mut notes)).map_err(|e| ConvertError::new("atmosphere", e.0))?;
    for e in entries {
        if !e.broken.is_empty() {
            report.unreadable.push(e.name.clone());
            report.cheats.push(CheatReport {
                name: e.name.clone(),
                build: key.to_string(),
                outcome: "unreadable".into(),
                why: format!("lines that mix code with other text: {}", e.broken.join("; ")),
                ..Default::default()
            });
            continue;
        }
        let noop = e.words.is_empty() || atm::is_noop(&e);
        let section = if noop { edizon().captures(e.name.as_bytes()) } else { None };
        if let Some(sec) = section {
            if group_text(&sec, 1).eq_ignore_ascii_case("start") {
                let g = undecorate(&group_text(&sec, 2)).replace('/', "-");
                let g = crate::schema::py_strip(&g).to_string();
                group = if g.is_empty() { None } else { Some(g) };
                if let Some(g) = &group {
                    if !report.groups.contains(g) {
                        report.groups.push(g.clone());
                    }
                }
            } else {
                group = None;
            }
            continue;
        }
        if noop {
            if search(credit_name(), &e.name) {
                if !report.credits.contains(&e.name) {
                    report.credits.push(e.name.clone());
                }
            } else if e.words == GROUP_END {
                group = None;
            } else if !e.master {
                let cleaned = undecorate(&e.name).replace('/', "-");
                let cleaned = crate::schema::py_strip(&cleaned).to_string();
                group = if cleaned.is_empty() { None } else { Some(cleaned) };
                if let Some(g) = &group {
                    if !report.groups.contains(g) {
                        report.groups.push(g.clone());
                    }
                }
            }
            continue;
        }
        items.push(Item {
            name: e.name.clone(),
            master: e.master,
            group: group.clone(),
            entry: e,
            derived: Err(Unclear { why: String::new(), code: None }),
        });
    }
    for (_, line) in notes {
        if !report.notes.contains(&line) {
            report.notes.push(line);
        }
    }
    let mut written: HashSet<u32> = HashSet::new();
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&i| !items[i].master);
    for i in order {
        match atm::derive(&items[i].entry) {
            Err(u) => {
                written.extend(atm::registers_written(&items[i].entry));
                items[i].derived = Err(u);
            }
            Ok(d) => {
                let writes = d.writes.clone();
                items[i].derived = if d.reads.iter().any(|r| written.contains(r)) {
                    Err(Unclear { why: "it reads a register that an earlier cheat sets".into(), code: None })
                } else {
                    Ok(d)
                };
                written.extend(writes);
            }
        }
    }
    Ok(items)
}

fn group_text(c: &regex::bytes::Captures, i: usize) -> String {
    group(c, i).unwrap_or_default()
}

type Originals = Vec<((u64, u32), Vec<u8>)>;

/// The original bytes at a place of the main module: from the module, else from the file's own restore code.
fn original(module: Option<&CodeModule>, originals: &Originals, offset: u64, width: usize) -> Option<Vec<u8>> {
    if let Some(m) = module {
        if !m.excluded(offset as usize, width) {
            return Some(m.bytes(offset as usize, width).to_vec());
        }
    }
    let mut out = Vec::new();
    for i in 0..width as u64 {
        let at = offset.checked_add(i)?;
        let found = originals.iter().find(|((off, w), _)| *off <= at && (at as u128) < *off as u128 + *w as u128)?;
        out.push(found.1[(at - found.0 .0) as usize]);
    }
    Some(out)
}

fn in_code(module: &CodeModule, offset: u64, width: u32) -> bool {
    let ok = |o: Option<u64>| o.is_some_and(|o| matches!(module.section_of(o as usize), Some("code" | "rodata")));
    ok(Some(offset)) && ok(offset.checked_add(width as u64 - 1))
}

fn main_plain(s: &Store) -> bool {
    s.place.region == "main" && !s.place.has_path()
}

/// The entries that only put back original code, and the original bytes the file's code gives.
fn restores(items: &[Item], module: Option<&CodeModule>) -> (HashSet<usize>, Originals) {
    let mut originals: Originals = Vec::new();
    let mut restore = HashSet::new();
    let set_default = |originals: &mut Originals, k: (u64, u32), v: Vec<u8>| {
        if !originals.iter().any(|(x, _)| *x == k) {
            originals.push((k, v));
        }
    };
    for (idx, it) in items.iter().enumerate() {
        let Ok(d) = &it.derived else { continue };
        if d.stores.is_empty() {
            continue;
        }
        if let Some(released) = &d.released {
            for s in released {
                if main_plain(s) {
                    set_default(&mut originals, (s.place.offset, s.width), s.data());
                }
            }
        }
        if d.keys != 0 || d.condition.is_some() || d.stores.iter().any(|s| !main_plain(s)) {
            continue;
        }
        if let Some(m) = module {
            if !d.stores.iter().any(|s| m.excluded(s.place.offset as usize, s.width as usize)) {
                if d.stores.iter().all(|s| {
                    in_code(m, s.place.offset, s.width)
                        && m.bytes(s.place.offset as usize, s.width as usize) == s.data()
                }) {
                    restore.insert(idx);
                }
                continue;
            }
        }
        if search(restore_name(), &it.name) {
            let mut others: BTreeSet<u64> = BTreeSet::new();
            for (j, other) in items.iter().enumerate() {
                if j != idx {
                    others.extend(atm::main_offsets(&other.entry));
                }
            }
            if d.stores.iter().all(|s| others.contains(&s.place.offset)) {
                restore.insert(idx);
                for s in &d.stores {
                    let k = (s.place.offset, s.width);
                    match originals.iter_mut().find(|(x, _)| *x == k) {
                        Some(slot) => slot.1 = s.data(),
                        None => originals.push((k, s.data())),
                    }
                }
            }
        }
    }
    (restore, originals)
}

fn signed_step(p: u64) -> i128 {
    p as i64 as i128
}

fn location(place: &AtmPlace, key: &str) -> Table {
    let mut offsets = Table::new();
    offsets.insert(key, Value::Int(place.offset as i128));
    let mut loc = Table::new();
    if place.region == "main" {
        loc.insert("module", Value::from("main"));
    } else {
        loc.insert("region", Value::from(place.region.as_str()));
    }
    loc.insert("offsets", Value::Table(offsets));
    if let Some(path) = place.path.as_ref().filter(|p| !p.is_empty()) {
        loc.insert("path", Value::Array(path.iter().map(|&p| Value::Int(signed_step(p))).collect()));
    }
    loc
}

fn merge_runs(stores: &[&Store]) -> Vec<(u64, Vec<u8>)> {
    let mut runs: Vec<(u64, Vec<u8>)> = Vec::new();
    for s in stores {
        match runs.last_mut() {
            Some((off, data)) if off.checked_add(data.len() as u64) == Some(s.place.offset) => data.extend(s.data()),
            _ => runs.push((s.place.offset, s.data())),
        }
    }
    runs
}

fn fmov_value(imm8: u32) -> f64 {
    let sign = if imm8 & 0x80 != 0 { -1.0 } else { 1.0 };
    let cd = ((imm8 >> 4) & 3) as i32;
    let e = if imm8 & 0x40 == 0 { cd + 1 } else { cd - 3 };
    sign * (16 + (imm8 & 15)) as f64 / 16.0 * 2f64.powi(e)
}

/// The `encode` table and the value's type for new bytes that are one movz, a movz and a movk, or one fmov with an
/// immediate, else None.
fn encode_of(data: &[u8]) -> Option<(Table, &'static str)> {
    let words: Vec<u32> = data.chunks(4).map(|c| arm64::word(c, 0)).collect();
    let mut t = Table::new();
    if data.len() == 4 && words[0] & 0x7FE0_0000 == 0x5280_0000 {
        let w = words[0];
        t.insert("insn", Value::from("movz"));
        t.insert("width", Value::Int(if w >> 31 != 0 { 64 } else { 32 }));
        t.insert("rd", Value::Int((w & 31) as i128));
        t.insert("value", Value::Int(((w >> 5) & 0xFFFF) as i128));
        return Some((t, "u16"));
    }
    if data.len() == 8
        && words[0] & 0x7FE0_0000 == 0x5280_0000
        && words[1] & 0x7FE0_0000 == 0x72A0_0000
        && words[0] >> 31 == words[1] >> 31
        && words[0] & 31 == words[1] & 31
    {
        let (lo, hi) = ((words[0] >> 5) & 0xFFFF, (words[1] >> 5) & 0xFFFF);
        t.insert("insn", Value::from("movz-movk"));
        t.insert("width", Value::Int(if words[0] >> 31 != 0 { 64 } else { 32 }));
        t.insert("rd", Value::Int((words[0] & 31) as i128));
        t.insert("value", Value::Int((hi << 16 | lo) as i128));
        return Some((t, "u32"));
    }
    if data.len() == 4 && words[0] & 0xFF20_1FE0 == 0x1E20_1000 && (words[0] >> 22) & 3 <= 1 {
        let w = words[0];
        let double = (w >> 22) & 3 == 1;
        t.insert("insn", Value::from("fmov"));
        t.insert("width", Value::Int(if double { 64 } else { 32 }));
        t.insert("rd", Value::Int((w & 31) as i128));
        t.insert("value", Value::Float(fmov_value((w >> 13) & 0xFF)));
        return Some((t, if double { "f64" } else { "f32" }));
    }
    None
}

/// One converted cheat of one file, before cheats of several builds are merged.
struct CCheat {
    name: String,
    master: bool,
    group: Option<String>,
    key: String,
    /// Its report, in the conversion's report.
    rep: usize,
    hold: Option<String>,
    /// Buttons of a block that patches without an else branch: run = "action".
    press: Option<String>,
    needs_master: bool,
    /// (kind, table) in order.
    ops: Vec<(String, Table)>,
    values: Table,
    raw: Option<Table>,
    default: bool,
}

/// The main module byte ranges a master entry writes, or None when it is not known what it writes.
fn master_ranges(master: Option<&Item>) -> Option<Vec<(u64, u64)>> {
    let Some(m) = master else { return Some(Vec::new()) };
    let d = m.derived.as_ref().ok()?;
    Some(
        d.stores
            .iter()
            .chain(d.released.iter().flatten())
            .filter(|s| main_plain(s))
            .map(|s| (s.place.offset, s.place.offset.saturating_add(s.width as u64)))
            .collect(),
    )
}

/// Whether a cheat depends on the master entry of its file: it reads registers the master sets, or it touches,
/// reads through or branches into bytes the master writes. A cheat that stays raw code, or a master whose effect is
/// not known, counts as dependent, as in Atmosphère, where the master always runs first.
fn depends(it: &Item, c: &CCheat, master: Option<&Item>, ranges: &Option<Vec<(u64, u64)>>) -> bool {
    let Some(master) = master else { return false };
    let (Some(ranges), Ok(d)) = (ranges, &it.derived) else { return true };
    if c.ops.is_empty() {
        return true;
    }
    if let Ok(md) = &master.derived {
        if d.reads.iter().any(|r| md.writes.contains(r)) {
            return true;
        }
    }
    let inside =
        |offset: i128, width: i128| ranges.iter().any(|&(lo, hi)| (lo as i128) < offset + width && offset < hi as i128);
    let mut places: Vec<(&AtmPlace, u32)> =
        d.stores.iter().chain(d.released.iter().flatten()).map(|s| (&s.place, s.width)).collect();
    if let Some(cond) = &d.condition {
        places.push((&cond.place, cond.width));
    }
    for (place, width) in places {
        if place.region != "main" {
            continue;
        }
        if inside(place.offset as i128, if place.has_path() { 8 } else { width as i128 }) {
            return true;
        }
    }
    for s in &d.stores {
        if main_plain(s) && s.place.offset % 4 == 0 {
            let data = s.data();
            for i in (0..data.len() - data.len() % 4).step_by(4) {
                let target = arm64::pc_relative_target(arm64::word(&data, i), s.place.offset as i128 + i as i128);
                if target.is_some_and(|t| inside(t, 4)) {
                    return true;
                }
            }
        }
    }
    false
}

fn convert_one(src: &Source, key: &str, report: &mut Report, values: bool, asm: Option<Disasm>) -> R<Vec<CCheat>> {
    let module = src.module.as_ref();
    let items = read_items(src, report, key)?;
    let (restore, originals) = restores(&items, module);
    let master = items.iter().enumerate().find(|(i, it)| it.master && !restore.contains(i)).map(|(_, it)| it);
    let ranges = master_ranges(master);
    let mut out = Vec::new();
    for (idx, it) in items.iter().enumerate() {
        let rep_index = report.cheats.len();
        report.cheats.push(CheatReport {
            name: it.name.clone(),
            build: key.to_string(),
            outcome: "raw".into(),
            ..Default::default()
        });
        if restore.contains(&idx) {
            let rep = &mut report.cheats[rep_index];
            rep.outcome = "restore".into();
            rep.why = "it only puts back the original code".into();
            continue;
        }
        let mut raw = Table::new();
        raw.insert("syntax", Value::from("atmosphere"));
        raw.insert("build", Value::from(key));
        raw.insert("code", Value::Str(it.entry.code()));
        let mut c = CCheat {
            name: it.name.clone(),
            master: it.master,
            group: it.group.clone(),
            key: key.to_string(),
            rep: rep_index,
            hold: None,
            press: None,
            needs_master: false,
            ops: Vec::new(),
            values: Table::new(),
            raw: Some(raw),
            default: false,
        };
        match &it.derived {
            Err(u) => report.cheats[rep_index].why = u.why.clone(),
            Ok(d) => match core(&mut c, d, module, &originals, (values, asm), &mut report.cheats[rep_index]) {
                Ok(()) => {
                    let rep = &mut report.cheats[rep_index];
                    rep.outcome = if rep.patterns > 0 && rep.fixed == 0 { "pattern" } else { "build" }.into();
                }
                Err(u) => {
                    c.ops.clear();
                    c.values = Table::new();
                    c.hold = None;
                    c.press = None;
                    let rep = &mut report.cheats[rep_index];
                    rep.why = u.why;
                    rep.outcome = "raw".into();
                    rep.patterns = 0;
                    rep.fixed = 0;
                    rep.values = 0;
                    rep.notes.clear();
                }
            },
        }
        if !it.master {
            c.needs_master = depends(it, &c, master, &ranges);
        }
        out.push(c);
    }
    Ok(out)
}

fn write_op(place: &AtmPlace, key: &str, width: u32, value: u64) -> (String, Table) {
    let mut t = Table::new();
    t.insert("at", Value::Table(location(place, key)));
    t.insert("type", Value::Str(format!("u{}", 8 * width)));
    t.insert("value", Value::Int(value as i128));
    ("write".into(), t)
}

fn core(
    c: &mut CCheat,
    d: &Derived,
    module: Option<&CodeModule>,
    originals: &Originals,
    (values, asm): (bool, Option<Disasm>),
    rep: &mut CheatReport,
) -> Result<(), Unclear> {
    let key = c.key.clone();
    let mut buttons = None;
    if d.keys != 0 {
        buttons = Some(
            atm::keys_to_buttons(d.keys)
                .ok_or_else(|| Unclear { why: "a button mask with bits that have no name".into(), code: None })?,
        );
    }
    let mut code: Vec<&Store> = Vec::new();
    let mut ops: Vec<(String, Table)> = Vec::new();
    for s in &d.stores {
        if main_plain(s) {
            match module {
                None => {
                    if original(None, originals, s.place.offset, s.width as usize).is_none() {
                        return atm::unclear(
                            "a write into the main module: without the module, code and data look alike",
                        );
                    }
                    code.push(s);
                }
                Some(m) if in_code(m, s.place.offset, s.width) => code.push(s),
                Some(m) if m.section_of(s.place.offset as usize).is_none() => {
                    return atm::unclear("a write outside the main module")
                }
                Some(_) => {
                    ops.push(write_op(&s.place, &key, s.width, s.value));
                    rep.fixed += 1;
                }
            }
        } else {
            ops.push(write_op(&s.place, &key, s.width, s.value));
            rep.fixed += 1;
        }
    }
    for s in d.released.iter().flatten() {
        if !main_plain(s) {
            return atm::unclear("it writes data when the buttons are released");
        }
        if original(module, originals, s.place.offset, s.width as usize) != Some(s.data()) {
            return atm::unclear("the release branch writes other bytes than the original code");
        }
    }
    let mut patch_tables = Vec::new();
    for (off, data) in merge_runs(&code) {
        let Some(expect) = original(module, originals, off, data.len()) else {
            return atm::unclear("no original bytes for every byte it writes");
        };
        if expect == data {
            rep.notes.push(format!(
                "main+0x{:X} already holds those bytes; the patch stays, as the source writes them",
                off
            ));
        }
        patch_tables.push(patch_table(c, off as usize, &data, &expect, module, (values, asm), "main", rep));
    }
    if patch_tables.is_empty() && ops.is_empty() {
        return atm::unclear("it writes only what is already there");
    }
    if let Some(b) = buttons {
        if d.released.is_none() && !patch_tables.is_empty() {
            // Atmosphère patches at the press and leaves the patch when the buttons are let go: run = "action".
            if !ops.is_empty() {
                return atm::unclear("a button block without an else branch that patches code and writes data");
            }
            c.press = Some(b);
        } else {
            c.hold = Some(b);
        }
    }
    c.ops = patch_tables.into_iter().map(|p| ("patch".to_string(), p)).chain(ops).collect();
    if let Some(cond) = &d.condition {
        if cond.place.region == "main" && module.is_some_and(|m| in_code(m, cond.place.offset, cond.width)) {
            return atm::unclear("a condition on the code itself");
        }
        let mut t = Table::new();
        t.insert("at", Value::Table(location(&cond.place, &key)));
        t.insert("type", Value::Str(format!("u{}", 8 * cond.width)));
        t.insert("op", Value::from(cond.op));
        t.insert("value", Value::Int(cond.value as i128));
        c.ops.insert(0, ("when".into(), t));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn patch_table(
    c: &mut CCheat,
    off: usize,
    data: &[u8],
    expect: &[u8],
    module: Option<&CodeModule>,
    (values, asm): (bool, Option<Disasm>),
    name: &str,
    rep: &mut CheatReport,
) -> Table {
    let mut loc: Option<Table> = None;
    if let Some(m) = module {
        if m.excluded(off, data.len()) {
            rep.notes.push(format!("{}+0x{:X}: the module's bytes there are not its own, so no pattern", name, off));
        } else if arm64::relative_outside(data, off, data.len()) {
            rep.notes.push(format!(
                "{}+0x{:X}: the new code branches or refers outside itself, so it fits this build only",
                name, off
            ));
        } else if m.text_size.is_some_and(|t| off >= t) && m.section_of(off) == Some("code") {
            rep.notes
                .push(format!("{}+0x{:X}: code written after the end of the code, kept for this build", name, off));
        } else {
            match make_pattern(m, off, data.len().min(4), 64, 200_000) {
                None => rep.notes.push(format!("{}+0x{:X}: no unique pattern of up to 64 bytes", name, off)),
                Some(p) => {
                    loc = Some(p.location(name));
                    if !arm64::moving_bytes(&m.image, off, off + expect.len()).is_empty() {
                        rep.notes.push(format!(
                            "{}+0x{:X}: the original code refers to another place, so `expect` fits this build only",
                            name, off
                        ));
                    }
                }
            }
        }
    }
    let loc = match loc {
        Some(l) => {
            rep.patterns += 1;
            l
        }
        None => {
            rep.fixed += 1;
            let mut offsets = Table::new();
            offsets.insert(c.key.clone(), Value::Int(off as i128));
            let mut l = Table::new();
            l.insert("module", Value::from(name));
            l.insert("offsets", Value::Table(offsets));
            l
        }
    };
    let mut table = Table::new();
    table.insert("at", Value::Table(loc));
    table.insert("expect", Value::Str(hex_bytes(expect)));
    match encode_of(data).filter(|_| values) {
        Some((mut enc, vtype)) => {
            let vid = if !c.values.contains_key("value") {
                "value".to_string()
            } else {
                format!("value-{}", c.values.len() + 1)
            };
            let mut spec = Table::new();
            spec.insert("type", Value::from(vtype));
            spec.insert("default", enc.get("value").unwrap().clone());
            c.values.insert(vid.clone(), Value::Table(spec));
            enc.insert("value", Value::Str(format!("${}", vid)));
            table.insert("encode", Value::Table(enc));
            rep.values += 1;
        }
        None => table.insert("bytes", Value::Str(hex_bytes(data))),
    }
    if let (Some(dis), Some(m)) = (asm, module) {
        if m.section_of(off) == Some("code") {
            if let (Some(a), Some(b)) = (dis(expect, off as u64), dis(data, off as u64)) {
                let mut t = Table::new();
                t.insert("expect", Value::Str(a));
                t.insert("bytes", Value::Str(b));
                table.insert("asm", Value::Table(t));
            }
        }
    }
    table
}

// ---- several files

/// The operations without the offsets of their build: what must agree for two builds' cheats to be one.
fn shape(ops: &[(String, Table)]) -> Vec<(String, Table)> {
    ops.iter()
        .map(|(kind, table)| {
            let mut t = table.clone();
            let mut loc = t.get("at").and_then(Value::as_table).cloned().unwrap_or_default();
            if loc.contains_key("offsets") {
                loc.insert("offsets", Value::Bool(false));
            }
            t.insert("at", Value::Table(loc));
            t.remove("asm");
            // Python compares the repr of the sorted items: keys in order of name, values as written.
            let mut pairs: Vec<(String, Value)> = t.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
            pairs.sort_by(|a, b| a.0.cmp(&b.0));
            (kind.clone(), Table::from_pairs(pairs))
        })
        .collect()
}

fn mergeable(a: &CCheat, b: &CCheat) -> bool {
    let (sa, sb) = (shape(&a.ops), shape(&b.ops));
    a.hold == b.hold
        && a.press == b.press
        && a.needs_master == b.needs_master
        && py_eq(&Value::Table(a.values.clone()), &Value::Table(b.values.clone()))
        && sa.len() == sb.len()
        && sa
            .iter()
            .zip(&sb)
            .all(|((ka, ta), (kb, tb))| ka == kb && repr_eq(&Value::Table(ta.clone()), &Value::Table(tb.clone())))
}

fn merge_into(cheats: &mut [CCheat], a: usize, b: usize) {
    let tbs: Vec<Option<Table>> = cheats[b]
        .ops
        .iter()
        .map(|(_, t)| {
            t.get("at").and_then(Value::as_table).and_then(|l| l.get("offsets")).and_then(Value::as_table).cloned()
        })
        .collect();
    for ((_, ta), tb) in cheats[a].ops.iter_mut().zip(tbs) {
        let Some(Value::Table(loc)) = ta.get_mut("at") else { continue };
        let Some(Value::Table(offsets)) = loc.get_mut("offsets") else { continue };
        if let Some(tb) = tb {
            for (k, v) in tb.iter() {
                offsets.insert(k, v.clone());
            }
        }
    }
}

fn header_doc(
    options: &Options,
    report: &Report,
    default_name: &str,
    lines_label: &str,
    unreadable_label: &str,
) -> Table {
    let mut doc = Table::new();
    doc.insert("format", Value::from("mncf/1"));
    let name = match (&options.name, &options.game_name) {
        (Some(n), _) if !n.is_empty() => n.clone(),
        (_, Some(g)) if !g.is_empty() => format!("{} {}", g, default_name.split(' ').next_back().unwrap_or("")),
        _ => format!("Converted {}", default_name.split(' ').next_back().unwrap_or("")),
    };
    doc.insert("name", Value::Str(name));
    let found = authors_of(&report.credits);
    if !found.is_empty() {
        doc.insert("authors", Value::Array(found.into_iter().map(Value::Str).collect()));
    } else if let Some(a) = options.authors.as_ref().filter(|a| !a.is_empty()) {
        doc.insert("authors", Value::Array(a.iter().map(|x| Value::Str(x.clone())).collect()));
    }
    let mut about = Vec::new();
    if !report.credits.is_empty() {
        about.push(format!("Credits in the source: {}", report.credits.join("; ")));
    }
    if !report.notes.is_empty() {
        about.push(format!("{}: {}", lines_label, report.notes.join("; ")));
    }
    if !report.unreadable.is_empty() {
        about.push(format!("{}: {}", unreadable_label, report.unreadable.join("; ")));
    }
    if !about.is_empty() {
        doc.insert("about", Value::Str(about.join("\n")));
    }
    doc
}

fn finish_doc(doc: &mut Table, options: &Options, report: &Report, origin_format: &str, exts: Option<Vec<&str>>) {
    let mut origin = Table::new();
    origin.insert("format", Value::from(origin_format));
    if let Some(o) = options.origin.as_ref().filter(|o| !o.is_empty()) {
        origin.insert("name", Value::Str(o.clone()));
    }
    if let Some(s) = site_of(&report.credits) {
        origin.insert("site", Value::Str(s));
    }
    doc.insert("origin", Value::Table(origin));
    if let Some(exts) = exts {
        let mut e = Table::new();
        e.insert("optional", Value::Array(exts.into_iter().map(Value::from).collect()));
        doc.insert("extensions", Value::Table(e));
    }
    let mut game = Table::new();
    game.insert("platform", Value::Str(options.platform.clone()));
    game.insert("id", Value::Str(options.game_id.to_uppercase()));
    if let Some(g) = options.game_name.as_ref().filter(|g| !g.is_empty()) {
        game.insert("name", Value::Str(g.clone()));
    }
    doc.insert("game", Value::Table(game));
}

/// A Conversion of one or more Atmosphère cheat files, each for one build of the same game.
pub fn from_atmosphere(sources: &[Source], options: &Options) -> R<Conversion> {
    let mut report = Report::default();
    let mut builds = Table::new();
    let mut cheats: Vec<CCheat> = Vec::new();
    let mut per_source: Vec<std::ops::Range<usize>> = Vec::new();
    let ids: Vec<String> = sources.iter().map(|s| s.build_id.to_uppercase()).collect();
    if ids.iter().collect::<HashSet<_>>().len() != ids.len() {
        return Err(ConvertError::new("source", "two files are for the same build ID"));
    }
    let versions: Vec<&String> = sources.iter().filter_map(|s| s.version.as_ref()).filter(|v| !v.is_empty()).collect();
    for src in sources {
        let bid = src.build_id.to_uppercase();
        let shared = src.version.as_ref().is_some_and(|v| versions.iter().filter(|x| **x == v).count() > 1);
        let key = src
            .build_key
            .clone()
            .filter(|k| !k.is_empty())
            .or_else(|| if shared { Some(bid.clone()) } else { src.version.clone() }.filter(|k| !k.is_empty()))
            .unwrap_or_else(|| bid.clone());
        if builds.contains_key(&key) {
            return Err(ConvertError::new("source", format!("two files name the build {:?}", key)));
        }
        if let Some(short) = src.module.as_ref().and_then(CodeModule::short_id) {
            if !(short.starts_with(&bid.chars().take(16).collect::<String>()) || bid.starts_with(&short)) {
                report.warnings.push(format!("the module of build {} is {}, its cheat file {}", key, short, bid));
            }
        }
        let mut build = Table::new();
        if let Some(v) = src.version.as_ref().filter(|v| !v.is_empty() && **v != key) {
            build.insert("version", Value::Str(v.clone()));
        }
        if shared {
            report.warnings.push(format!(
                "builds {} and another one are both version {}: named by their build IDs",
                bid,
                src.version.as_deref().unwrap_or("")
            ));
        }
        let mut mods = Table::new();
        mods.insert("main", Value::Str(bid.clone()));
        build.insert("modules", Value::Table(mods));
        builds.insert(key.clone(), Value::Table(build));
        let start = cheats.len();
        cheats.extend(convert_one(src, &key, &mut report, options.values, options.disasm.filter(|_| options.asm))?);
        per_source.push(start..cheats.len());
    }

    // Cheats of several builds with the same name become one where they do the same; masters first, so that a
    // cheat is only one cheat across builds whose masters are one cheat too.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut master_of: HashMap<String, usize> = HashMap::new();
    for want_master in [true, false] {
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for range in &per_source {
            for ci in range.clone() {
                if cheats[ci].master != want_master {
                    continue;
                }
                let c = &cheats[ci];
                let target = by_name.get(&c.name).and_then(|gs| {
                    gs.iter().copied().find(|&g| {
                        let first = &cheats[groups[g][0]];
                        !groups[g].iter().any(|&x| cheats[x].key == c.key)
                            && mergeable(first, c)
                            && (want_master || master_of.get(&first.key) == master_of.get(&c.key))
                    })
                });
                let g = match target {
                    Some(g) => {
                        groups[g].push(ci);
                        g
                    }
                    None => {
                        groups.push(vec![ci]);
                        by_name.entry(c.name.clone()).or_default().push(groups.len() - 1);
                        groups.len() - 1
                    }
                };
                if want_master {
                    master_of.insert(cheats[ci].key.clone(), g);
                }
            }
        }
    }
    let mut order: Vec<usize> = (0..groups.len()).collect();
    order.sort_by_key(|&g| groups[g].iter().min().copied());
    let mut taken = HashSet::new();
    let mut gid: HashMap<usize, String> = HashMap::new();
    for &g in &order {
        let id = slug(&cheats[groups[g][0]].name, &mut taken);
        for &ci in &groups[g] {
            report.cheats[cheats[ci].rep].id = id.clone();
        }
        gid.insert(g, id);
    }
    let mut out_cheats = Vec::new();
    for &g in &order {
        let members = groups[g].clone();
        let first = members[0];
        for &ci in &members[1..] {
            merge_into(&mut cheats, first, ci);
        }
        let f = &cheats[first];
        let mut t = Table::new();
        t.insert("id", Value::Str(gid[&g].clone()));
        t.insert("name", Value::Str(f.name.clone()));
        if let Some(gr) = f.group.as_ref().filter(|g| !g.is_empty()) {
            t.insert("group", Value::Str(gr.clone()));
        }
        if f.master {
            t.insert("master", Value::Bool(true));
        } else if let Some(&mg) = master_of.get(&f.key) {
            if members.iter().any(|&ci| cheats[ci].needs_master) {
                t.insert("requires", Value::Array(vec![Value::Str(gid[&mg].clone())]));
            }
        }
        if let Some(p) = &f.press {
            t.insert("run", Value::from("action"));
            t.insert("press", Value::Str(p.clone()));
        }
        if let Some(h) = &f.hold {
            t.insert("hold", Value::Str(h.clone()));
        }
        if !f.values.is_empty() {
            t.insert("values", Value::Table(f.values.clone()));
        }
        for (kind, table) in &f.ops {
            match t.get_mut(kind) {
                Some(Value::Array(a)) => a.push(Value::Table(table.clone())),
                _ => t.insert(kind.clone(), Value::Array(vec![Value::Table(table.clone())])),
            }
        }
        t.insert(
            "raw",
            Value::Array(members.iter().map(|&ci| Value::Table(cheats[ci].raw.clone().unwrap())).collect()),
        );
        out_cheats.push(Value::Table(t));
    }
    if out_cheats.is_empty() {
        return Err(ConvertError::new("atmosphere", "the file has no cheat with code"));
    }
    let mut doc = header_doc(
        options,
        &report,
        "cheats",
        "Lines in the source that are not cheat code",
        "Entries whose code could not be read, left out",
    );
    let any_values = out_cheats.iter().any(|c| c.as_table().unwrap().contains_key("values"));
    let exts = if any_values { vec!["raw/1", "arm64-imm/1"] } else { vec!["raw/1"] };
    finish_doc(&mut doc, options, &report, "atmosphere", Some(exts));
    doc.insert("builds", Value::Table(builds));
    doc.insert("cheat", Value::Array(out_cheats));
    let text = dumps(&doc);
    Ok(Conversion { doc, text, report })
}

// ---- patch files: IPS, IPS32, IPSwitch

/// One patch file of a code module: its bytes, the module it patches, and what else is known.
///
/// A patch needs `expect`, which a patch file does not hold, so the module is required: the original bytes come
/// from it. The build ID comes from the file itself (`@nsobid-`), else from its name (`<build ID>.ips`), else from
/// `build_id`, else from the module.
#[derive(Debug, Clone)]
pub struct PatchSource {
    pub data: Vec<u8>,
    pub module: Option<CodeModule>,
    /// The file's name, such as `<build ID>.ips`.
    pub file_name: Option<String>,
    /// The patch set: its folder in exefs_patches/, or the mod's name.
    pub set_name: Option<String>,
    /// main, sdk or subsdk0 to subsdk9.
    pub module_name: String,
    pub build_id: Option<String>,
    pub version: Option<String>,
    pub build_key: Option<String>,
}

/// The patch set a file belongs to, from its path: the folder it is in (`exefs_patches/<set>/<build ID>.ips`, or a
/// mod's folder above `exefs/`), else its own name where that is no build ID, else "Patch".
fn set_name(file_name: Option<&str>) -> String {
    let path = file_name.unwrap_or("").replace('\\', "/");
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let Some((last, folders)) = parts.split_last() else { return "Patch".into() };
    for folder in folders.iter().rev() {
        let lower = folder.to_lowercase();
        let tid = folder.len() == 16 && folder.bytes().all(|b| b.is_ascii_hexdigit());
        if !["exefs", "exefs_patches", "atmosphere", "contents"].contains(&lower.as_str()) && !tid {
            return folder.to_string();
        }
    }
    let stem = match last.rfind('.') {
        Some(i) => &last[..i],
        None => last,
    };
    if stem.is_empty() || patches::build_id_of(last).is_some() {
        "Patch".into()
    } else {
        stem.to_string()
    }
}

#[allow(clippy::too_many_arguments)]
fn patch_cheat(
    name: &str,
    group: Option<String>,
    key: &str,
    rep_index: usize,
    report: &mut Report,
    runs: &[(usize, Vec<u8>)],
    module: &CodeModule,
    mname: &str,
    write: (bool, Option<Disasm>),
) -> Result<CCheat, Unclear> {
    let mut c = CCheat {
        name: name.to_string(),
        master: false,
        group,
        key: key.to_string(),
        rep: rep_index,
        hold: None,
        press: None,
        needs_master: false,
        ops: Vec::new(),
        values: Table::new(),
        raw: None,
        default: false,
    };
    let rep = &mut report.cheats[rep_index];
    for (off, data) in runs {
        let mut pieces = Vec::new();
        let mut at = *off;
        while at < off + data.len() {
            let sec = module.section_of(at).map(str::to_string);
            let stop = match &sec {
                Some(s) => (off + data.len()).min(module.section(s).unwrap().1),
                None => (off + data.len()).min(at + 1),
            };
            pieces.push((sec, at, data[at - off..stop - off].to_vec()));
            at = stop;
        }
        for (sec, at, piece) in pieces {
            let Some(sec) = sec else {
                return atm::unclear(format!("{}+0x{:X} is in no section of the module", mname, at));
            };
            if module.excluded(at, piece.len()) {
                return atm::unclear(format!(
                    "{}+0x{:X}: the module's bytes there are not its own, so there is no `expect`",
                    mname, at
                ));
            }
            let expect = module.bytes(at, piece.len()).to_vec();
            if expect == piece {
                rep.notes.push(format!(
                    "{}+0x{:X} already holds those bytes; the patch stays, as the source writes them",
                    mname, at
                ));
            }
            if sec == "data" {
                let mut offsets = Table::new();
                offsets.insert(key, Value::Int(at as i128));
                let mut loc = Table::new();
                loc.insert("module", Value::from(mname));
                loc.insert("offsets", Value::Table(offsets));
                let mut t = Table::new();
                t.insert("at", Value::Table(loc));
                t.insert("type", Value::from("bytes"));
                t.insert("value", Value::Str(hex_bytes(&piece)));
                t.insert("expect", Value::Str(hex_bytes(&expect)));
                c.ops.push(("write".into(), t));
                rep.fixed += 1;
            } else {
                let t = patch_table(&mut c, at, &piece, &expect, Some(module), write, mname, rep);
                c.ops.push(("patch".into(), t));
            }
        }
    }
    Ok(c)
}

/// A Conversion of patch files (IPS, IPS32 or IPSwitch text) of the same game, for one or more builds.
///
/// Each IPS file becomes one cheat, named by its patch set, that is on by default, as a loader applies it whenever
/// it is there. Each patch of an IPSwitch file becomes one cheat, named by its comment, on by default where it is
/// `@enabled`. A write into code or read-only data becomes a patch, one into data a write that is made only while
/// the place holds its original bytes, as a loader sets them only once.
pub fn from_patches(sources: &[PatchSource], options: &Options) -> R<Conversion> {
    let mut report = Report::default();
    let mut builds = Table::new();
    let mut formats = Vec::new();
    let mut read = Vec::new();
    for src in sources {
        let f = patches::read(&src.data).map_err(|e| ConvertError::new("patch", e.0))?;
        formats.push(f.format.clone());
        let bid = f
            .build_id
            .clone()
            .or_else(|| src.file_name.as_deref().and_then(patches::build_id_of))
            .or_else(|| src.build_id.as_deref().filter(|b| !b.is_empty()).map(patches::trim_build_id))
            .or_else(|| {
                src.module
                    .as_ref()
                    .and_then(|m| m.build_id.as_deref())
                    .filter(|b| !b.is_empty())
                    .map(patches::trim_build_id)
            });
        let label = src.file_name.clone().unwrap_or_else(|| "a patch file".into());
        if src.module.is_none() {
            return Err(ConvertError::new(
                "source",
                format!("{}: a patch needs the module it patches, for `expect`", label),
            ));
        }
        let Some(bid) = bid else {
            return Err(ConvertError::new(
                "source",
                format!("{}: no build ID in the file, its name or the module", label),
            ));
        };
        read.push((src, f, bid));
    }
    let mut versions: HashMap<(String, String), HashSet<String>> = HashMap::new();
    for (src, _, bid) in &read {
        if let Some(v) = src.version.as_ref().filter(|v| !v.is_empty()) {
            versions.entry((v.clone(), src.module_name.clone())).or_default().insert(bid.clone());
        }
    }
    let mut cheats: Vec<CCheat> = Vec::new();
    let mut per_source = Vec::new();
    for (src, f, bid) in &read {
        let module = src.module.as_ref().unwrap();
        let shared = src
            .version
            .as_ref()
            .filter(|v| !v.is_empty())
            .is_some_and(|v| versions[&(v.clone(), src.module_name.clone())].len() > 1);
        let key = src
            .build_key
            .clone()
            .filter(|k| !k.is_empty())
            .or_else(|| if shared { Some(bid.clone()) } else { src.version.clone() }.filter(|k| !k.is_empty()))
            .unwrap_or_else(|| bid.clone());
        if let Some(mid) = module.build_id.as_ref().filter(|m| !m.is_empty()) {
            let up = mid.to_uppercase();
            if !(up.starts_with(bid.as_str()) || bid.starts_with(&up)) {
                report.warnings.push(format!("the module of build {} is {}, its patch file {}", key, up, bid));
            }
        }
        if !builds.contains_key(&key) {
            let mut b = Table::new();
            if let Some(v) = src.version.as_ref().filter(|v| !v.is_empty() && **v != key) {
                b.insert("version", Value::Str(v.clone()));
            }
            builds.insert(key.clone(), Value::Table(b));
        }
        let Some(Value::Table(build)) = builds.get_mut(&key) else { unreachable!() };
        if !build.contains_key("modules") {
            build.insert("modules", Value::Table(Table::new()));
        }
        let Some(Value::Table(mods)) = build.get_mut("modules") else { unreachable!() };
        if mods.get(&src.module_name).and_then(Value::as_str).is_some_and(|m| m != bid) {
            return Err(ConvertError::new(
                "source",
                format!("build {:?} has two build IDs for {}", key, src.module_name),
            ));
        }
        mods.insert(src.module_name.clone(), Value::Str(bid.clone()));
        let set = src.set_name.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| set_name(src.file_name.as_deref()));
        for (_, line) in &f.notes {
            if !report.notes.contains(line) {
                report.notes.push(line.clone());
            }
        }
        for (_, line) in &f.comments {
            if search(credit_name(), line) && !report.credits.contains(line) {
                report.credits.push(line.clone());
            }
        }
        let group = if f.patches.len() > 1 { Some(set.clone()) } else { None };
        let start = cheats.len();
        for (i, p) in f.patches.iter().enumerate() {
            let named =
                if !p.name.is_empty() && !search(credit_name(), &p.name) { p.name.clone() } else { String::new() };
            let title = if !named.is_empty() {
                named
            } else if f.patches.len() == 1 {
                set.clone()
            } else {
                format!("{} {}", set, i + 1)
            };
            let rep_index = report.cheats.len();
            let (runs, dropped) = patches::image_runs(p, module.image.len());
            report.cheats.push(CheatReport {
                name: title.clone(),
                build: key.clone(),
                outcome: "pattern".into(),
                notes: dropped.iter().map(|d| format!("left out {}", d)).collect(),
                ..Default::default()
            });
            let result = if runs.is_empty() {
                atm::unclear("it writes nothing into the module")
            } else {
                patch_cheat(
                    &title,
                    group.clone(),
                    &key,
                    rep_index,
                    &mut report,
                    &runs,
                    module,
                    &src.module_name,
                    (options.values, options.disasm.filter(|_| options.asm)),
                )
            };
            match result {
                Err(u) => {
                    let rep = &mut report.cheats[rep_index];
                    rep.outcome = "unreadable".into();
                    rep.why = u.why.clone();
                    rep.patterns = 0;
                    rep.fixed = 0;
                    rep.values = 0;
                    rep.notes = dropped.iter().map(|d| format!("left out {}", d)).collect();
                    report.unreadable.push(format!("{} ({})", title, u.why));
                }
                Ok(mut c) => {
                    c.default = p.enabled;
                    let rep = &mut report.cheats[rep_index];
                    rep.outcome = if rep.patterns > 0 && rep.fixed == 0 { "pattern" } else { "build" }.into();
                    cheats.push(c);
                }
            }
        }
        per_source.push(start..cheats.len());
    }

    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for range in &per_source {
        for ci in range.clone() {
            let c = &cheats[ci];
            let target = by_name.get(&c.name).and_then(|gs| {
                gs.iter().copied().find(|&g| {
                    let first = &cheats[groups[g][0]];
                    !groups[g].iter().any(|&x| cheats[x].key == c.key)
                        && mergeable(first, c)
                        && first.default == c.default
                        && first.group == c.group
                })
            });
            match target {
                Some(g) => groups[g].push(ci),
                None => {
                    groups.push(vec![ci]);
                    by_name.entry(c.name.clone()).or_default().push(groups.len() - 1);
                }
            }
        }
    }
    let mut taken = HashSet::new();
    let mut out_cheats = Vec::new();
    for group in &groups {
        let members = group.clone();
        let first = members[0];
        let cid = slug(&cheats[first].name, &mut taken);
        for &ci in &members {
            report.cheats[cheats[ci].rep].id = cid.clone();
            if ci != first {
                merge_into(&mut cheats, first, ci);
            }
        }
        let f = &cheats[first];
        let mut t = Table::new();
        t.insert("id", Value::Str(cid));
        t.insert("name", Value::Str(f.name.clone()));
        if let Some(gr) = f.group.as_ref().filter(|g| !g.is_empty()) {
            t.insert("group", Value::Str(gr.clone()));
        }
        if f.default {
            t.insert("default", Value::Bool(true));
        }
        if !f.values.is_empty() {
            t.insert("values", Value::Table(f.values.clone()));
        }
        for (kind, table) in &f.ops {
            match t.get_mut(kind) {
                Some(Value::Array(a)) => a.push(Value::Table(table.clone())),
                _ => t.insert(kind.clone(), Value::Array(vec![Value::Table(table.clone())])),
            }
        }
        out_cheats.push(Value::Table(t));
    }
    if out_cheats.is_empty() {
        let list = if report.unreadable.is_empty() { "none".to_string() } else { report.unreadable.join("; ") };
        return Err(ConvertError::new("source", format!("no patch of the files could be converted: {}", list)));
    }
    let mut doc = header_doc(
        options,
        &report,
        "patches",
        "Lines in the source that are not patches",
        "Patches that could not be converted, left out",
    );
    let any_values = out_cheats.iter().any(|c| c.as_table().unwrap().contains_key("values"));
    let origin = if formats[0] == "ips32" { "ips" } else { formats[0].as_str() };
    finish_doc(&mut doc, options, &report, origin, if any_values { Some(vec!["arm64-imm/1"]) } else { None });
    doc.insert("builds", Value::Table(builds));
    doc.insert("cheat", Value::Array(out_cheats));
    let text = dumps(&doc);
    Ok(Conversion { doc, text, report })
}

// ---- back to Atmosphère

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BackReport {
    /// (cheat id, "raw" or "core").
    pub written: Vec<(String, String)>,
    /// (cheat id, why).
    pub skipped: Vec<(String, String)>,
    /// Cheat id and the stable reason it was skipped (section 15).
    pub reasons: Vec<(String, String)>,
}

/// One build of a file as an Atmosphère cheat file, or the reason it cannot be one.
#[derive(Debug, Clone)]
pub struct BackFile {
    pub build: String,
    /// `<build ID>.txt`.
    pub name: Option<String>,
    pub text: Option<String>,
    pub report: Option<BackReport>,
    /// `atmosphere:module` for a build that names no main module.
    pub reason: Option<String>,
}

/// What one Atmosphère cheat file may hold, beyond which a host refuses the whole file; None is no limit.
///
/// [`ATMOSPHERE_LIMITS`] are those of Atmosphère's dmnt. A host that takes more, such as an emulator's own cheat
/// engine, gives its own, or [`NO_LIMITS`] (spec, section 15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AtmosphereLimits {
    /// Entries with code besides the master: dmnt holds 0x80, the first the master.
    pub entries: Option<usize>,
    /// Code words of one entry, and of the master entry.
    pub words: Option<usize>,
    /// Bytes of the file: dmnt reads a file below 64 KiB.
    pub size: Option<usize>,
    /// Bytes of a name: dmnt keeps 64, the 64th without the end of the string.
    pub name: Option<usize>,
}

pub const ATMOSPHERE_LIMITS: AtmosphereLimits =
    AtmosphereLimits { entries: Some(127), words: Some(0x100), size: Some(0xFFFF), name: Some(63) };
pub const NO_LIMITS: AtmosphereLimits = AtmosphereLimits { entries: None, words: None, size: None, name: None };
/// What an EdiZon section marker adds to the group's name: `--SectionStart:--`.
const SECTION_SIZE: i64 = 17;

fn word_count(lines: &[String]) -> usize {
    lines.iter().map(|l| crate::schema::py_split(l).len()).sum()
}

/// A name as an Atmosphère file holds it: the bracket that would end it early (`]`, for a master `}`) becomes `)`,
/// a control character or line break a space, and it is cut to `limit` bytes of UTF-8 at a character boundary
/// (None: not cut).
pub fn atmosphere_name(name: &str, master: bool, limit: Option<i64>) -> String {
    let close = if master { '}' } else { ']' };
    let out: String = name
        .chars()
        .map(|ch| {
            if ch == close {
                ')'
            } else if (ch as u32) < 0x20 || ch as u32 == 0x7F || matches!(ch, '\u{85}' | '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                ch
            }
        })
        .collect();
    match limit {
        None => out,
        Some(l) => cut(&out, l),
    }
}

fn cut(text: &str, limit: i64) -> String {
    if text.len() as i64 <= limit {
        return text.to_string();
    }
    let mut end = limit.max(0) as usize;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

/// An EdiZon section marker, `--SectionStart:Name--` or `--SectionEnd:Name--`: an entry without code, which takes
/// no slot in dmnt. The group's name is cut alike in both, so that they still pair.
fn section(kind: &str, group: &str, limit: Option<usize>) -> String {
    format!("--Section{}:{}--", kind, atmosphere_name(group, false, limit.map(|l| l as i64 - SECTION_SIZE)))
}

/// The bytes an entry adds to the text write_file makes: its name line, its code lines, a blank line.
fn entry_size(name: &str, lines: &[String]) -> usize {
    name.len() + 2 + lines.iter().map(|l| l.len() + 1).sum::<usize>() + 2
}

/// The name, or with " (2)", " (3)" and so on where an entry already has it: dmnt keeps the switches' states by
/// name.
fn unique(name: &str, used: &HashSet<String>, limit: Option<usize>) -> String {
    let mut k = 2;
    let mut out = name.to_string();
    while used.contains(&out) {
        let suffix = format!(" ({})", k);
        out = match limit {
            None => name.to_string(),
            Some(l) => cut(name, l as i64 - suffix.len() as i64),
        } + &suffix;
        k += 1;
    }
    out
}

fn modes(prefer: &str, prefer_cheats: Option<&[(String, String)]>) -> R<Vec<(String, String)>> {
    let m: Vec<(String, String)> = prefer_cheats.map(<[_]>::to_vec).unwrap_or_default();
    for mode in std::iter::once(prefer).chain(m.iter().map(|(_, v)| v.as_str())) {
        if mode != "raw" && mode != "core" {
            return Err(ConvertError::new("error", format!("prefer is \"raw\" or \"core\", not {:?}", mode)));
        }
    }
    Ok(m)
}

/// (file name, text, BackReport): the cheats of a loaded file as an Atmosphère cheat file for one build.
///
/// A build the file does not name is written from its patterns, with the module of that build; its file name is the
/// module's build ID. `choices` gives the values the player chose; else the defaults are written. `prefer` is "raw"
/// or "core" for every cheat, and `prefer_cheats` gives "raw" or "core" for single cheats, such as one whose value
/// the player set. The file keeps `limits`.
pub fn to_atmosphere(
    f: &MncfFile,
    build_key: &str,
    module: Option<&CodeModule>,
    prefer: &str,
    choices: Option<&Choices>,
    prefer_cheats: Option<&[(String, String)]>,
    limits: &AtmosphereLimits,
) -> R<(String, String, BackReport)> {
    let m = modes(prefer, prefer_cheats)?;
    let main_id = match f.build(build_key) {
        Some(b) => match b.module("main") {
            Some(id) => id.to_string(),
            None => return Err(ConvertError::new("error", format!("build {:?} names no main module", build_key))),
        },
        None => match module.and_then(CodeModule::short_id) {
            Some(id) => id,
            None => {
                return Err(ConvertError::new(
                    "error",
                    format!("the file has no build {:?}, and no module of it is given", build_key),
                ))
            }
        },
    };
    let empty = Table::new();
    let chosen = choices.map_or(&empty, |c| &c.values);
    let mut parts = vec![Part {
        lowered: lower(f, Some(build_key), module, prefer, chosen, &m, limits),
        report: BackReport::default(),
    }];
    let entries = assemble(&mut parts, limits);
    let name: String = main_id.chars().take(16).collect::<String>().to_uppercase();
    Ok((format!("{}.txt", name), atm::write_file(&entries), parts.remove(0).report))
}

/// Every build of a loaded file as an Atmosphère cheat file, in the file's order. `modules` gives the main module of
/// a build, by build key, for the cheats that find their place by pattern.
pub fn to_atmosphere_all(
    f: &MncfFile,
    modules: Option<&[(String, CodeModule)]>,
    prefer: &str,
    choices: Option<&Choices>,
    prefer_cheats: Option<&[(String, String)]>,
    limits: &AtmosphereLimits,
) -> R<Vec<BackFile>> {
    let mut out = Vec::new();
    for b in &f.builds {
        if b.module("main").is_none() {
            out.push(BackFile {
                build: b.key.clone(),
                name: None,
                text: None,
                report: None,
                reason: Some("atmosphere:module".into()),
            });
            continue;
        }
        let module = modules.and_then(|ms| ms.iter().find(|(k, _)| *k == b.key)).map(|(_, m)| m);
        let (name, text, report) = to_atmosphere(f, &b.key, module, prefer, choices, prefer_cheats, limits)?;
        out.push(BackFile {
            build: b.key.clone(),
            name: Some(name),
            text: Some(text),
            report: Some(report),
            reason: None,
        });
    }
    Ok(out)
}

/// One loaded file to write back together with others (to_atmosphere_merged): the player's choices for it, and raw
/// or core for its cheats, as to_atmosphere takes them.
#[derive(Debug, Clone)]
pub struct BackSource {
    pub file: MncfFile,
    pub choices: Option<Choices>,
    pub prefer: String,
    pub prefer_cheats: Option<Vec<(String, String)>>,
}

/// One build as one Atmosphère cheat file with the cheats of several files, or the reason a build cannot be one.
#[derive(Debug, Clone)]
pub struct MergedBackFile {
    /// The first 16 digits of the build ID of the main module, upper case.
    pub build_id: Option<String>,
    pub name: Option<String>,
    pub text: Option<String>,
    /// A BackReport for each source, in their order.
    pub reports: Option<Vec<BackReport>>,
    /// For each source, its key of the build; None where the source does not name it.
    pub builds: Vec<Option<String>>,
    /// `atmosphere:module` for a build that names no main module.
    pub reason: Option<String>,
}

fn upper16(s: &str) -> String {
    s.chars().take(16).collect::<String>().to_uppercase()
}

/// Several loaded files of one game as Atmosphère cheat files, one for each build.
///
/// A host reads one cheat file a build, so every file's cheats for a build go into one, in one set of `limits`: one
/// master entry with the code of every master cheat, then each file's cheats, in the order of `sources`. Builds are
/// matched by the build ID of their main module. `modules` gives the main module of a build by build ID, for the
/// cheats that find their place by pattern; a build that only a module names is written from what the files can
/// place without their own offsets for it, as is a build that one file names for the others. The files come in the
/// order their builds first appear, then those of the modules; a build that names no main module comes as one with
/// reason `atmosphere:module`.
pub fn to_atmosphere_merged(
    sources: &[BackSource],
    modules: Option<&[(String, CodeModule)]>,
    limits: &AtmosphereLimits,
) -> R<Vec<MergedBackFile>> {
    let mods: Vec<(String, &CodeModule)> = modules.unwrap_or(&[]).iter().map(|(k, m)| (upper16(k), m)).collect();
    let mut all_modes = Vec::new();
    for s in sources {
        all_modes.push(modes(&s.prefer, s.prefer_cheats.as_deref())?);
    }
    enum Item {
        NoMain(usize, String),
        File(String),
    }
    let mut order: Vec<Item> = Vec::new();
    for (i, s) in sources.iter().enumerate() {
        for b in &s.file.builds {
            match b.module("main") {
                None => order.push(Item::NoMain(i, b.key.clone())),
                Some(main) => {
                    let bid = upper16(main);
                    if !order.iter().any(|x| matches!(x, Item::File(b) if *b == bid)) {
                        order.push(Item::File(bid));
                    }
                }
            }
        }
    }
    for (bid, _) in &mods {
        if !order.iter().any(|x| matches!(x, Item::File(b) if b == bid)) {
            order.push(Item::File(bid.clone()));
        }
    }
    let empty = Table::new();
    let mut out = Vec::new();
    for item in order {
        match item {
            Item::NoMain(i, key) => out.push(MergedBackFile {
                build_id: None,
                name: None,
                text: None,
                reports: None,
                builds: (0..sources.len()).map(|j| if j == i { Some(key.clone()) } else { None }).collect(),
                reason: Some("atmosphere:module".into()),
            }),
            Item::File(bid) => {
                let module = mods.iter().find(|(k, _)| *k == bid).map(|(_, m)| *m);
                let mut parts = Vec::new();
                let mut builds = Vec::new();
                for (s, m) in sources.iter().zip(&all_modes) {
                    let key = s
                        .file
                        .builds
                        .iter()
                        .find(|b| upper16(b.module("main").unwrap_or("")) == bid)
                        .map(|b| b.key.clone());
                    let chosen = s.choices.as_ref().map_or(&empty, |c| &c.values);
                    parts.push(Part {
                        lowered: lower(&s.file, key.as_deref(), module, &s.prefer, chosen, m, limits),
                        report: BackReport::default(),
                    });
                    builds.push(key);
                }
                let entries = assemble(&mut parts, limits);
                out.push(MergedBackFile {
                    name: Some(format!("{}.txt", bid)),
                    build_id: Some(bid),
                    text: Some(atm::write_file(&entries)),
                    reports: Some(parts.into_iter().map(|p| p.report).collect()),
                    builds,
                    reason: None,
                });
            }
        }
    }
    Ok(out)
}

struct Lowered<'a> {
    cheat: &'a crate::model::Cheat,
    /// "raw" or "core"; None for a cheat left out.
    how: Option<&'static str>,
    lines: Vec<String>,
    why: String,
    reason: Option<String>,
}

struct Part<'a> {
    /// The master cheats first.
    lowered: Vec<Lowered<'a>>,
    report: BackReport,
}

/// Each cheat of a file as Atmosphère code lines for one build, or the reason it cannot be, the master cheats
/// first.
fn lower<'a>(
    f: &'a MncfFile,
    build_key: Option<&str>,
    module: Option<&CodeModule>,
    prefer: &str,
    chosen: &Table,
    modes: &[(String, String)],
    limits: &AtmosphereLimits,
) -> Vec<Lowered<'a>> {
    let mut cheats: Vec<&crate::model::Cheat> = f.cheats.iter().collect();
    cheats.sort_by_key(|c| !c.master);
    let mut out = Vec::new();
    let left =
        |c, why: String, reason: String| Lowered { cheat: c, how: None, lines: Vec::new(), why, reason: Some(reason) };
    for c in cheats {
        if let Some(p) = &c.problem {
            out.push(left(c, p.clone(), p.clone()));
            continue;
        }
        let raw = c.raw.iter().find(|r| Some(r.build.as_str()) == build_key && r.syntax == "atmosphere");
        // Words apart by plain spaces, as dmnt reads white space.
        let raw_lines: Option<Vec<String>> = raw.map(|r| {
            atm::py_splitlines(crate::schema::py_strip(&r.code))
                .into_iter()
                .filter(|l| !crate::schema::py_strip(l).is_empty())
                .map(|l| crate::schema::py_split(l).join(" "))
                .collect()
        });
        if raw.is_none() && c.ops.is_empty() {
            out.push(left(c, "only raw code, for other builds".into(), "build-unknown".into()));
            continue;
        }
        let mode = modes.iter().find(|(k, _)| *k == c.id).map_or(prefer, |(_, v)| v.as_str());
        let (lines, how) = if raw.is_some() && mode == "raw" {
            (raw_lines.clone().unwrap(), "raw")
        } else {
            let attempt = core_words(c, build_key, module, chosen).and_then(|words| {
                if limits.words.is_some_and(|l| words.len() > l) {
                    return atm::unclear_code(
                        format!("{} words, more than an entry holds", words.len()),
                        "atmosphere:too-long",
                    );
                }
                atm::format_words(&words)
            });
            match attempt {
                Ok(lines) => (lines, "core"),
                Err(u) => match &raw_lines {
                    None => {
                        let reason = u.code.clone().unwrap_or_else(|| "atmosphere:unclear".into());
                        out.push(left(c, u.why, reason));
                        continue;
                    }
                    Some(r) => (r.clone(), "raw"),
                },
            }
        };
        if limits.words.is_some_and(|l| word_count(&lines) > l) {
            out.push(left(
                c,
                format!("{} words, more than an entry holds", word_count(&lines)),
                "atmosphere:too-long".into(),
            ));
            continue;
        }
        out.push(Lowered { cheat: c, how: Some(how), lines, why: String::new(), reason: None });
    }
    out
}

/// The lowered cheats in file order, except that a cheat comes after those of them it requires.
fn after_requirements(items: Vec<usize>, lowered: &[Lowered]) -> Vec<usize> {
    let ids: HashSet<&str> = items.iter().map(|&i| lowered[i].cheat.id.as_str()).collect();
    let mut done: HashSet<&str> = HashSet::new();
    let mut out = Vec::new();
    let mut todo = items;
    while !todo.is_empty() {
        let pick = todo
            .iter()
            .position(|&i| {
                lowered[i].cheat.requires.iter().all(|r| done.contains(r.as_str()) || !ids.contains(r.as_str()))
            })
            .unwrap_or(0);
        let i = todo.remove(pick);
        done.insert(lowered[i].cheat.id.as_str());
        out.push(i);
    }
    out
}

/// The entries of one Atmosphère file, (name, master, code lines), from the lowered cheats of one or more files.
///
/// The cheats go in the order of section 15: the master cheats into one master entry, then each file's other
/// cheats, each after the cheats it requires. A cheat that requires one left out is left out with `requires:<id>`,
/// as the reader refuses it; one past the limits with `atmosphere:too-long`, `atmosphere:too-many` or
/// `atmosphere:too-big`. A group starts with an EdiZon section marker and ends with one where another group or a
/// cheat in no group follows.
fn assemble(parts: &mut [Part], limits: &AtmosphereLimits) -> Vec<(String, bool, Vec<String>)> {
    let mut left: HashMap<(usize, String), String> = HashMap::new();
    fn leave_out(
        parts: &mut [Part],
        left: &mut HashMap<(usize, String), String>,
        k: usize,
        id: &str,
        why: String,
        code: String,
    ) {
        parts[k].report.skipped.push((id.to_string(), why));
        let r = &mut parts[k].report.reasons;
        match r.iter_mut().find(|(x, _)| x == id) {
            Some(slot) => slot.1 = code.clone(),
            None => r.push((id.to_string(), code.clone())),
        }
        left.insert((k, id.to_string()), code);
    }
    for k in 0..parts.len() {
        for i in 0..parts[k].lowered.len() {
            if let Some(reason) = parts[k].lowered[i].reason.clone() {
                let (id, why) = (parts[k].lowered[i].cheat.id.clone(), parts[k].lowered[i].why.clone());
                leave_out(parts, &mut left, k, &id, why, reason);
            }
        }
    }
    let mut order: Vec<(usize, usize)> = Vec::new();
    for (k, p) in parts.iter().enumerate() {
        for (i, lo) in p.lowered.iter().enumerate() {
            if lo.cheat.master && lo.reason.is_none() {
                order.push((k, i));
            }
        }
    }
    for (k, p) in parts.iter().enumerate() {
        let items: Vec<usize> =
            (0..p.lowered.len()).filter(|&i| !p.lowered[i].cheat.master && p.lowered[i].reason.is_none()).collect();
        order.extend(after_requirements(items, &p.lowered).into_iter().map(|i| (k, i)));
    }
    let mut placed: Vec<(usize, usize, Option<String>)> = Vec::new();
    let mut used: HashSet<String> = HashSet::new();
    let (mut master_name, mut master_words): (Option<String>, usize) = (None, 0);
    let (mut count, mut size, mut group): (usize, usize, Option<String>) = (0, 0, None);
    for (k, i) in order {
        let c = parts[k].lowered[i].cheat;
        let lines = parts[k].lowered[i].lines.clone();
        let how = parts[k].lowered[i].how.unwrap_or("raw");
        if let Some(missing) = c.requires.iter().find(|r| left.contains_key(&(k, (*r).clone()))) {
            let missing = missing.clone();
            leave_out(
                parts,
                &mut left,
                k,
                &c.id,
                format!("requires {}, which is left out", missing),
                format!("requires:{}", missing),
            );
            continue;
        }
        if c.master {
            // Atmosphère runs one master entry: the code of every master cheat goes into it, in order.
            let first = master_name.is_none();
            let name = if first {
                atmosphere_name(c.name.as_deref().unwrap_or(""), true, limits.name.map(|l| l as i64))
            } else {
                master_name.clone().unwrap()
            };
            let add = lines.iter().map(|l| l.len() + 1).sum::<usize>() + if first { name.len() + 4 } else { 0 };
            if limits.words.is_some_and(|l| master_words + word_count(&lines) > l) {
                let l = limits.words.unwrap();
                leave_out(
                    parts,
                    &mut left,
                    k,
                    &c.id,
                    format!("the master entry would hold more than {} words", l),
                    "atmosphere:too-long".into(),
                );
            } else if limits.size.is_some_and(|l| size + add - 1 > l) {
                let l = limits.size.unwrap();
                leave_out(
                    parts,
                    &mut left,
                    k,
                    &c.id,
                    format!("the file would be more than {} bytes", l),
                    "atmosphere:too-big".into(),
                );
            } else {
                master_name = Some(name);
                master_words += word_count(&lines);
                size += add;
                placed.push((k, i, None));
                parts[k].report.written.push((c.id.clone(), how.to_string()));
            }
            continue;
        }
        let cheat_group = c.group.clone().filter(|g| !g.is_empty());
        let mut marks = Vec::new();
        if cheat_group != group {
            if let Some(g) = &group {
                marks.push(section("End", g, limits.name));
            }
            if let Some(g) = &cheat_group {
                marks.push(section("Start", g, limits.name));
            }
        }
        let name = unique(
            &atmosphere_name(c.name.as_deref().unwrap_or(""), false, limits.name.map(|l| l as i64)),
            &used,
            limits.name,
        );
        let add = marks.iter().map(|m| entry_size(m, &[])).sum::<usize>() + entry_size(&name, &lines);
        if limits.entries.is_some_and(|l| count + 1 > l) {
            let l = limits.entries.unwrap();
            leave_out(parts, &mut left, k, &c.id, format!("more than {} entries", l), "atmosphere:too-many".into());
        } else if limits.size.is_some_and(|l| size + add - 1 > l) {
            let l = limits.size.unwrap();
            leave_out(
                parts,
                &mut left,
                k,
                &c.id,
                format!("the file would be more than {} bytes", l),
                "atmosphere:too-big".into(),
            );
        } else {
            count += 1;
            size += add;
            group = cheat_group;
            used.insert(name.clone());
            placed.push((k, i, Some(name)));
            parts[k].report.written.push((c.id.clone(), how.to_string()));
        }
    }
    // A cheat placed before a cheat it requires, in a ring of requirements, goes again where that one is left out.
    loop {
        let found = placed.iter().enumerate().find_map(|(pi, (k, i, _))| {
            let c = parts[*k].lowered[*i].cheat;
            c.requires.iter().find(|r| left.contains_key(&(*k, (*r).clone()))).map(|m| (pi, m.clone()))
        });
        let Some((pi, missing)) = found else { break };
        let (k, i, _) = placed.remove(pi);
        let id = parts[k].lowered[i].cheat.id.clone();
        let how = parts[k].lowered[i].how.unwrap_or("raw").to_string();
        if let Some(pos) = parts[k].report.written.iter().position(|(x, h)| *x == id && *h == how) {
            parts[k].report.written.remove(pos);
        }
        leave_out(
            parts,
            &mut left,
            k,
            &id,
            format!("requires {}, which is left out", missing),
            format!("requires:{}", missing),
        );
    }
    let mut entries = Vec::new();
    let masters: Vec<String> = placed
        .iter()
        .filter(|(_, _, n)| n.is_none())
        .flat_map(|(k, i, _)| parts[*k].lowered[*i].lines.clone())
        .collect();
    if placed.iter().any(|(_, _, n)| n.is_none()) {
        entries.push((master_name.clone().unwrap_or_default(), true, masters));
    }
    let mut group: Option<String> = None;
    for (k, i, name) in &placed {
        let Some(name) = name else { continue };
        let lo = &parts[*k].lowered[*i];
        let cheat_group = lo.cheat.group.clone().filter(|g| !g.is_empty());
        if cheat_group != group {
            if let Some(g) = &group {
                entries.push((section("End", g, limits.name), false, Vec::new()));
            }
            if let Some(g) = &cheat_group {
                entries.push((section("Start", g, limits.name), false, Vec::new()));
            }
            group = cheat_group;
        }
        entries.push((name.clone(), false, lo.lines.clone()));
    }
    entries
}

fn base(loc: &Location, build_key: Option<&str>, module: Option<&CodeModule>) -> Result<u64, Unclear> {
    match loc.kind {
        LocKind::Module | LocKind::Region => Ok(loc.offset as u64),
        LocKind::ModuleBuilds | LocKind::RegionBuilds => match build_key.and_then(|b| loc.offset_for(b)) {
            Some(o) => Ok(o as u64),
            None => atm::unclear_code("a location without an offset for this build", "build-unknown"),
        },
        LocKind::Pattern => {
            let Some(m) = module else {
                return atm::unclear_code("a pattern, and no module to search", "atmosphere:no-module");
            };
            let found = find_all(&m.reader_module(0), &loc.find, loc.section.as_deref(), Some(2));
            if found.len() != 1 {
                let code = if found.is_empty() { "pattern-not-found" } else { "pattern-ambiguous" };
                return atm::unclear_code("a pattern that does not match exactly once in the module", code);
            }
            Ok((found[0] as i128 + loc.offset) as u64)
        }
        LocKind::Address => atm::unclear_code("an absolute address", "atmosphere:address"),
    }
}

fn place(loc: &Location, build_key: Option<&str>, module: Option<&CodeModule>) -> Result<AtmPlace, Unclear> {
    if loc.module.as_deref().is_some_and(|m| m != "main") {
        return atm::unclear_code("a module other than main", "atmosphere:module");
    }
    let region = if loc.module.is_some() { Some("main") } else { loc.region.as_deref() };
    let Some(region) = region.filter(|r| atm::region_code(r).is_some()) else {
        return atm::unclear_code(format!("the region {}", region.unwrap_or("None")), "atmosphere:region");
    };
    let path = if loc.path.is_empty() { None } else { Some(loc.path.iter().map(|&p| p as u64).collect()) };
    Ok(AtmPlace::new(region, base(loc, build_key, module)?, path))
}

fn stores_of(place: &AtmPlace, data: &[u8]) -> Vec<Store> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let width = [4usize, 2, 1].into_iter().find(|&w| w <= data.len() - i).unwrap();
        let mut b = [0u8; 8];
        b[..width].copy_from_slice(&data[i..i + width]);
        out.push(Store::new(place.plus(i as i128), width as u32, u64::from_le_bytes(b)));
        i += width;
    }
    out
}

/// A value of the cheat: a number, the value the player chose, or the default. A chosen value that the player
/// cannot choose makes the cheat unclear, as the reader refuses it (value-out-of-range).
fn default_of(c: &crate::model::Cheat, name: &str, chosen: &Table) -> Result<Num, Unclear> {
    let choices = Choices::new(Vec::new(), Vec::new(), chosen.clone());
    value_of(c, name, &choices)
        .or_else(|_| atm::unclear_code("a chosen value the cheat cannot take", "value-out-of-range"))
}

fn amount(c: &crate::model::Cheat, a: &Amount, chosen: &Table) -> Result<Num, Unclear> {
    match a {
        Amount::Num(n) => Ok(*n),
        Amount::Ref(name) => default_of(c, name, chosen),
    }
}

/// With the module, a place in main lies inside it with every byte read or written there: for a pointer path, the
/// pointer at its base.
fn check_inside(module: Option<&CodeModule>, place: &AtmPlace, length: usize) -> Result<(), Unclear> {
    if let Some(m) = module {
        let need = if place.has_path() { 8 } else { length };
        if place.region == "main" && place.offset as u128 + need as u128 > m.image.len() as u128 {
            return atm::unclear_code("a place past the end of the module", "outside");
        }
    }
    Ok(())
}

/// With the module, the bytes a patch or stub writes over must be `expect`, or `data` already: Atmosphère code
/// writes without looking. Not where the module's bytes are not its own.
fn check_module(module: Option<&CodeModule>, place: &AtmPlace, expect: &[u8], data: &[u8]) -> Result<(), Unclear> {
    let Some(m) = module else { return Ok(()) };
    if place.has_path() || place.region != "main" {
        return Ok(());
    }
    if place.offset as u128 + expect.len() as u128 > m.image.len() as u128 {
        return atm::unclear_code("a place past the end of the module", "outside");
    }
    let here = m.bytes(place.offset as usize, expect.len());
    if here != expect && here != data && !m.excluded(place.offset as usize, expect.len()) {
        return atm::unclear_code("the module holds other bytes than `expect`", "expect-mismatch");
    }
    Ok(())
}

fn core_words(
    c: &crate::model::Cheat,
    build_key: Option<&str>,
    module: Option<&CodeModule>,
    chosen: &Table,
) -> Result<Vec<u32>, Unclear> {
    if c.run != "on" && c.run != "action" {
        let code = if c.run == "monitor" { "atmosphere:monitor" } else { "atmosphere:run" };
        return atm::unclear_code(format!("run = \"{}\" has no Atmosphère form", c.run), code);
    }
    if c.toggle.is_some() {
        return atm::unclear_code("toggle buttons have no Atmosphère form", "atmosphere:toggle");
    }
    let mut stores = Vec::new();
    let mut restores = Vec::new();
    let mut conds = Vec::new();
    for op in &c.ops {
        match op {
            Op::Patch(p) => {
                let pl = place(&p.at, build_key, module)?;
                check_inside(module, &pl, p.expect.len())?;
                let data = match &p.encode {
                    Some(e) => {
                        let v = amount(c, &e.value, chosen)?;
                        match encode::arm64_imm(&e.insn, e.width, e.rd, v) {
                            Some(d) => d,
                            None => {
                                return atm::unclear_code("a value its instruction cannot hold", "value-out-of-range")
                            }
                        }
                    }
                    None => p.bytes.clone().unwrap(),
                };
                check_module(module, &pl, &p.expect, &data)?;
                stores.extend(stores_of(&pl, &data));
                restores.extend(stores_of(&pl, &p.expect));
            }
            Op::Write(w) => {
                let pl = place(&w.at, build_key, module)?;
                let len = match &w.value {
                    WriteValue::Bytes(b) => b.len(),
                    _ => type_size(&w.typ).unwrap(),
                };
                check_inside(module, &pl, len)?;
                let data = match &w.value {
                    WriteValue::Bytes(b) => b.clone(),
                    other => {
                        let v = match other {
                            WriteValue::Num(n) => *n,
                            WriteValue::Ref(name) => default_of(c, name, chosen)?,
                            WriteValue::Bytes(_) => unreachable!(),
                        };
                        let v = match v {
                            Num::Bool(b) => Num::Int(i128::from(b)),
                            n => n,
                        };
                        if !fits(&w.typ, v) {
                            return atm::unclear_code("a value its write cannot hold", "value-out-of-range");
                        }
                        scalar::encode(&w.typ, v, true)
                    }
                };
                stores.extend(stores_of(&pl, &data));
            }
            Op::Override(o) => {
                let Some(expect) = &o.expect else {
                    return atm::unclear_code("an override without expect", "atmosphere:override");
                };
                let v = match &o.value {
                    None => 0,
                    Some(a) => {
                        let n = amount(c, a, chosen)?;
                        n.int().unwrap_or(n.as_f64() as i128)
                    }
                };
                let stub = encode::arm64_stub(&o.action, v);
                if stub.len() > expect.len() {
                    return atm::unclear_code("an override whose stub is longer than expect", "atmosphere:override");
                }
                let pl = place(&o.function, build_key, module)?;
                check_inside(module, &pl, stub.len())?;
                check_module(module, &pl, &expect[..stub.len()], &stub)?;
                stores.extend(stores_of(&pl, &stub));
                restores.extend(stores_of(&pl, &expect[..stub.len()]));
            }
            Op::Condition(cond) => conds.push(cond),
            Op::Read(_) => return atm::unclear_code("a monitor has no Atmosphère form", "atmosphere:monitor"),
        }
    }
    if conds.len() > 1 || (!conds.is_empty() && (c.match_ != "all" || c.trigger != "while" || c.interval != 1)) {
        return atm::unclear_code("conditions that Atmosphère cannot say", "atmosphere:condition");
    }
    let mut body = Vec::new();
    for s in &stores {
        body.extend(atm::store_words(&s.place, s.width, s.value)?);
    }
    if let Some(cond) = conds.first() {
        let pl = place(&cond.at, build_key, module)?;
        let unsigned = matches!(cond.typ.as_str(), "u8" | "u16" | "u32" | "u64");
        check_inside(module, &pl, if unsigned { type_size(&cond.typ).unwrap() } else { 1 })?;
        let value = match &cond.value {
            CondValue::Num(n) => Some(*n),
            CondValue::Ref(name) => Some(default_of(c, name, chosen)?),
            _ => None,
        };
        let int_value = match value {
            Some(Num::Int(i)) => Some(i),
            _ => None,
        };
        let Some(v) = int_value.filter(|_| !pl.has_path() && unsigned && atm::condition_code(&cond.op).is_some())
        else {
            return atm::unclear_code("a condition that Atmosphère cannot say", "atmosphere:condition");
        };
        let width = type_size(&cond.typ).unwrap() as u32;
        let mut words = atm::condition_words(&pl, width, &cond.op, v as u64)?;
        words.extend(body);
        words.push(0x2000_0000);
        body = words;
    }
    let mut words;
    if c.run == "action" {
        if c.hold.is_some() || c.ops.iter().any(|op| matches!(op, Op::Write(_))) {
            return atm::unclear_code("an action with writes or hold has no Atmosphère form", "atmosphere:action");
        }
        words = vec![0x8000_0000 | atm::buttons_to_keys(c.press.as_deref().unwrap_or(""))? as u32];
        words.extend(body);
        words.push(0x2000_0000);
    } else if let Some(h) = &c.hold {
        words = vec![0x8000_0000 | atm::buttons_to_keys(h)? as u32];
        words.extend(body);
        if !restores.is_empty() {
            words.push(0x2100_0000);
            for s in &restores {
                words.extend(atm::store_words(&s.place, s.width, s.value)?);
            }
        }
        words.push(0x2000_0000);
    } else {
        words = body;
    }
    if words.is_empty() {
        return atm::unclear_code("nothing to write", "atmosphere:empty");
    }
    Ok(words)
}

/// (same, differ, missing): the names of the original's entries whose code the other file has word for word, has
/// otherwise, or lacks. With effects, code that writes the same bytes at the same places under the same buttons and
/// condition, and puts the same back on release, counts as the same.
pub fn compare(original: &str, regenerated: &str, effects: bool) -> (Vec<String>, Vec<String>, Vec<String>) {
    let table = |text: &str| -> Vec<((String, bool), Entry)> {
        let mut notes = Vec::new();
        let mut out: Vec<((String, bool), Entry)> = Vec::new();
        for e in atm::parse(text, Some(&mut notes)).unwrap_or_default() {
            if !e.words.is_empty() && !atm::is_noop(&e) && e.broken.is_empty() {
                let k = (e.name.clone(), e.master);
                match out.iter_mut().find(|(x, _)| *x == k) {
                    Some(slot) => slot.1 = e,
                    None => out.push((k, e)),
                }
            }
        }
        out
    };
    let (a, b) = (table(original), table(regenerated));
    let (mut same, mut differ, mut missing) = (Vec::new(), Vec::new(), Vec::new());
    for (k, e) in &a {
        match b.iter().find(|(x, _)| x == k) {
            None => missing.push(k.0.clone()),
            Some((_, other)) => {
                let alike =
                    other.words == e.words || (effects && effect(other).is_some() && effect(other) == effect(e));
                if alike {
                    same.push(k.0.clone());
                } else {
                    differ.push(k.0.clone());
                }
            }
        }
    }
    (same, differ, missing)
}

type Effect = (u64, Option<(AtmPlace, u32, &'static str, u64)>, bool, Vec<((String, u64, Option<Vec<u64>>), u8)>);

fn effect(entry: &Entry) -> Option<Effect> {
    let d = atm::derive(entry).ok()?;
    let mut written: Vec<((String, u64, Option<Vec<u64>>), u8)> = Vec::new();
    for s in &d.stores {
        for (i, b) in s.data().into_iter().enumerate() {
            let p = s.place.plus(i as i128);
            let k = (p.region, p.offset, p.path);
            match written.iter_mut().find(|(x, _)| *x == k) {
                Some(slot) => slot.1 = b,
                None => written.push((k, b)),
            }
        }
    }
    written.sort();
    let cond = d.condition.map(|c| (c.place, c.width, c.op, c.value));
    Some((d.keys, cond, d.released.is_some(), written))
}
