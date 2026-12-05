//! Updates (section 17): a file's identity, its versions, the address of its newest version and its change entries.
//!
//! [`check`] says whether bytes are a new version of a loaded file, [`since`] gives the change entries to show,
//! [`carry`] moves what the player set over; the same for packs with [`check_pack`] and [`pairs`].

use std::sync::OnceLock;

use regex::Regex;

use crate::base64;
use crate::evaluate::Choices;
use crate::model::{MncfFile, SignatureResult, ValueSpec};
use crate::pack::{read_pack, Pack};
use crate::scalar::{fits as fits_type, is_float_type, is_id};
use crate::signature::TrustList;
use crate::value::{Num, Table, Value};

pub const MAX_ID: usize = 128;
pub const MAX_URL: usize = 2048;
const UPDATE_KEYS: [&str; 1] = ["url"];
const CHANGE_KEYS: [&str; 7] = ["version", "date", "text", "added", "fixed", "removed", "renamed"];
pub const USER_AGENT: &str = "mncf-update/1";
pub const MAX_REDIRECTS: usize = 5;

// ---- versions

/// Whether a value is a version of section 17.1: 1 to 8 numbers of 1 to 9 digits, separated by dots.
pub fn is_version(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    parts.len() <= 8 && parts.iter().all(|p| (1..=9).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
}

fn numbers(v: &str) -> Vec<u64> {
    let mut parts: Vec<u64> = v.split('.').map(|x| x.parse().expect("a version")).collect();
    while parts.len() > 1 && parts[parts.len() - 1] == 0 {
        parts.pop();
    }
    parts
}

/// -1, 0 or 1 as version a is below, the same as, or above version b; None for a non-version.
pub fn compare(a: &str, b: &str) -> Option<i32> {
    if !is_version(a) || !is_version(b) {
        return None;
    }
    let (mut x, mut y) = (numbers(a), numbers(b));
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    Some(x.cmp(&y) as i32)
}

/// Whether version a is above b, where b None or not a version counts as below every version.
pub fn above(a: Option<&str>, b: Option<&str>) -> bool {
    let Some(a) = a.filter(|a| is_version(a)) else { return false };
    match b.filter(|b| is_version(b)) {
        None => true,
        Some(b) => compare(a, b) == Some(1),
    }
}

// ---- the keys

pub fn is_file_id(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= MAX_ID
        && v.split('/').all(|p| {
            !p.is_empty()
                && p != "."
                && p != ".."
                && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
        })
}

fn url_regex() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| {
        let label = r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?";
        Regex::new(&format!(
            r"^https://({label}(?:\.{label})+)(?::([0-9]{{1,5}}))?(/[A-Za-z0-9\-._~!$&'()*+,;=:@/%]*)?(\?[A-Za-z0-9\-._~!$&'()*+,;=:@/?%]*)?\z"
        ))
        .expect("a valid pattern")
    })
}

/// The host of an address section 17.3 allows, or None when it does not allow it.
pub fn url_host(v: &str) -> Option<String> {
    if v.len() > MAX_URL {
        return None;
    }
    let m = url_regex().captures(v)?;
    // A percent sign that does not start an escape of two hexadecimal digits.
    let b = v.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        if c == b'%' && !(i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit()) {
            return None;
        }
    }
    let host = m.get(1)?.as_str();
    if host.rsplit('.').next().is_some_and(|last| !last.is_empty() && last.bytes().all(|c| c.is_ascii_digit())) {
        return None;
    }
    if let Some(port) = m.get(2) {
        let p: u32 = port.as_str().parse().ok()?;
        if !(1..=65535).contains(&p) {
            return None;
        }
    }
    Some(host.to_string())
}

pub fn is_date(v: &str) -> bool {
    let b = v.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| -> Option<u32> {
        let s = &v[r];
        if s.bytes().all(|c| c.is_ascii_digit()) {
            s.parse().ok()
        } else {
            None
        }
    };
    let (Some(y), Some(mo), Some(d)) = (digits(0..4), digits(5..7), digits(8..10)) else { return false };
    if !(1..=12).contains(&mo) {
        return false;
    }
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][mo as usize - 1];
    (1..=days).contains(&d)
}

/// `[update]`: the address of the newest version, and its host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub url: String,
    pub host: String,
}

/// One change entry (`[[changes]]`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Release {
    pub version: String,
    pub date: Option<String>,
    pub text: Option<String>,
    pub added: Vec<String>,
    pub fixed: Vec<String>,
    pub removed: Vec<String>,
    /// Old name and new name, in file order.
    pub renamed: Vec<(String, String)>,
}

impl Release {
    fn renamed_to(&self, name: &str) -> Option<&str> {
        self.renamed.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

/// The public keys of `signers` (section 12), or none with the warning `signers` when the key breaks a rule.
pub fn read_signers(doc: &Table, warnings: &mut Vec<String>) -> Vec<[u8; 32]> {
    let Some(v) = doc.get("signers") else { return Vec::new() };
    let mut keys: Vec<[u8; 32]> = Vec::new();
    let ok = match v.as_array() {
        Some(list) => list.iter().all(|s| {
            let raw = s.as_str().and_then(base64::decode_canonical).and_then(|r| <[u8; 32]>::try_from(r).ok());
            match raw {
                Some(k) if !keys.contains(&k) => {
                    keys.push(k);
                    true
                }
                _ => false,
            }
        }),
        None => false,
    };
    if !ok {
        warnings.push("signers".into());
        return Vec::new();
    }
    keys
}

/// The keys of section 17.1 of a file or a pack manifest.
pub struct Keys {
    pub id: Option<String>,
    pub update: Option<Update>,
    pub changes: Vec<Release>,
}

/// A name in the lists of a file's change entry: the id of a cheat.
pub fn is_cheat_id_item(v: &Value) -> bool {
    v.as_str().is_some_and(is_id)
}

/// The keys of section 17.1. Problems become warnings. `item` checks one name in the lists of a change entry: an id
/// of a cheat, or a pack's path.
pub fn read_keys(doc: &Table, warnings: &mut Vec<String>, item: &dyn Fn(&Value) -> bool) -> Keys {
    let mut out = Keys { id: None, update: None, changes: Vec::new() };
    if let Some(id) = doc.get("id") {
        match id.as_str() {
            Some(s) if is_file_id(s) => out.id = Some(s.to_string()),
            _ => warnings.push("id".into()),
        }
    }
    let version = doc.get("file_version").and_then(Value::as_str).filter(|v| is_version(v));
    if let Some(u) = doc.get("update") {
        let mut host = None;
        if let Some(t) = u.as_table() {
            for k in t.keys() {
                if !UPDATE_KEYS.contains(&k) {
                    warnings.push(format!("unknown-key:update.{}", k));
                }
            }
            host = t.get("url").and_then(Value::as_str).and_then(url_host);
        }
        match host {
            Some(h) if out.id.is_some() && version.is_some() => {
                let url = u.as_table().and_then(|t| t.get("url")).and_then(Value::as_str).expect("checked");
                out.update = Some(Update { url: url.to_string(), host: h });
            }
            _ => warnings.push("update".into()),
        }
    }
    if let Some(entries) = doc.get("changes") {
        let list = entries.as_array().filter(|a| a.iter().all(Value::is_table));
        match list {
            Some(list) if list.is_empty() || version.is_some() => {
                let mut releases: Vec<Release> = Vec::new();
                for (i, e) in list.iter().enumerate() {
                    let e = e.as_table().expect("checked");
                    for k in e.keys() {
                        if !CHANGE_KEYS.contains(&k) {
                            warnings.push(format!("unknown-key:changes.{}", k));
                        }
                    }
                    match release(e, version.unwrap_or(""), &releases, item) {
                        Some(r) => releases.push(r),
                        None => {
                            let label = match e.get("version") {
                                Some(Value::Str(s)) => s.clone(),
                                _ => (i + 1).to_string(),
                            };
                            warnings.push(format!("changes:{}", label));
                        }
                    }
                }
                releases.sort_by_key(|r| std::cmp::Reverse(numbers(&r.version)));
                out.changes = releases;
            }
            _ => warnings.push("changes".into()),
        }
    }
    out
}

fn names(v: &Value, item: &dyn Fn(&Value) -> bool) -> Option<Vec<String>> {
    let list = v.as_array()?;
    if !list.iter().all(item) {
        return None;
    }
    let out: Vec<String> = list.iter().map(|x| x.as_str().expect("checked").to_string()).collect();
    let mut seen = std::collections::HashSet::new();
    if !out.iter().all(|x| seen.insert(x)) {
        return None;
    }
    Some(out)
}

fn release(e: &Table, file_version: &str, seen: &[Release], item: &dyn Fn(&Value) -> bool) -> Option<Release> {
    let v = e.get("version")?.as_str().filter(|v| is_version(v))?;
    if compare(v, file_version) == Some(1) || seen.iter().any(|r| compare(v, &r.version) == Some(0)) {
        return None;
    }
    let mut r = Release { version: v.to_string(), ..Default::default() };
    if let Some(d) = e.get("date") {
        r.date = Some(d.as_str().filter(|d| is_date(d))?.to_string());
    }
    if let Some(t) = e.get("text") {
        r.text = Some(t.as_str()?.to_string());
    }
    for key in ["added", "fixed", "removed"] {
        if let Some(x) = e.get(key) {
            let n = names(x, item)?;
            match key {
                "added" => r.added = n,
                "fixed" => r.fixed = n,
                _ => r.removed = n,
            }
        }
    }
    let mut all: Vec<&String> = r.added.iter().chain(&r.fixed).chain(&r.removed).collect();
    let total = all.len();
    all.sort();
    all.dedup();
    if all.len() != total {
        return None;
    }
    if let Some(ren) = e.get("renamed") {
        let t = ren.as_table()?;
        let mut targets = std::collections::HashSet::new();
        for (k, x) in t.iter() {
            if !item(&Value::Str(k.to_string())) || !item(x) || r.removed.iter().any(|y| y == k) {
                return None;
            }
            targets.insert(x.as_str().expect("checked").to_string());
            r.renamed.push((k.to_string(), x.as_str().expect("checked").to_string()));
        }
        if targets.len() != t.len() {
            return None;
        }
    }
    Some(r)
}

// ---- a new version (section 17.2)

/// What both files and packs have for section 17.2.
pub trait Versioned {
    fn signature(&self) -> &SignatureResult;
    fn identity(&self) -> Option<&str>;
    fn file_version(&self) -> Option<&str>;
    fn changes(&self) -> &[Release];
    fn game(&self) -> Option<(&str, &str)>;
}

impl Versioned for MncfFile {
    fn signature(&self) -> &SignatureResult {
        &self.signature
    }
    fn identity(&self) -> Option<&str> {
        self.id.as_deref()
    }
    fn file_version(&self) -> Option<&str> {
        self.file_version.as_deref()
    }
    fn changes(&self) -> &[Release] {
        &self.changes
    }
    fn game(&self) -> Option<(&str, &str)> {
        Some((self.platform.name, &self.game_id))
    }
}

impl Versioned for Pack {
    fn signature(&self) -> &SignatureResult {
        &self.signature
    }
    fn identity(&self) -> Option<&str> {
        self.id.as_deref()
    }
    fn file_version(&self) -> Option<&str> {
        self.file_version.as_deref()
    }
    fn changes(&self) -> &[Release] {
        &self.changes
    }
    fn game(&self) -> Option<(&str, &str)> {
        None
    }
}

/// Whether a file is a new version of the one a runtime holds. `reason` is "" when it is, else a reason of
/// Appendix E. `file` is the new file, or pack, where it loads, also when it is not taken.
#[derive(Debug, Clone)]
pub struct UpdateCheck<T> {
    pub reason: String,
    pub file: Option<T>,
    pub from_version: Option<String>,
    pub to_version: Option<String>,
}

impl<T> UpdateCheck<T> {
    pub fn ok(&self) -> bool {
        self.reason.is_empty()
    }
}

/// Step 6: whether a signature line of the new file verifies with a key that signed the old one.
fn signed_by(old: &SignatureResult, new: &SignatureResult) -> bool {
    if old.result == "unsigned" {
        return true;
    }
    for kid in &old.key_ids {
        match old.verified_key(kid) {
            Some(key) => {
                if new.verified.iter().any(|(_, k)| k == key) {
                    return true;
                }
            }
            None => {
                if new.verified_key(kid).is_some() {
                    return true;
                }
            }
        }
    }
    false
}

fn steps(old: &dyn Versioned, new: &dyn Versioned) -> String {
    let r = &new.signature().result;
    if r == "invalid" || r == "revoked" {
        return "update:signature".into();
    }
    if let (Some((op, og)), Some((np, ng))) = (old.game(), new.game()) {
        if op != np || og.to_lowercase() != ng.to_lowercase() {
            return "update:game".into();
        }
    }
    if old.identity().is_none() || new.identity() != old.identity() {
        return "update:id".into();
    }
    if !above(new.file_version(), old.file_version()) {
        return "update:version".into();
    }
    if !signed_by(old.signature(), new.signature()) {
        return "update:signer".into();
    }
    String::new()
}

/// Whether the bytes `data` are a new version of the loaded file `installed` (section 17.2). Load `installed` with
/// the same trust list, so that both signatures are checked against the keys the runtime trusts now.
pub fn check(installed: &MncfFile, data: &[u8], trust: Option<&TrustList>) -> UpdateCheck<MncfFile> {
    match crate::load(data, trust) {
        Err(e) => UpdateCheck {
            reason: format!("update:error:{}", e.code),
            file: None,
            from_version: installed.file_version.clone(),
            to_version: None,
        },
        Ok(new) => UpdateCheck {
            reason: steps(installed, &new),
            from_version: installed.file_version.clone(),
            to_version: new.file_version.clone(),
            file: Some(new),
        },
    }
}

/// Whether the bytes `data` are a new version of the pack `installed` (section 17.6).
pub fn check_pack(installed: &Pack, data: &[u8], trust: Option<&TrustList>) -> UpdateCheck<Pack> {
    match read_pack(data, trust) {
        Err(e) => UpdateCheck {
            reason: format!("update:error:{}", e.code),
            file: None,
            from_version: installed.file_version.clone(),
            to_version: None,
        },
        Ok(new) => UpdateCheck {
            reason: steps(installed, &new),
            from_version: installed.file_version.clone(),
            to_version: new.file_version.clone(),
            file: Some(new),
        },
    }
}

// ---- what to show and what the player set (sections 17.4 and 17.5)

/// The change entries of a file or pack above `version` (None: all of them), newest first.
pub fn since<'a>(f: &'a dyn Versioned, version: Option<&str>) -> Vec<&'a Release> {
    f.changes().iter().filter(|r| above(Some(&r.version), version)).collect()
}

/// The text of a change entry in a language, from the file's translations, or its own text.
pub fn text<'a>(f: &'a MncfFile, release: &'a Release, language: Option<&str>) -> Option<&'a str> {
    if let Some(lang) = language.filter(|l| !l.is_empty()) {
        let entry = f
            .i18n
            .get(lang)
            .and_then(Value::as_table)
            .and_then(|tr| tr.get("changes"))
            .and_then(Value::as_table)
            .and_then(|ch| ch.get(&release.version))
            .and_then(Value::as_table);
        if let Some(Value::Str(s)) = entry.and_then(|e| e.get("text")) {
            return Some(s);
        }
    }
    release.text.as_deref()
}

/// Where each id (or a pack's path) of the version the player has is in file f: old name and new name, None where
/// it is gone. `have` says whether f has a name.
pub fn ids(
    f: &dyn Versioned,
    version: Option<&str>,
    names: &[String],
    have: &dyn Fn(&str) -> bool,
) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    for n in names {
        if !out.iter().any(|(k, _)| k == n) {
            out.push((n.clone(), Some(n.clone())));
        }
    }
    for r in since(f, version).into_iter().rev() {
        for (_, cur) in out.iter_mut() {
            let Some(c) = cur.clone() else { continue };
            if r.removed.contains(&c) {
                *cur = None;
            } else if let Some(to) = r.renamed_to(&c) {
                *cur = Some(to.to_string());
            }
        }
    }
    out.into_iter().map(|(n, cur)| (n, cur.filter(|c| have(c)))).collect()
}

/// Look up a name in the result of [`ids`].
pub fn lookup<'a>(m: &'a [(String, Option<String>)], name: &str) -> Option<&'a str> {
    m.iter().find(|(k, _)| k == name).and_then(|(_, v)| v.as_deref())
}

/// The cheats to mark in file f for a player who had `version`: (new, fixed), ids of f in file order.
pub fn marks(f: &MncfFile, version: Option<&str>) -> (Vec<String>, Vec<String>) {
    use std::collections::HashSet;
    let mut new: HashSet<String> = HashSet::new();
    let mut fixed: HashSet<String> = HashSet::new();
    for r in since(f, version).into_iter().rev() {
        let step = |set: &HashSet<String>, extra: &[String]| -> HashSet<String> {
            let mut s: HashSet<String> = set
                .iter()
                .filter(|x| !r.removed.contains(x))
                .map(|x| r.renamed_to(x).unwrap_or(x).to_string())
                .collect();
            s.extend(extra.iter().cloned());
            s
        };
        new = step(&new, &r.added);
        fixed = step(&fixed, &r.fixed);
    }
    let order = f.cheats.iter().map(|c| c.id.clone());
    let n: Vec<String> = order.clone().filter(|x| new.contains(x)).collect();
    let x: Vec<String> = order.filter(|x| fixed.contains(x) && !new.contains(x)).collect();
    (n, x)
}

/// "" where a value the player chose fits a value of the file, else why not: type, range or choice.
pub fn fits(spec: &ValueSpec, v: &Value) -> &'static str {
    let n = v.num();
    let ok = match n {
        None => false,
        Some(n) => {
            if spec.typ == "bool" {
                n.is_bool()
            } else if is_float_type(&spec.typ) {
                !n.is_bool() && !n.is_nan() && fits_type(&spec.typ, n)
            } else {
                matches!(n, Num::Int(_)) && fits_type(&spec.typ, n)
            }
        }
    };
    if !ok {
        return "type";
    }
    let n = n.expect("checked");
    if spec.min.is_some_and(|m| n.lt(m)) || spec.max.is_some_and(|m| n.gt(m)) {
        return "range";
    }
    if !spec.has_choice(n) {
        return "choice";
    }
    ""
}

/// What the player set, moved to a new version (section 17.5).
#[derive(Debug, Clone, Default)]
pub struct Carried {
    /// A Choices with the new ids.
    pub choices: Choices,
    /// The preset the player chose, where the new version has it.
    pub preset: Option<String>,
    /// Every old cheat id seen: its new id, or None where it is gone.
    pub ids: Vec<(String, Option<String>)>,
    /// Old cheat ids whose settings were dropped, in the order seen.
    pub dropped: Vec<String>,
    /// Old "cheat.value" keys whose value the cheat no longer has.
    pub gone: Vec<String>,
    /// New "cheat.value" keys back at their default: type, range or choice.
    pub reset: Vec<(String, String)>,
}

fn cheat_of(key: &str) -> &str {
    key.split_once('.').map_or(key, |(c, _)| c)
}

/// What the player set for the version `version` of a file, moved to the new version f: the cheats switched on and
/// off, the values and the preset. `kept` names cheats for which the runtime keeps something else, so that their
/// new ids are in the result's `ids` too.
pub fn carry(f: &MncfFile, version: Option<&str>, choices: &Choices, preset: Option<&str>, kept: &[String]) -> Carried {
    let mut seen: Vec<String> = Vec::new();
    let all = choices
        .on
        .iter()
        .chain(&choices.off)
        .map(|s| s.as_str())
        .chain(choices.values.keys().map(cheat_of))
        .chain(kept.iter().map(|s| s.as_str()));
    for cid in all {
        if !seen.iter().any(|x| x == cid) {
            seen.push(cid.to_string());
        }
    }
    let m = ids(f, version, &seen, &|x| f.cheat(x).is_some());
    let mut out = Carried {
        dropped: seen.iter().filter(|c| lookup(&m, c).is_none()).cloned().collect(),
        ids: m.clone(),
        ..Default::default()
    };
    for (src, on) in [(&choices.on, true), (&choices.off, false)] {
        for cid in src {
            if let Some(n) = lookup(&m, cid) {
                let dst = if on { &mut out.choices.on } else { &mut out.choices.off };
                if !dst.iter().any(|x| x == n) {
                    dst.push(n.to_string());
                }
            }
        }
    }
    for (key, value) in choices.values.iter() {
        let (cid, vid) = key.split_once('.').unwrap_or((key, ""));
        let Some(new_cid) = lookup(&m, cid) else { continue };
        let Some(spec) = f.cheat(new_cid).and_then(|c| c.value(vid)) else {
            out.gone.push(key.to_string());
            continue;
        };
        let new_key = format!("{}.{}", new_cid, vid);
        if out.choices.values.contains_key(&new_key) || out.reset.iter().any(|(k, _)| *k == new_key) {
            continue;
        }
        let why = fits(spec, value);
        if why.is_empty() {
            out.choices.values.insert(new_key, value.clone());
        } else {
            out.reset.push((new_key, why.to_string()));
        }
    }
    if let Some(p) = preset {
        if f.presets.iter().any(|x| x.id == p) {
            out.preset = Some(p.to_string());
        }
    }
    out
}

/// Matches the files of an old pack with those of a new one (section 17.6): old path and new path, or None.
pub fn pairs(old: &Pack, new: &Pack, trust: Option<&TrustList>) -> Vec<(String, Option<String>)> {
    let identity = |pf: &crate::pack::PackFile| -> Option<(String, String, String)> {
        if pf.status != "ok" {
            return None;
        }
        let f = crate::load(pf.data.as_deref()?, trust).ok()?;
        Some((f.id.clone()?, f.platform.name.to_string(), f.game_id.to_lowercase()))
    };
    let olds: Vec<(String, Option<(String, String, String)>)> =
        old.files.iter().map(|pf| (pf.path.clone(), identity(pf))).collect();
    let news: Vec<(String, Option<(String, String, String)>)> =
        new.files.iter().map(|pf| (pf.path.clone(), identity(pf))).collect();
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    let mut taken: Vec<String> = Vec::new();
    for (path, ident) in &olds {
        let Some(ident) = ident else { continue };
        let found = news.iter().find(|(p, i)| i.as_ref() == Some(ident) && !taken.contains(p));
        if let Some((p, _)) = found {
            out.push((path.clone(), Some(p.clone())));
            taken.push(p.clone());
        }
    }
    let rest: Vec<String> = olds.iter().map(|(p, _)| p.clone()).filter(|p| !out.iter().any(|(k, _)| k == p)).collect();
    let paths = ids(new, old.file_version.as_deref(), &rest, &|p| news.iter().any(|(n, _)| n == p));
    for (path, target) in paths {
        let old_ident = olds.iter().find(|(p, _)| *p == path).and_then(|(_, i)| i.as_ref());
        let new_ident = |t: &str| news.iter().find(|(p, _)| p == t).and_then(|(_, i)| i.as_ref());
        match target {
            Some(t) if !taken.contains(&t) && (old_ident.is_none() || new_ident(&t).is_none()) => {
                taken.push(t.clone());
                out.push((path, Some(t)));
            }
            _ => out.push((path, None)),
        }
    }
    olds.iter().map(|(p, _)| (p.clone(), out.iter().find(|(k, _)| k == p).and_then(|(_, v)| v.clone()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms() {
        assert!(is_version("1.0.2") && !is_version("1..2") && !is_version("1.2.3.4.5.6.7.8.9"));
        assert_eq!(compare("1.0", "1"), Some(0));
        assert_eq!(compare("1.10", "1.9"), Some(1));
        assert_eq!(url_host("https://cheats.example.org/a%20b"), Some("cheats.example.org".into()));
        assert_eq!(url_host("https://cheats.example.org/a%2"), None);
        assert_eq!(url_host("http://example.org"), None);
        assert_eq!(url_host("https://203.0.113.7"), None);
        assert!(is_date("2024-02-29") && !is_date("2023-02-29"));
    }
}
