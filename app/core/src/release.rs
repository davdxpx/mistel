//! A new version of an `.mncf` file or of a pack's manifest (spec, section 17), as `mistel release` makes it.
//!
//! The file is changed as text, so that the author's comments and layout stay: the `id`, `file_version` and `signers`
//! lines among the file's own keys, the `url` of `[update]`, and a new `[[changes]]` entry before the others. Whatever
//! is changed is read again and checked before anything is written.

use std::path::{Path, PathBuf};

use mncf::update::{self, Release};
use mncf::write::string;
use mncf::{signature, MncfFile};
use serde::Serialize;

use crate::error::{read, write, Error, Result};
use crate::text::{inline_strings, repr, repr_list, string_list, Text};
use crate::Seed;

/// The lines of a `[[changes]]` entry.
pub fn entry_block(r: &Release) -> Vec<String> {
    let mut out = vec!["[[changes]]".to_string(), format!("version = {}", string(&r.version))];
    if let Some(d) = &r.date {
        out.push(format!("date = {}", string(d)));
    }
    if let Some(t) = r.text.as_deref().filter(|t| !t.is_empty()) {
        out.push(format!("text = {}", string(t)));
    }
    for (k, names) in [("added", &r.added), ("fixed", &r.fixed), ("removed", &r.removed)] {
        if !names.is_empty() {
            out.push(format!("{} = {}", k, string_list(names)));
        }
    }
    if !r.renamed.is_empty() {
        out.push(format!("renamed = {}", inline_strings(&r.renamed)));
    }
    out
}

/// The version after `version`: its last number plus one; "1" where it is not a version.
pub fn next_version(version: Option<&str>) -> String {
    match version.filter(|v| update::is_version(v)) {
        None => "1".into(),
        Some(v) => {
            let mut parts: Vec<String> = v.split('.').map(str::to_string).collect();
            let last = parts.pop().unwrap_or_default();
            // shortcut: a last part past u128 is not a version anyone writes; it counts as 0 then.
            parts.push((last.parse::<u128>().unwrap_or(0) + 1).to_string());
            parts.join(".")
        }
    }
}

/// What `make` did: the new text, the change entry, and what the author should know about it.
#[derive(Debug, Clone, Serialize)]
pub struct Made {
    pub text: String,
    pub version: String,
    #[serde(serialize_with = "ser_release")]
    pub entry: Release,
    /// False where the file had an entry for the version already.
    pub written: bool,
    pub notes: Vec<String>,
}

fn ser_release<S: serde::Serializer>(r: &Release, s: S) -> std::result::Result<S::Ok, S::Error> {
    Entry::from(r).serialize(s)
}

/// A change entry as the app shows it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Entry {
    pub version: String,
    pub date: Option<String>,
    pub text: Option<String>,
    pub added: Vec<String>,
    pub fixed: Vec<String>,
    pub removed: Vec<String>,
    pub renamed: Vec<(String, String)>,
}

impl From<&Release> for Entry {
    fn from(r: &Release) -> Entry {
        Entry {
            version: r.version.clone(),
            date: r.date.clone(),
            text: r.text.clone(),
            added: r.added.clone(),
            fixed: r.fixed.clone(),
            removed: r.removed.clone(),
            renamed: r.renamed.clone(),
        }
    }
}

/// `--renamed old=new` texts as pairs, the last one winning where an old name comes twice.
pub fn pairs(texts: &[String]) -> Result<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = Vec::new();
    for t in texts {
        match t.split_once('=') {
            Some((old, new)) if !old.is_empty() && !new.is_empty() => match out.iter_mut().find(|(k, _)| k == old) {
                Some(p) => p.1 = new.to_string(),
                None => out.push((old.to_string(), new.to_string())),
            },
            _ => return Err(Error::Release(format!("--renamed takes old=new, not {}", repr(t)))),
        }
    }
    Ok(out)
}

/// The lists of a change entry from the names of two versions (cheat ids, or the paths of a pack's files).
pub struct Diff {
    pub added: Vec<String>,
    pub fixed: Vec<String>,
    pub removed: Vec<String>,
    pub renamed: Vec<(String, String)>,
}

/// A change entry's lists from the ids of two versions: what was added and removed, with the renames given.
pub fn diff(old: &[String], new: &[String], renamed: &[(String, String)], fixed: &[String]) -> Result<Diff> {
    for (a, b) in renamed {
        if !old.contains(a) {
            return Err(Error::Release(format!("--renamed {}={}: the previous version has no {}", a, b, repr(a))));
        }
        if !new.contains(b) {
            return Err(Error::Release(format!("--renamed {}={}: this version has no {}", a, b, repr(b))));
        }
    }
    let added: Vec<String> =
        new.iter().filter(|x| !old.contains(x) && !renamed.iter().any(|(_, b)| b == *x)).cloned().collect();
    let removed: Vec<String> =
        old.iter().filter(|x| !new.contains(x) && !renamed.iter().any(|(a, _)| a == *x)).cloned().collect();
    for x in fixed {
        if !new.contains(x) {
            return Err(Error::Release(format!("--fixed {}: this version has no {}", x, repr(x))));
        }
        if added.contains(x) {
            return Err(Error::Release(format!("--fixed {}: {} is new in this version", x, repr(x))));
        }
    }
    Ok(Diff { added, fixed: fixed.to_vec(), removed, renamed: renamed.to_vec() })
}

pub fn cheat_ids(f: &MncfFile) -> Vec<String> {
    f.cheats.iter().map(|c| c.id.clone()).collect()
}

/// Removed and added cheats with the same name: probably one cheat that got a new id.
pub fn rename_hints(previous: &MncfFile, current: &MncfFile, added: &[String], removed: &[String]) -> Vec<String> {
    let mut new: Vec<(Option<&str>, &str)> = Vec::new();
    for c in current.cheats.iter().filter(|c| added.contains(&c.id)) {
        let n = c.name.as_deref();
        match new.iter_mut().find(|(k, _)| *k == n) {
            Some(p) => p.1 = &c.id,
            None => new.push((n, &c.id)),
        }
    }
    let mut out = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for c in previous.cheats.iter().filter(|c| removed.contains(&c.id)) {
        if seen.contains(&c.id.as_str()) {
            continue;
        }
        seen.push(&c.id);
        if let Some((_, id)) = new.iter().find(|(k, _)| *k == c.name.as_deref()) {
            out.push(format!(
                "{a} was removed and {id} added with the same name; if it is the same cheat, give --renamed {a}={id} so \
                 that what players set for it follows it",
                a = c.id
            ));
        }
    }
    out
}

/// What a new version gets: everything `mistel release` takes but the files.
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub version: Option<String>,
    pub text: Option<String>,
    /// YYYY-MM-DD; today (in UTC) where None.
    pub date: Option<String>,
    /// `old=new` texts.
    pub renamed: Vec<String>,
    pub fixed: Vec<String>,
    pub id: Option<String>,
    pub url: Option<String>,
    /// The public keys that will sign it.
    pub signers: Vec<[u8; 32]>,
}

/// Today as YYYY-MM-DD, in UTC.
// shortcut: UTC, not the local day Python takes; the app passes the local day from its window.
pub fn today() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let z = (secs / 86400) as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{:04}-{:02}-{:02}", y, m, d)
}

/// The text of a new version. `current` is the loaded text, `previous` the loaded previous version or None.
pub fn make(text: &str, current: &MncfFile, previous: Option<&MncfFile>, o: &Options) -> Result<Made> {
    let signed = signature::split(text.as_bytes()).0;
    let mut t = Text::new(&String::from_utf8_lossy(signed));
    let mut notes = Vec::new();
    let base = match previous {
        Some(p) => p.file_version.as_deref(),
        None => current.file_version.as_deref(),
    };
    let mut version = o.version.clone();
    if version.is_none() {
        if let Some(p) = previous {
            if update::above(current.file_version.as_deref(), p.file_version.as_deref()) {
                version = current.file_version.clone();
            }
        }
    }
    let version = match version {
        Some(v) => v,
        None if previous.is_some() || base.is_some_and(update::is_version) => next_version(base),
        None => "1".into(),
    };
    if !update::is_version(&version) {
        return Err(Error::Release(format!(
            "{} is not a version: numbers separated by dots, such as \"5\" or \"2.1\"",
            repr(&version)
        )));
    }
    if let Some(p) = previous {
        if !update::above(Some(&version), p.file_version.as_deref()) {
            return Err(Error::Release(format!(
                "version {} is not above the previous version {}",
                version,
                p.file_version.as_deref().unwrap_or("None")
            )));
        }
    }
    if let Some(id) = &o.id {
        if !update::is_file_id(id) {
            return Err(Error::Release(format!(
                "{} is not an id: lower-case letters, digits, \".\", \"-\" and \"_\" in parts separated by \"/\"",
                repr(id)
            )));
        }
        t.set_top("id", &string(id), &["name"]);
    } else if current.id.is_none() {
        notes.push("the file has no id: give --id once, so that runtimes can tell its versions apart".into());
    }
    if let Some(url) = &o.url {
        if update::url_host(url).is_none() {
            return Err(Error::Release(format!(
                "{} is not an address a runtime may use: https, a host name, no user name and no \"#\" (spec, \
                 section 17.3)",
                repr(url)
            )));
        }
        t.set_in_table("[update]", "url", &string(url));
    }
    t.set_top("file_version", &string(&version), &["id", "name"]);
    if !o.signers.is_empty() {
        let mut keys = current.signers.clone();
        for k in &o.signers {
            if !keys.contains(k) {
                keys.push(*k);
            }
        }
        let texts: Vec<String> = keys.iter().map(|k| mncf::base64::encode(k)).collect();
        t.set_top("signers", &string_list(&texts), &["file_version", "id", "name"]);
    }

    let had = current.changes.iter().find(|r| update::compare(&r.version, &version) == Some(0)).cloned();
    let written = had.is_none();
    let entry = match had {
        None => {
            let renamed = pairs(&o.renamed)?;
            let d = match previous {
                Some(p) => {
                    let d = diff(&cheat_ids(p), &cheat_ids(current), &renamed, &o.fixed)?;
                    notes.extend(rename_hints(p, current, &d.added, &d.removed));
                    d
                }
                None => {
                    notes.push("without --previous, the entry names no added or removed cheats".into());
                    Diff { added: vec![], fixed: o.fixed.clone(), removed: vec![], renamed }
                }
            };
            let day = o.date.clone().unwrap_or_else(today);
            if !update::is_date(&day) {
                return Err(Error::Release(format!("{} is not a date of the form YYYY-MM-DD", repr(&day))));
            }
            let r = Release {
                version: version.clone(),
                date: Some(day),
                text: o.text.clone(),
                added: d.added,
                fixed: d.fixed,
                removed: d.removed,
                renamed: d.renamed,
            };
            t.add_entry(entry_block(&r));
            if o.text.as_deref().is_none_or(str::is_empty) {
                notes.push("the entry has no text: players see only the version number; give --text".into());
            }
            r
        }
        Some(have) => {
            notes.push(format!("the file has an entry for version {} already; it is kept as it is", version));
            if let Some(p) = previous {
                let d = diff(&cheat_ids(p), &cheat_ids(current), &have.renamed, &[])?;
                let same =
                    |a: &[String], b: &[String]| a.iter().all(|x| b.contains(x)) && b.iter().all(|x| a.contains(x));
                if !same(&d.added, &have.added) || !same(&d.removed, &have.removed) {
                    notes.push(format!(
                        "its lists differ from the cheats: added {}, removed {} by their ids",
                        repr_list(&d.added),
                        repr_list(&d.removed)
                    ));
                }
            }
            have
        }
    };
    let out = t.text();
    let new = mncf::load(out.as_bytes(), None)
        .map_err(|e| Error::Release(format!("the new version does not load ({}: {})", e.code, e.message)))?;
    if new.file_version.as_deref() != Some(version.as_str())
        || (written && !new.changes.iter().any(|r| update::compare(&r.version, &version) == Some(0)))
    {
        return Err(Error::Release("the change entry could not be written; see the warnings of mistel check".into()));
    }
    notes.extend(new.warnings.iter().map(|w| format!("warning {}", w)));
    Ok(Made { text: out, version, entry, written, notes })
}

/// The text signed with each seed, in order.
pub fn sign(text: &str, seeds: &[Seed]) -> Vec<u8> {
    let mut data = text.as_bytes().to_vec();
    for s in seeds {
        data.extend(signature::sign_line(s, text.as_bytes()));
    }
    data
}

pub fn public_keys(seeds: &[Seed]) -> Vec<[u8; 32]> {
    seeds.iter().map(|s| signature::public_key(s)).collect()
}

const WHY: [(&str, &str); 5] = [
    ("update:signature", ", its signature does not verify"),
    ("update:game", ", it is for another game"),
    ("update:id", ", it has another id or none"),
    ("update:version", ", its version is not above the one before"),
    (
        "update:signer",
        ", the version before is signed and no key that signed it signs this one; to change keys, sign one version \
         with the old key and the new one",
    ),
];

/// What a reason code of an update check means, for the end of a sentence.
pub fn why(reason: &str) -> &'static str {
    if reason.starts_with("update:error:") {
        return ", it does not load";
    }
    WHY.iter().find(|(k, _)| *k == reason).map_or("", |(_, v)| v)
}

/// A release run: the file, the previous version, where to write, and with which keys.
pub struct Request<'a> {
    pub file: &'a Path,
    pub previous: Option<&'a Path>,
    pub output: Option<&'a Path>,
    pub options: Options,
    /// The name of each key and its secret, in the order they sign.
    pub keys: Vec<(String, Seed)>,
    /// Write it also where runtimes would not take it as a new version.
    pub force: bool,
}

/// What a release run wrote.
#[derive(Debug, Clone, Serialize)]
pub struct Released {
    pub path: PathBuf,
    pub made: Made,
    /// The names of the keys it is signed with.
    pub signed_by: Vec<String>,
}

/// `mistel release`: makes, signs, checks against the previous version and writes the new version.
pub fn release(r: Request) -> Result<Released> {
    let bytes = read(r.file)?;
    let text = String::from_utf8(bytes)
        .map_err(|e| Error::Value(format!("'utf-8' codec can't decode the file: {}", e.utf8_error())))?;
    let current = mncf::load(text.as_bytes(), None)?;
    let previous = match r.previous {
        Some(p) => Some(mncf::load(&read(p)?, None)?),
        None => None,
    };
    let seeds: Vec<Seed> = r.keys.iter().map(|(_, s)| s.clone()).collect();
    let mut options = r.options;
    options.signers = public_keys(&seeds);
    let mut made = make(&text, &current, previous.as_ref(), &options)?;
    let data = sign(&made.text, &seeds);
    if let (Some(prev), Some(path)) = (&previous, r.previous) {
        if prev.id.is_none() {
            made.notes.push(format!(
                "{} has no id, so runtimes take this version as a new file; from it on, new versions reach players",
                path.display()
            ));
        } else {
            let check = update::check(prev, &data, None);
            if !check.ok() && !r.force {
                return Err(Error::Value(format!(
                    "runtimes would not take this as a new version of {}: {}{}; --force writes it anyway",
                    path.display(),
                    check.reason,
                    why(&check.reason)
                )));
            }
            if !check.ok() {
                made.notes.push(format!("runtimes will not take it as a new version: {}", check.reason));
            }
        }
    }
    let out = r.output.unwrap_or(r.file).to_path_buf();
    write(&out, &data)?;
    Ok(Released { path: out, made, signed_by: r.keys.into_iter().map(|(n, _)| n).collect() })
}

/// What an update check found, in the terms both files and packs have.
struct Checked {
    reason: String,
    ok: bool,
    new_version: Option<String>,
    since: Vec<String>,
    marks: (Vec<String>, Vec<String>),
}

fn entry_line(r: &Release) -> String {
    let mut s = format!("  {}", r.version);
    if let Some(d) = r.date.as_deref().filter(|d| !d.is_empty()) {
        s += &format!(" ({})", d);
    }
    if let Some(t) = r.text.as_deref().filter(|t| !t.is_empty()) {
        s += &format!(": {}", t);
    }
    s
}

/// `mistel update-check` with the newest version given as bytes (`where_` names them): whether runtimes would take it,
/// and the lines that say what players would see.
pub fn update_check(
    path: &Path,
    data: &[u8],
    where_: &str,
    trust: Option<&mncf::TrustList>,
) -> Result<(bool, Vec<String>)> {
    let is_pack = path.extension().is_some_and(|x| x == "mncp");
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let held = read(path)?;
    let no_update = |id: bool| {
        Ok((
            false,
            vec![format!("{} has no [update] that a runtime can use{}", name, if id { "" } else { ", and no id" })],
        ))
    };
    let not_usable = |reason: &str| {
        let what = if is_pack { "pack" } else { ".mncf file" };
        Ok((false, vec![format!("{} is not a usable {}: {}", where_, what, reason)]))
    };
    let (held_version, c) = if is_pack {
        let h = mncf::pack::read_pack(&held, trust)?;
        if h.update.is_none() {
            return no_update(h.id.is_some());
        }
        let c = update::check_pack(&h, data, trust);
        let Some(n) = &c.file else { return not_usable(&c.reason) };
        let since = update::since(n, h.file_version.as_deref()).into_iter().map(entry_line).collect();
        let ok = c.ok();
        (
            h.file_version,
            Checked { reason: c.reason, ok, new_version: n.file_version.clone(), since, marks: Default::default() },
        )
    } else {
        let h = mncf::load(&held, trust)?;
        if h.update.is_none() {
            return no_update(h.id.is_some());
        }
        let c = update::check(&h, data, trust);
        let Some(n) = &c.file else { return not_usable(&c.reason) };
        let since = update::since(n, h.file_version.as_deref()).into_iter().map(entry_line).collect();
        let marks = update::marks(n, h.file_version.as_deref());
        let ok = c.ok();
        (h.file_version, Checked { reason: c.reason, ok, new_version: n.file_version.clone(), since, marks })
    };
    let mut out = Vec::new();
    if !c.reason.is_empty() && c.reason != "update:version" {
        out.push(format!("runtimes would not take it as a new version: {}{}", c.reason, why(&c.reason)));
        return Ok((false, out));
    }
    let same = c
        .new_version
        .as_deref()
        .zip(held_version.as_deref())
        .is_some_and(|(a, b)| update::is_version(a) && update::is_version(b) && update::compare(a, b) == Some(0));
    let order = if c.ok {
        "newer"
    } else if same {
        "the same version"
    } else {
        "older"
    };
    out.push(format!(
        "version {} at the address, {} here: {}",
        c.new_version.as_deref().unwrap_or("none"),
        held_version.as_deref().unwrap_or("none"),
        order
    ));
    if c.ok {
        out.extend(c.since);
        if !c.marks.0.is_empty() {
            out.push(format!("  new: {}", c.marks.0.join(", ")));
        }
        if !c.marks.1.is_empty() {
            out.push(format!("  fixed: {}", c.marks.1.join(", ")));
        }
    } else if order == "older" {
        out.push("runtimes never take an older version, so players keep the one they have".into());
    }
    Ok((true, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_versions() {
        assert_eq!(next_version(Some("4")), "5");
        assert_eq!(next_version(Some("2.9")), "2.10");
        assert_eq!(next_version(None), "1");
        assert_eq!(next_version(Some("v3")), "1");
    }

    #[test]
    fn today_is_a_date() {
        assert!(update::is_date(&today()));
    }
}
