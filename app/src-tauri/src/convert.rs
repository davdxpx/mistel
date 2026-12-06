//! Import and convert: what a dropped file, folder, ZIP or pack holds, and its cheats as `.mncf` through the `mncf`
//! crate, with what became of each cheat and why (spec, section 15).
//!
//! The window plans the queue: which sources make one file, and which game code each is checked against. This side
//! reads the sources, converts them, saves the result and writes it back to Atmosphère. Every input is untrusted:
//! sizes are bounded before anything is read, and ZIPs and packs are read by the format library's own readers.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mistel_core::library;
use mistel_core::Cancel;
use mncf::atmosphere as atm;
use mncf::convert::{self, Options, PatchSource, Source, ATMOSPHERE_LIMITS};
use mncf::module::{module_from_bytes, read_runs, CodeModule};
use mncf::patches;
use mncf::value::{Table, Value};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

/// Folders deeper than this under a dropped folder are not looked into.
const MAX_DEPTH: usize = 12;
/// Files looked at under one dropped folder.
const MAX_FILES: usize = 50_000;
/// Folders looked into under one dropped folder.
const MAX_DIRS: usize = 10_000;
/// Cheat files one dropped thing may hold; the rest is named as left out.
const MAX_SOURCES: usize = 2048;
/// Entries of a ZIP that is opened, as many as a pack may have.
const MAX_ENTRIES: usize = mncf::pack::MAX_ENTRIES;
/// The bytes read from one dropped thing (files, and ZIP entries as they inflate), and by one job.
const READ_BUDGET: u64 = mncf::pack::MAX_TOTAL as u64;
/// The largest ZIP or pack that is opened.
const MAX_ZIP: u64 = mncf::pack::MAX_TOTAL as u64;
/// The largest code module read from a dump: a little more than the largest image.
const MAX_MODULE: u64 = mncf::module::MAX_IMAGE as u64 + 0x1000;
/// How long a look into the dump folders holds.
const DUMPS_FRESH: Duration = Duration::from_secs(30);

/// What a cheat source is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Atmosphere,
    Ips,
    Ips32,
    Pchtxt,
    Mncf,
}

impl Kind {
    fn is_patch(self) -> bool {
        matches!(self, Kind::Ips | Kind::Ips32 | Kind::Pchtxt)
    }
}

/// One file with cheats: on its own, in a folder, in a ZIP, or in a pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceFile {
    /// The file on disk; for an entry, the ZIP or pack it is in.
    pub path: PathBuf,
    /// The entry's path inside the ZIP or pack.
    pub entry: Option<String>,
    /// Where it is, from the dropped thing's name down: `cheats.zip/atmosphere/.../0123456789ABCDEF.txt`.
    pub name: String,
    pub kind: Kind,
    /// The build ID of the module it is for, where its name or its own text says it, upper case.
    pub build_id: Option<String>,
    /// The title ID, where the path or the file says it.
    pub game_id: Option<String>,
    pub game_name: Option<String>,
    /// The version players see, where the name says it.
    pub version: Option<String>,
    /// Cheats with code (Atmosphère, `.mncf`) or patches (patch files).
    pub count: usize,
    /// EdiZon section markers in an Atmosphère file.
    pub sections: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub name: String,
    pub why: String,
}

/// What one dropped path holds.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub path: PathBuf,
    pub name: String,
    /// file, folder, zip or pack.
    pub container: &'static str,
    pub sources: Vec<SourceFile>,
    /// Files that look like cheat files but do not read, with why.
    pub skipped: Vec<Skipped>,
    /// Other files, left alone.
    pub others: usize,
    /// Why nothing in it could be looked at.
    pub error: Option<String>,
    /// The bytes it may still read; past them the rest is not looked at.
    #[serde(skip)]
    left: u64,
    #[serde(skip)]
    over: bool,
}

/// A module of a dump and its build ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleInfo {
    pub name: String,
    pub build_id: String,
}

/// A dump folder: the code of one game version, from the player's own console.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DumpInfo {
    pub path: PathBuf,
    pub game_id: Option<String>,
    /// In the order of a dump: rtld, main, subsdk0 to subsdk9, sdk.
    pub modules: Vec<ModuleInfo>,
    /// Whether a `main.changed.tsv` lists the places an emulator rewrote.
    pub changed: bool,
}

/// One source of a job, as the window resolved it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobSource {
    pub file: SourceFile,
    /// The build ID, where the file does not say it: the main module of the dump it is checked against.
    pub build_id: Option<String>,
    pub version: Option<String>,
    /// The dump whose module the cheats are checked against; None keeps them as written.
    pub dump: Option<PathBuf>,
    /// The dump's module a patch file is for: main, sdk, subsdk0 and so on.
    pub module: Option<String>,
}

/// Sources that become one `.mncf` file.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    /// Names the job in the progress events.
    pub id: u32,
    pub sources: Vec<JobSource>,
    pub game_id: String,
    /// The file's title.
    pub name: Option<String>,
    /// Where the cheats came from: the dropped file, folder or ZIP.
    pub origin: Option<String>,
    /// The author to name where the sources credit nobody.
    pub author: Option<String>,
    /// movz and fmov patches become values the player sets.
    pub values: bool,
    /// The instructions go beside each patch.
    pub asm: bool,
    /// Places the emulator rewrote (`<module>.changed.tsv` in the dump) are not taken for patterns or `expect`.
    pub exclude: bool,
}

/// A build of the result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildRow {
    pub key: String,
    pub build_id: Option<String>,
    pub version: String,
    /// The build ID of the module the cheats were checked against, where there was one.
    pub checked: Option<String>,
    /// Places of that module left out because the emulator rewrote them.
    pub excluded: usize,
    /// The job's sources that made this build.
    pub sources: Vec<usize>,
}

/// What became of one cheat of one build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheatRow {
    /// Its id in the file; empty for a cheat that is not in it.
    pub id: String,
    pub name: String,
    /// The build key; empty where the row is about every build.
    pub build: String,
    /// pattern, build, raw, restore or unreadable.
    pub outcome: String,
    pub why: String,
    pub notes: Vec<String>,
}

/// One converted (or read) `.mncf` file.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobResult {
    pub text: String,
    pub name: String,
    pub game_id: String,
    pub game_name: Option<String>,
    pub builds: Vec<BuildRow>,
    pub cheats: Vec<CheatRow>,
    pub authors: Vec<String>,
    pub warnings: Vec<String>,
    /// Lines of the sources that are no cheat code, kept in the file's `about`.
    pub notes: Vec<String>,
}

/// Why a job, a save or a write-back did not happen. `stopped` when the player stopped it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    pub code: String,
    pub message: String,
}

fn fail(code: &str, message: impl Into<String>) -> Failure {
    Failure {
        code: code.into(),
        message: message.into(),
    }
}

type Done<T> = Result<T, Failure>;

// ---- reading what was dropped

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

fn hex16(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn ext_of(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    base.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

fn stem_of(name: &str) -> &str {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    base.rsplit_once('.').map_or(base, |(s, _)| s)
}

/// The text of a cheat file: UTF-8 without a byte order mark, else each byte as one character (Latin-1).
fn text_of(data: &[u8]) -> String {
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    match std::str::from_utf8(data) {
        Ok(t) => t.to_string(),
        Err(_) => data.iter().map(|&b| b as char).collect(),
    }
}

/// The first version-like part of a name: digits with at least one dot, such as `1.0.2` in `lumen 1.0.2.txt`.
pub fn version_in(name: &str) -> Option<String> {
    let b = name.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let free = |k: usize| k == 0 || !(b[k - 1].is_ascii_alphanumeric() || b[k - 1] == b'.');
        // a version starts on its own, or after a lone "v": "v1.10"
        if b[i].is_ascii_digit() && (free(i) || (matches!(b[i - 1], b'v' | b'V') && free(i - 1))) {
            let start = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                i += 1;
            }
            let run = &name[start..i];
            let part = run.trim_end_matches('.');
            // "1.0.2.txt": the dot before the extension ends the version
            let alone = i >= b.len() || run.ends_with('.') || !b[i].is_ascii_alphanumeric();
            if alone && part.contains('.') && part.split('.').count() <= 4 {
                return Some(part.to_string());
            }
        } else {
            i += 1;
        }
    }
    None
}

/// The title ID among the parts of a path: a folder named by 16 hexadecimal digits starting with 01.
fn game_in<'a>(parts: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut found = None;
    for p in parts {
        if hex16(p) && p.starts_with("01") {
            found = Some(p.to_uppercase());
        }
    }
    found
}

struct Classified {
    kind: Kind,
    build_id: Option<String>,
    game_id: Option<String>,
    game_name: Option<String>,
    count: usize,
    sections: usize,
}

fn section_marker(name: &str) -> bool {
    let n: String = name
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    n.starts_with("--sectionstart:")
}

/// What a file with this name and these bytes is. None for a file that is no cheat file (a readme); an error for one
/// that should be and does not read.
fn classify(name: &str, data: &[u8]) -> Result<Option<Classified>, String> {
    let ext = ext_of(name);
    let stem = stem_of(name);
    match ext.as_str() {
        "mncf" => {
            let f = mncf::load(data, None).map_err(|e| format!("{} ({})", e.message, e.code))?;
            Ok(Some(Classified {
                kind: Kind::Mncf,
                build_id: None,
                game_id: Some(f.game_id.to_uppercase()),
                game_name: f.game_name.clone(),
                count: f.cheats.len(),
                sections: 0,
            }))
        }
        "ips" | "ips32" | "pchtxt" => {
            let f = patches::read(data).map_err(|e| e.0)?;
            let kind = match f.format.as_str() {
                "ips" => Kind::Ips,
                "ips32" => Kind::Ips32,
                _ if ext == "pchtxt" => Kind::Pchtxt,
                _ => return Err("not an IPS file: it starts with neither PATCH nor IPS32".into()),
            };
            if f.patches.is_empty() {
                return Err("no patch in it".into());
            }
            Ok(Some(Classified {
                kind,
                build_id: f.build_id.clone().or_else(|| patches::build_id_of(name)),
                game_id: None,
                game_name: None,
                count: f.patches.len(),
                sections: 0,
            }))
        }
        "txt" => {
            let text = text_of(data);
            let mut notes = Vec::new();
            let named = hex16(stem);
            let entries = match atm::parse(&text, Some(&mut notes)) {
                Ok(e) => e,
                Err(e) if named => return Err(e.0),
                Err(_) => return Ok(None),
            };
            let count = entries
                .iter()
                .filter(|e| !e.words.is_empty() && !atm::is_noop(e))
                .count();
            if count == 0 {
                return if named {
                    Err("no cheat code in it".into())
                } else {
                    Ok(None)
                };
            }
            Ok(Some(Classified {
                kind: Kind::Atmosphere,
                build_id: named.then(|| stem.to_uppercase()),
                game_id: None,
                game_name: None,
                count,
                sections: entries.iter().filter(|e| section_marker(&e.name)).count(),
            }))
        }
        _ => Ok(None),
    }
}

const CANDIDATES: [&str; 7] = ["txt", "ips", "ips32", "pchtxt", "mncf", "zip", "mncp"];

/// Limits of one look into a dropped folder.
#[derive(Clone, Copy)]
struct Limits {
    dirs: usize,
    files: usize,
}

const LIMITS: Limits = Limits {
    dirs: MAX_DIRS,
    files: MAX_FILES,
};

/// Every file under a folder, sorted, not following links, at most MAX_DEPTH deep, `limits.dirs` folders and
/// `limits.files` files many. The limits are checked before a folder is queued or a file taken, a folder is read
/// only as far as they still allow, and what they left out is named in `problems`.
fn walk(root: &Path, limits: Limits, problems: &mut Vec<Skipped>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![(root.to_path_buf(), 0usize)];
    let mut queued = 1usize;
    let (mut too_deep, mut dirs_out, mut files_out) = (false, false, false);
    while let Some((dir, depth)) = todo.pop() {
        let rd = match std::fs::read_dir(&dir) {
            Ok(r) => r,
            Err(e) => {
                problems.push(Skipped {
                    name: dir.display().to_string(),
                    why: e.to_string(),
                });
                continue;
            }
        };
        // no more of a folder than the limits still allow, and one more to know there was more
        let room = limits.files.saturating_sub(out.len()) + limits.dirs.saturating_sub(queued) + 1;
        let mut items: Vec<_> = rd.filter_map(|e| e.ok()).take(room).collect();
        if items.len() == room {
            problems.push(Skipped {
                name: dir.display().to_string(),
                why: "holds more than Mistel looks at: part of it was not looked at".into(),
            });
        }
        items.sort_by_key(|e| e.file_name());
        let mut dirs = Vec::new();
        for e in items {
            let Ok(meta) = std::fs::symlink_metadata(e.path()) else {
                continue;
            };
            if meta.is_dir() {
                if depth + 1 >= MAX_DEPTH {
                    too_deep = true;
                } else if queued >= limits.dirs {
                    dirs_out = true;
                } else {
                    queued += 1;
                    dirs.push((e.path(), depth + 1));
                }
            } else if meta.is_file() {
                if out.len() >= limits.files {
                    files_out = true;
                } else {
                    out.push(e.path());
                }
            }
        }
        // depth first, in name order
        todo.extend(dirs.into_iter().rev());
    }
    let name = root.display().to_string();
    for (left_out, why) in [
        (
            too_deep,
            format!(
                "folders more than {} levels deep were not looked at",
                MAX_DEPTH
            ),
        ),
        (
            dirs_out,
            format!(
                "more than {} folders: the rest was not looked at",
                limits.dirs
            ),
        ),
        (
            files_out,
            format!(
                "more than {} files: the rest was not looked at",
                limits.files
            ),
        ),
    ] {
        if left_out {
            problems.push(Skipped {
                name: name.clone(),
                why,
            });
        }
    }
    out
}

impl Found {
    fn add(&mut self, path: &Path, entry: Option<String>, name: String, data: &[u8]) {
        match classify(&name, data) {
            Ok(None) => self.others += 1,
            Err(why) => self.skipped.push(Skipped { name, why }),
            Ok(Some(_)) if self.sources.len() >= MAX_SOURCES => self.skipped.push(Skipped {
                name,
                why: format!("more than {} cheat files in one place", MAX_SOURCES),
            }),
            Ok(Some(c)) => {
                let parts: Vec<&str> = name.split('/').collect();
                let game_id = c.game_id.or_else(|| game_in(parts.iter().copied()));
                let parent = parts.len().checked_sub(2).map(|i| parts[i]).unwrap_or("");
                let version = if c.kind == Kind::Mncf {
                    None
                } else {
                    version_in(stem_of(&name)).or_else(|| version_in(parent))
                };
                self.sources.push(SourceFile {
                    path: path.to_path_buf(),
                    entry,
                    name,
                    kind: c.kind,
                    build_id: c.build_id,
                    game_id,
                    game_name: c.game_name,
                    version,
                    count: c.count,
                    sections: c.sections,
                });
            }
        }
    }

    /// Takes `n` bytes from what this dropped thing may still read; false, and the rest not looked at, past it.
    fn take(&mut self, n: u64) -> bool {
        if self.over || n > self.left {
            self.over = true;
            return false;
        }
        self.left -= n;
        true
    }

    /// A ZIP's or pack's cheat files, under `prefix/` (the name it shows them by).
    fn add_archive(&mut self, path: &Path, prefix: &str, pack: bool) {
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if size > MAX_ZIP {
            self.skipped.push(Skipped {
                name: prefix.into(),
                why: "larger than an archive Mistel opens".into(),
            });
            return;
        }
        let data = match std::fs::read(path) {
            Ok(d) => d,
            Err(e) => {
                return self.skipped.push(Skipped {
                    name: prefix.into(),
                    why: e.to_string(),
                })
            }
        };
        if pack {
            // the pack reader keeps its own limits: 4096 entries, 256 MiB in all
            let p = match mncf::pack::read_pack(&data, None) {
                Ok(p) => p,
                Err(e) => {
                    return self.skipped.push(Skipped {
                        name: prefix.into(),
                        why: e.message,
                    })
                }
            };
            for f in p.files {
                let name = format!("{}/{}", prefix, f.path);
                match (f.status.as_str(), &f.data) {
                    ("ok", Some(d)) => {
                        if !self.take(d.len() as u64) {
                            return;
                        }
                        self.add(path, Some(f.path.clone()), name, d)
                    }
                    ("hash", _) => self.skipped.push(Skipped {
                        name,
                        why: "its bytes differ from the pack's list".into(),
                    }),
                    _ => self.skipped.push(Skipped {
                        name,
                        why: "the pack lists it, but it is not in the pack".into(),
                    }),
                }
            }
            return;
        }
        let zip = match mncf::zip::Archive::open(&data) {
            Ok(z) => z,
            Err(e) => {
                return self.skipped.push(Skipped {
                    name: prefix.into(),
                    why: e.0,
                })
            }
        };
        if zip.entries.len() > MAX_ENTRIES {
            return self.skipped.push(Skipped {
                name: prefix.into(),
                why: format!("more than {} entries", MAX_ENTRIES),
            });
        }
        // Entries that share one local header read the same data again and again: a ZIP bomb's trick.
        let mut places = std::collections::HashSet::new();
        if !zip.entries.iter().all(|e| places.insert(e.header_offset())) {
            return self.skipped.push(Skipped {
                name: prefix.into(),
                why: "two entries share one place in the ZIP (possibly a ZIP bomb)".into(),
            });
        }
        for e in &zip.entries {
            if e.name.ends_with('/') {
                continue;
            }
            let name = format!("{}/{}", prefix, e.name.trim_start_matches('/'));
            if !CANDIDATES[..5].contains(&ext_of(&e.name).as_str()) {
                self.others += 1;
                continue;
            }
            if e.size > mncf::MAX_FILE as u64 {
                self.skipped.push(Skipped {
                    name,
                    why: "larger than a cheat file can be".into(),
                });
                continue;
            }
            // the size the entry claims; the reader gives no more than that (a longer stream fails its CRC-32)
            if !self.take(e.size) {
                return;
            }
            match zip.read(e, mncf::MAX_FILE) {
                Ok(d) => self.add(path, Some(e.name.clone()), name, &d),
                Err(err) => self.skipped.push(Skipped { name, why: err.0 }),
            }
        }
    }

    /// One file of the dropped thing: a cheat file, or a ZIP or pack whose entries are.
    fn look_at(&mut self, path: &Path, name: String) {
        if self.over {
            return;
        }
        let ext = ext_of(&name);
        if !CANDIDATES.contains(&ext.as_str()) {
            self.others += 1;
            return;
        }
        if ext == "zip" || ext == "mncp" {
            // the name ends in "." and the extension, in any case
            let prefix = name[..name.len() - ext.len() - 1].to_string();
            return self.add_archive(path, &prefix, ext == "mncp");
        }
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if size > mncf::MAX_FILE as u64 {
            return self.skipped.push(Skipped {
                name,
                why: "larger than a cheat file can be".into(),
            });
        }
        if !self.take(size) {
            return;
        }
        match std::fs::read(path) {
            Ok(d) => self.add(path, None, name, &d),
            Err(e) => self.skipped.push(Skipped {
                name,
                why: e.to_string(),
            }),
        }
    }
}

/// What a dropped file, folder, ZIP or pack holds, reading at most READ_BUDGET bytes of it.
pub fn inspect_one(path: &Path) -> Found {
    inspect_bounded(path, READ_BUDGET, LIMITS)
}

fn inspect_bounded(path: &Path, budget: u64, limits: Limits) -> Found {
    let name = file_name(path);
    let mut found = Found {
        path: path.to_path_buf(),
        name: name.clone(),
        container: "file",
        sources: Vec::new(),
        skipped: Vec::new(),
        others: 0,
        error: None,
        left: budget,
        over: false,
    };
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => {
            found.error = Some(e.to_string());
            return found;
        }
    };
    if meta.is_dir() {
        found.container = "folder";
        let mut problems = Vec::new();
        for f in walk(path, limits, &mut problems) {
            if found.over {
                break;
            }
            let rel = f.strip_prefix(path).unwrap_or(&f);
            let rel: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            found.look_at(&f, format!("{}/{}", name, rel.join("/")));
        }
        found.skipped.extend(problems);
    } else {
        found.container = match ext_of(&name).as_str() {
            "zip" => "zip",
            "mncp" => "pack",
            _ => "file",
        };
        found.look_at(path, name.clone());
    }
    if found.over {
        found.skipped.push(Skipped {
            name: name.clone(),
            why: format!(
                "Mistel reads at most {} MiB of what is dropped at once: the rest was not looked at",
                READ_BUDGET >> 20
            ),
        });
    }
    // The folders above the dropped thing may name the game; a lone source may take its version from the name.
    let outer = game_in(
        path.ancestors()
            .skip(1)
            .filter_map(|a| a.file_name()?.to_str()),
    );
    let lone = found.sources.len() == 1;
    for s in &mut found.sources {
        if s.game_id.is_none() {
            s.game_id = outer.clone();
        }
        if lone && s.version.is_none() && s.kind != Kind::Mncf {
            s.version = version_in(if found.container == "folder" {
                &name
            } else {
                stem_of(&name)
            });
        }
    }
    if found.sources.is_empty() && found.error.is_none() && found.skipped.is_empty() {
        found.error = Some(match found.container {
            "folder" => "No cheat files in this folder".into(),
            "zip" => "No cheat files in this ZIP".into(),
            "pack" => "No cheat files in this pack".into(),
            _ => "Not a cheat file Mistel reads".into(),
        });
    }
    found
}

/// What the dropped or picked paths hold, all of them together reading at most READ_BUDGET bytes.
pub fn inspect(paths: &[PathBuf]) -> Vec<Found> {
    inspect_all(paths, READ_BUDGET, LIMITS)
}

/// The paths in turn, each going on with what the ones before it left of `budget`.
fn inspect_all(paths: &[PathBuf], budget: u64, limits: Limits) -> Vec<Found> {
    let mut left = budget;
    paths
        .iter()
        .map(|p| {
            let found = inspect_bounded(p, left, limits);
            left = found.left;
            found
        })
        .collect()
}

// ---- dumps

/// The build ID in an NSO file's header, without the zero bytes at its end, or None for a file that is no NSO.
fn nso_id(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut head = [0u8; 0x60];
    std::fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
    if &head[..4] != b"NSO0" {
        return None;
    }
    let id: String = head[0x40..0x60]
        .iter()
        .map(|b| format!("{:02X}", b))
        .collect();
    let id = patches::trim_build_id(&id);
    (id != "0000000000000000").then_some(id)
}

/// The dumps under the folders, with the build ID of each of their modules.
pub fn find_dumps(folders: &[PathBuf]) -> Vec<DumpInfo> {
    let mut problems = Vec::new();
    library::find_dumps(folders, &mut problems)
        .into_iter()
        .map(|d| {
            let modules = d
                .modules
                .iter()
                .filter_map(|m| {
                    Some(ModuleInfo {
                        name: m.clone(),
                        build_id: nso_id(&d.path.join(m))?,
                    })
                })
                .collect();
            DumpInfo {
                changed: d.path.join("main.changed.tsv").is_file(),
                path: d.path,
                game_id: d.game_id,
                modules,
            }
        })
        .collect()
}

/// A dump's module, read and checked, with the places the emulator rewrote left out where asked and listed.
fn load_module(dump: &Path, name: &str, exclude: bool) -> Done<CodeModule> {
    if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") {
        return Err(fail("error", format!("{:?} is no module name", name)));
    }
    let p = dump.join(name);
    let size = std::fs::metadata(&p)
        .map_err(|e| fail("source", format!("{}: {}", p.display(), e)))?
        .len();
    if size > MAX_MODULE {
        return Err(fail(
            "source",
            format!("{} is larger than any code module", p.display()),
        ));
    }
    let data = std::fs::read(&p).map_err(|e| fail("source", format!("{}: {}", p.display(), e)))?;
    let mut m = module_from_bytes(&data)
        .map_err(|e| fail("source", format!("{}: {}", p.display(), e.0)))?;
    if exclude {
        let tsv = dump.join(format!("{}.changed.tsv", name));
        if tsv.is_file() {
            let len = std::fs::metadata(&tsv).map(|m| m.len()).unwrap_or(0);
            if len > mncf::MAX_FILE as u64 {
                return Err(fail(
                    "source",
                    format!("{} is larger than a list of places can be", tsv.display()),
                ));
            }
            let text = std::fs::read_to_string(&tsv)
                .map_err(|e| fail("source", format!("{}: {}", tsv.display(), e)))?;
            m.exclude = read_runs(&text)
                .map_err(|e| fail("source", format!("{}: {}", tsv.display(), e.0)))?;
        }
    }
    Ok(m)
}

// ---- one job

/// Reads one job's sources: each ZIP or pack is read and checked once, however many of its entries the job uses,
/// and the job reads at most READ_BUDGET bytes in all.
struct Reader {
    archives: HashMap<PathBuf, Arc<Vec<u8>>>,
    /// The entries of each ZIP, its central directory parsed once.
    zips: HashMap<PathBuf, Arc<Vec<mncf::zip::Entry>>>,
    packs: HashMap<PathBuf, Arc<HashMap<String, Vec<u8>>>>,
    left: u64,
    /// Archives read from disk.
    opened: usize,
    /// Central directories parsed.
    parsed: usize,
}

impl Reader {
    fn new() -> Reader {
        Reader {
            archives: HashMap::new(),
            zips: HashMap::new(),
            packs: HashMap::new(),
            left: READ_BUDGET,
            opened: 0,
            parsed: 0,
        }
    }

    fn take(&mut self, f: &SourceFile, n: u64) -> Done<()> {
        if n > self.left {
            return Err(fail(
                "source",
                format!("{}: a job reads at most {} MiB", f.name, READ_BUDGET >> 20),
            ));
        }
        self.left -= n;
        Ok(())
    }

    fn archive(&mut self, f: &SourceFile) -> Done<Arc<Vec<u8>>> {
        if let Some(a) = self.archives.get(&f.path) {
            return Ok(a.clone());
        }
        let size = std::fs::metadata(&f.path)
            .map_err(|e| fail("source", format!("{}: {}", f.name, e)))?
            .len();
        if size > MAX_ZIP {
            return Err(fail(
                "source",
                format!("{} is in an archive larger than Mistel opens", f.name),
            ));
        }
        let data = Arc::new(
            std::fs::read(&f.path).map_err(|e| fail("source", format!("{}: {}", f.name, e)))?,
        );
        self.opened += 1;
        self.archives.insert(f.path.clone(), data.clone());
        Ok(data)
    }

    /// The bytes of a source: a file, an entry of a ZIP, or a file of a pack whose hash matches.
    fn read(&mut self, f: &SourceFile) -> Done<Vec<u8>> {
        let Some(entry) = &f.entry else {
            let size = std::fs::metadata(&f.path)
                .map_err(|e| fail("source", format!("{}: {}", f.name, e)))?
                .len();
            if size > mncf::MAX_FILE as u64 {
                return Err(fail(
                    "source",
                    format!("{} is larger than a cheat file can be", f.name),
                ));
            }
            self.take(f, size)?;
            return std::fs::read(&f.path)
                .map_err(|e| fail("source", format!("{}: {}", f.name, e)));
        };
        if ext_of(&f.path.to_string_lossy()) == "mncp" {
            if !self.packs.contains_key(&f.path) {
                let data = self.archive(f)?;
                let p = mncf::pack::read_pack(&data, None)
                    .map_err(|e| fail("source", format!("{}: {}", f.name, e.message)))?;
                let files = p
                    .files
                    .into_iter()
                    .filter(|x| x.status == "ok")
                    .filter_map(|x| Some((x.path, x.data?)))
                    .collect();
                self.packs.insert(f.path.clone(), Arc::new(files));
            }
            let d = self.packs[&f.path].get(entry).cloned().ok_or_else(|| {
                fail(
                    "source",
                    format!("{} is no longer in the pack as its list says", f.name),
                )
            })?;
            self.take(f, d.len() as u64)?;
            return Ok(d);
        }
        let data = self.archive(f)?;
        if !self.zips.contains_key(&f.path) {
            let zip = mncf::zip::Archive::open(&data)
                .map_err(|e| fail("source", format!("{}: {}", f.name, e.0)))?;
            self.parsed += 1;
            self.zips.insert(f.path.clone(), Arc::new(zip.entries));
        }
        let entries = self.zips[&f.path].clone();
        let e = entries
            .iter()
            .find(|e| &e.name == entry)
            .ok_or_else(|| fail("source", format!("{} is no longer in the ZIP", f.name)))?;
        if e.size > mncf::MAX_FILE as u64 {
            return Err(fail(
                "source",
                format!("{} is larger than a cheat file can be", f.name),
            ));
        }
        // the size the entry claims; the reader gives no more (a longer stream fails its CRC-32)
        self.take(f, e.size)?;
        mncf::zip::read_entry(&data, e, mncf::MAX_FILE)
            .map_err(|err| fail("source", format!("{}: {}", f.name, err.0)))
    }
}

/// ARM64 instructions as text for the `asm` fields, or None where the bytes are not whole instructions.
fn asm_of(bytes: &[u8], at: u64) -> Option<String> {
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let lines = crate::editor::disasm(bytes, at as usize);
    (!lines.iter().any(|l| l.starts_with(".word"))).then(|| lines.join("; "))
}

fn upper16(s: &str) -> String {
    s.chars().take(16).collect::<String>().to_uppercase()
}

fn same_build(a: &str, b: &str) -> bool {
    let (a, b) = (a.to_uppercase(), b.to_uppercase());
    a.starts_with(&upper16(&b)) || b.starts_with(&upper16(&a))
}

fn first_upper(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// The range a value of this type can take, in words.
fn range_of(spec: &Table) -> String {
    let num = |k: &str| spec.get(k).and_then(Value::num).map(|n| n.to_string());
    if let (Some(a), Some(b)) = (num("min"), num("max")) {
        return format!(" {} to {}", a, b);
    }
    let typ = spec.get("type").and_then(Value::as_str).unwrap_or("");
    let bits: Option<u32> = typ.get(1..).and_then(|b| b.parse().ok());
    match (typ.chars().next(), bits) {
        (Some('u'), Some(b)) if b <= 64 => {
            format!(" 0 to {}", if b == 64 { u64::MAX } else { (1u64 << b) - 1 })
        }
        (Some('i'), Some(b)) if (2..=64).contains(&b) => {
            format!(" {} to {}", -(1i128 << (b - 1)), (1i128 << (b - 1)) - 1)
        }
        _ => num("default")
            .map(|d| format!(", now {}", d))
            .unwrap_or_default(),
    }
}

/// A place in words: `12-byte pattern in main`, `main+0x1A2B0, offset for 1.0.2`, `heap+0x40`.
fn place(at: &Table, key: Option<&str>) -> (bool, String) {
    let module = at.get("module").and_then(Value::as_str);
    let base = module
        .or_else(|| at.get("region").and_then(Value::as_str))
        .unwrap_or("main");
    let hex = |v: &Value| v.as_int().map(|n| format!("0x{:X}", n)).unwrap_or_default();
    let mut text = if let Some(find) = at.get("find").and_then(Value::as_str) {
        return (
            true,
            format!(
                "{}-byte pattern in {}",
                find.split_whitespace().count(),
                module.unwrap_or("main")
            ),
        );
    } else if let Some(offsets) = at.get("offsets").and_then(Value::as_table) {
        let k = key
            .filter(|k| offsets.contains_key(k))
            .or_else(|| offsets.first_key())
            .unwrap_or("");
        let off = offsets.get(k).map(hex).unwrap_or_default();
        let builds: Vec<&str> = offsets.keys().collect();
        let which = if key.is_some() || builds.len() == 1 {
            format!("offset for {}", k)
        } else {
            format!("offsets for {}", builds.join(", "))
        };
        format!("{}+{}, {}", base, off, which)
    } else if at.get("offset").is_some() {
        format!("{}+{}", base, at.get("offset").map(hex).unwrap_or_default())
    } else if let Some(a) = at.get("address") {
        format!("address {}", hex(a))
    } else {
        "a place".into()
    };
    if at
        .get("path")
        .and_then(Value::as_array)
        .is_some_and(|p| !p.is_empty())
    {
        text = format!("pointer path from {}", text);
    }
    (false, text)
}

fn ops<'a>(c: &'a Table, kind: &str) -> impl Iterator<Item = &'a Table> {
    c.get(kind)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_table)
}

/// What a cheat does and where, in a few words, for the build `key` (or every build), and whether every place of it
/// is found by a pattern.
fn describe(c: &Table, key: Option<&str>) -> (bool, bool, String) {
    let mut parts: Vec<String> = Vec::new();
    let mut places = 0;
    let mut fixed = 0;
    let values = c.get("values").and_then(Value::as_table);
    for p in ops(c, "patch") {
        let at = p
            .get("at")
            .and_then(Value::as_table)
            .cloned()
            .unwrap_or_default();
        let (pattern, mut text) = place(&at, key);
        places += 1;
        if !pattern {
            fixed += 1;
            text = format!("patch at {}", text);
        }
        let asm = p
            .get("asm")
            .and_then(Value::as_table)
            .and_then(|a| a.get("expect"))
            .and_then(Value::as_str);
        if let Some(a) = asm.filter(|a| a.len() <= 40) {
            text = format!("{}, expect {}", text, a);
        }
        parts.push(text);
        if let Some(enc) = p.get("encode").and_then(Value::as_table) {
            let insn = enc
                .get("insn")
                .and_then(Value::as_str)
                .unwrap_or("the instruction");
            let vid = enc
                .get("value")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim_start_matches('$');
            let spec = values
                .and_then(|v| v.get(vid))
                .and_then(Value::as_table)
                .cloned()
                .unwrap_or_default();
            parts.push(format!("{} became a value{}", insn, range_of(&spec)));
        }
    }
    for w in ops(c, "write") {
        let at = w
            .get("at")
            .and_then(Value::as_table)
            .cloned()
            .unwrap_or_default();
        let (pattern, text) = place(&at, key);
        places += 1;
        if !pattern {
            fixed += 1;
        }
        let into = if at.get("path").is_some() {
            text
        } else {
            format!("writes into {}", text)
        };
        parts.push(into);
    }
    for o in ops(c, "override") {
        let at = o
            .get("function")
            .and_then(Value::as_table)
            .cloned()
            .unwrap_or_default();
        let (pattern, text) = place(&at, key);
        places += 1;
        if !pattern {
            fixed += 1;
        }
        parts.push(format!("overrides the function at {}", text));
    }
    if ops(c, "when").next().is_some() {
        parts.push("only while a condition holds".into());
    }
    if let Some(h) = c.get("hold").and_then(Value::as_str) {
        parts.push(format!("while {} is held", h));
    }
    if let Some(p) = c.get("press").and_then(Value::as_str) {
        parts.push(format!("on a press of {}", p));
    }
    if c.get("master").and_then(Value::as_bool) == Some(true) {
        parts.insert(0, "master code".into());
    } else if c
        .get("requires")
        .and_then(Value::as_array)
        .is_some_and(|r| !r.is_empty())
    {
        parts.push("needs the master code".into());
    }
    if parts.len() > 4 {
        let more = parts.len() - 3;
        parts.truncate(3);
        parts.push(format!("{} more", more));
    }
    (places > 0, fixed == 0, first_upper(&parts.join("; ")))
}

fn cheats_of(doc: &Table) -> Vec<&Table> {
    doc.get("cheat")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_table)
        .collect()
}

/// The rows of a file that is already `.mncf`: each cheat as it stands, for every build.
fn mncf_rows(doc: &Table) -> Vec<CheatRow> {
    cheats_of(doc)
        .into_iter()
        .map(|c| {
            let (has_places, all_patterns, mut why) = describe(c, None);
            let raw = c.get("raw").and_then(Value::as_array).map_or(0, Vec::len);
            let outcome = if !has_places && raw > 0 {
                why = "Atmosphère code only, written as it was".into();
                "raw"
            } else if !has_places || all_patterns {
                "pattern"
            } else {
                "build"
            };
            CheatRow {
                id: c.get("id").and_then(Value::as_str).unwrap_or("").into(),
                name: c.get("name").and_then(Value::as_str).unwrap_or("").into(),
                build: String::new(),
                outcome: outcome.into(),
                why,
                notes: Vec::new(),
            }
        })
        .collect()
}

fn read_mncf(src: &JobSource, data: &[u8]) -> Done<JobResult> {
    let f = mncf::load(data, None).map_err(|e| {
        fail(
            "source",
            format!("{}: {} ({})", src.file.name, e.message, e.code),
        )
    })?;
    let text =
        String::from_utf8(data.to_vec()).map_err(|_| fail("source", "the file is not UTF-8"))?;
    Ok(JobResult {
        name: f.name.clone(),
        game_id: f.game_id.to_uppercase(),
        game_name: f.game_name.clone(),
        builds: f
            .builds
            .iter()
            .map(|b| BuildRow {
                key: b.key.clone(),
                build_id: b.module("main").map(str::to_uppercase),
                version: b.version.clone(),
                checked: None,
                excluded: 0,
                sources: vec![0],
            })
            .collect(),
        cheats: mncf_rows(&f.doc),
        authors: f.authors.clone(),
        warnings: f.warnings.clone(),
        notes: Vec::new(),
        text,
    })
}

/// Converts or reads one job's sources. `progress` hears (done, total) after each source and after the conversion;
/// `cancel` stops it between two steps.
pub fn run_job(job: &Job, cancel: &Cancel, progress: &dyn Fn(usize, usize)) -> Done<JobResult> {
    let total = job.sources.len() + 1;
    let mut reader = Reader::new();
    let first = job
        .sources
        .first()
        .ok_or_else(|| fail("error", "a job without sources"))?;
    if first.file.kind == Kind::Mncf {
        if job.sources.len() != 1 {
            return Err(fail("error", "a .mncf file is read on its own"));
        }
        let data = reader.read(&first.file)?;
        progress(total, total);
        return read_mncf(first, &data);
    }
    let patch = first.file.kind.is_patch();
    if job
        .sources
        .iter()
        .any(|s| s.file.kind.is_patch() != patch || s.file.kind == Kind::Mncf)
    {
        return Err(fail(
            "error",
            "Atmosphère files and patch files make separate files",
        ));
    }
    if !hex16(&job.game_id) {
        return Err(fail(
            "error",
            format!("{:?} is no title ID: 16 hexadecimal digits", job.game_id),
        ));
    }
    // (source index, module, excluded runs) for each source, read one after another
    let mut atmosphere = Vec::new();
    let mut patch_sources = Vec::new();
    let mut checked: Vec<(Option<String>, usize)> = Vec::new();
    for (i, s) in job.sources.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(fail("stopped", "Stopped"));
        }
        let data = reader.read(&s.file)?;
        let module_name = if patch {
            s.module.clone().unwrap_or_else(|| "main".into())
        } else {
            "main".into()
        };
        let module = match &s.dump {
            Some(d) => Some(load_module(d, &module_name, job.exclude)?),
            None => None,
        };
        checked.push((
            module
                .as_ref()
                .and_then(|m| m.build_id.clone())
                .map(|b| patches::trim_build_id(&b)),
            module.as_ref().map_or(0, |m| m.exclude.len()),
        ));
        let version = s.version.clone().filter(|v| !v.is_empty());
        if patch {
            patch_sources.push(PatchSource {
                data,
                module,
                file_name: Some(s.file.name.clone()),
                set_name: None,
                module_name,
                build_id: s.build_id.clone().or_else(|| s.file.build_id.clone()),
                version,
                build_key: None,
            });
        } else {
            let build_id = s
                .build_id
                .clone()
                .or_else(|| s.file.build_id.clone())
                .ok_or_else(|| {
                    fail(
                        "source",
                        format!("{}: the build it is for is not known", s.file.name),
                    )
                })?;
            atmosphere.push(Source {
                build_id: upper16(&build_id),
                text: text_of(&data),
                version,
                module,
                build_key: None,
            });
        }
        progress(i + 1, total);
    }
    if cancel.is_cancelled() {
        return Err(fail("stopped", "Stopped"));
    }
    let mut options = Options::new(&job.game_id);
    options.name = job.name.clone().filter(|n| !n.trim().is_empty());
    options.origin = job.origin.clone().filter(|o| !o.trim().is_empty());
    options.authors = job
        .author
        .as_ref()
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty())
        .map(|a| vec![a]);
    options.game_name = job.sources.iter().find_map(|s| s.file.game_name.clone());
    options.values = job.values;
    options.asm = job.asm;
    options.disasm = Some(asm_of);
    let conv = if patch {
        convert::from_patches(&patch_sources, &options)
    } else {
        convert::from_atmosphere(&atmosphere, &options)
    }
    .map_err(|e| fail("convert", e.message))?;
    // what the converter wrote must read; anything else is a bug in it
    mncf::load(conv.text.as_bytes(), None).map_err(|e| {
        fail(
            "convert",
            format!("the converted file does not read: {}", e.message),
        )
    })?;
    progress(total, total);
    Ok(result_of(job, &conv, &checked))
}

fn result_of(
    job: &Job,
    conv: &convert::Conversion,
    checked: &[(Option<String>, usize)],
) -> JobResult {
    let doc = &conv.doc;
    let builds_table = doc
        .get("builds")
        .and_then(Value::as_table)
        .cloned()
        .unwrap_or_default();
    let builds: Vec<BuildRow> = builds_table
        .iter()
        .map(|(key, b)| {
            let b = b.as_table().cloned().unwrap_or_default();
            let mods: Vec<String> = b
                .get("modules")
                .and_then(Value::as_table)
                .map(|m| {
                    m.values()
                        .filter_map(Value::as_str)
                        .map(str::to_uppercase)
                        .collect()
                })
                .unwrap_or_default();
            let sources: Vec<usize> = job
                .sources
                .iter()
                .enumerate()
                .filter(|(_, s)| {
                    s.build_id
                        .as_ref()
                        .or(s.file.build_id.as_ref())
                        .is_some_and(|id| mods.iter().any(|m| same_build(m, id)))
                })
                .map(|(i, _)| i)
                .collect();
            let check = sources
                .iter()
                .find_map(|&i| checked.get(i).filter(|c| c.0.is_some()));
            BuildRow {
                key: key.to_string(),
                build_id: b
                    .get("modules")
                    .and_then(Value::as_table)
                    .and_then(|m| m.get("main").or_else(|| m.values().next()))
                    .and_then(Value::as_str)
                    .map(str::to_uppercase),
                version: b
                    .get("version")
                    .and_then(Value::as_str)
                    .unwrap_or(key)
                    .to_string(),
                checked: check.and_then(|c| c.0.clone()),
                excluded: check.map_or(0, |c| c.1),
                sources,
            }
        })
        .collect();
    let by_id: Vec<(&str, &Table)> = cheats_of(doc)
        .into_iter()
        .filter_map(|c| Some((c.get("id")?.as_str()?, c)))
        .collect();
    let cheats = conv
        .report
        .cheats
        .iter()
        .map(|r| {
            let why = match r.outcome.as_str() {
                "pattern" | "build" => by_id
                    .iter()
                    .find(|(id, _)| *id == r.id)
                    .map(|(_, c)| describe(c, Some(r.build.as_str())).2)
                    .unwrap_or_default(),
                "raw" if r.why.is_empty() => "Kept as the Atmosphère code it was".into(),
                _ => first_upper(&r.why),
            };
            CheatRow {
                id: r.id.clone(),
                name: r.name.clone(),
                build: r.build.clone(),
                outcome: r.outcome.clone(),
                why,
                notes: r.notes.clone(),
            }
        })
        .collect();
    JobResult {
        text: conv.text.clone(),
        name: doc.get("name").and_then(Value::as_str).unwrap_or("").into(),
        game_id: job.game_id.to_uppercase(),
        game_name: doc
            .get("game")
            .and_then(Value::as_table)
            .and_then(|g| g.get("name"))
            .and_then(Value::as_str)
            .map(str::to_string),
        builds,
        cheats,
        authors: doc
            .get("authors")
            .and_then(Value::str_list)
            .unwrap_or_default(),
        warnings: conv.report.warnings.clone(),
        notes: conv.report.notes.clone(),
    }
}

// ---- save and write back

/// A file name the systems take: no folders, no characters Windows refuses, not empty.
fn clean_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let cleaned = cleaned.trim_matches(|c| c == '.' || c == ' ');
    let cut: String = cleaned.chars().take(80).collect();
    if cut.is_empty() {
        "cheats".into()
    } else {
        cut
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveRequest {
    pub text: String,
    /// Save next to this file or folder.
    pub beside: Option<PathBuf>,
    /// Or into this folder.
    pub folder: Option<PathBuf>,
    /// The file's name without `.mncf`.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub path: PathBuf,
    /// False where a file with the same text was there already.
    pub written: bool,
}

/// Saves a result under a name no other file has: `name.mncf`, else `name (2).mncf` and so on. A file that holds the
/// same text already is taken as it is; another file is never replaced.
pub fn save(req: &SaveRequest) -> Done<Saved> {
    let folder = match (&req.folder, &req.beside) {
        (Some(f), _) => f.clone(),
        (None, Some(b)) => b
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| fail("error", "the source has no folder"))?,
        (None, None) => return Err(fail("error", "nowhere to save")),
    };
    if !folder.is_dir() {
        return Err(fail(
            "error",
            format!("{} is not a folder", folder.display()),
        ));
    }
    let name = clean_name(&req.name);
    for n in 1..1000 {
        let file = if n == 1 {
            format!("{}.mncf", name)
        } else {
            format!("{} ({}).mncf", name, n)
        };
        let path = folder.join(file);
        if path.exists() {
            if std::fs::read(&path).is_ok_and(|d| d == req.text.as_bytes()) {
                return Ok(Saved {
                    path,
                    written: false,
                });
            }
            continue;
        }
        crate::editor::save(&path, &req.text).map_err(|e| fail("error", e))?;
        return Ok(Saved {
            path,
            written: true,
        });
    }
    Err(fail(
        "error",
        format!("{} has too many files named {}", folder.display(), name),
    ))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackRequest {
    pub text: String,
    pub folder: PathBuf,
    /// The dump of a build, by build key, for the cheats that find their place by pattern.
    pub dumps: Vec<(String, PathBuf)>,
    /// The Atmosphère files the cheats came from, to compare the code with.
    pub sources: Vec<JobSource>,
    /// Replace files of the same name that hold other text.
    pub replace: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackRow {
    pub build: String,
    pub name: Option<String>,
    pub path: Option<PathBuf>,
    /// Cheats written.
    pub written: usize,
    /// (cheat id, why) for each cheat left out.
    pub skipped: Vec<(String, String)>,
    /// Why the build cannot be an Atmosphère file.
    pub reason: Option<String>,
    /// Entries of the source with the same code word for word, where the source is known.
    pub same: Option<usize>,
    pub differ: Vec<String>,
    pub missing: Vec<String>,
    /// What went wrong for this build alone: its source did not read, or its file could not be written.
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Back {
    pub rows: Vec<BackRow>,
    /// Files of the same name with other text; nothing is written while there are any and `replace` is off.
    pub conflicts: Vec<String>,
}

/// Every build of a file as an Atmosphère cheat file, `<build ID>.txt`, with each cheat's own Atmosphère code where
/// it has one ("same code"), in the folder; and how the code compares with the source it came from.
pub fn back(req: &BackRequest) -> Done<Back> {
    if !req.folder.is_dir() {
        return Err(fail(
            "error",
            format!("{} is not a folder", req.folder.display()),
        ));
    }
    let f = mncf::load(req.text.as_bytes(), None).map_err(|e| fail("source", e.message))?;
    let mut modules = Vec::new();
    for (key, dump) in &req.dumps {
        modules.push((key.clone(), load_module(dump, "main", false)?));
    }
    let files = convert::to_atmosphere_all(
        &f,
        Some(modules.as_slice()),
        "raw",
        None,
        None,
        &ATMOSPHERE_LIMITS,
    )
    .map_err(|e| fail("convert", e.message))?;
    let conflicts: Vec<String> = files
        .iter()
        .filter_map(|b| {
            let (name, text) = (b.name.as_ref()?, b.text.as_ref()?);
            let path = req.folder.join(name);
            (path.exists() && std::fs::read(&path).map_or(true, |d| d != text.as_bytes()))
                .then(|| name.clone())
        })
        .collect();
    if !conflicts.is_empty() && !req.replace {
        return Ok(Back {
            rows: Vec::new(),
            conflicts,
        });
    }
    // The sources' code first: the folder may hold a source this writes over. A source that does not read leaves its
    // row without the comparison, and says why.
    let mut reader = Reader::new();
    let mut rows = Vec::new();
    for b in &files {
        let mut row = BackRow {
            build: b.build.clone(),
            name: b.name.clone(),
            path: None,
            written: 0,
            skipped: Vec::new(),
            reason: b.reason.clone(),
            same: None,
            differ: Vec::new(),
            missing: Vec::new(),
            error: None,
        };
        if let (Some(name), Some(text), Some(report)) = (&b.name, &b.text, &b.report) {
            row.written = report.written.len();
            row.skipped = report.skipped.clone();
            let id = name.trim_end_matches(".txt");
            let source = req.sources.iter().find(|s| {
                s.file.kind == Kind::Atmosphere
                    && s.build_id
                        .as_ref()
                        .or(s.file.build_id.as_ref())
                        .is_some_and(|b| same_build(b, id))
            });
            if let Some(s) = source {
                match reader.read(&s.file) {
                    Ok(d) => {
                        let (same, differ, missing) = convert::compare(&text_of(&d), text, false);
                        row.same = Some(same.len());
                        row.differ = differ;
                        row.missing = missing;
                    }
                    Err(e) => {
                        row.error = Some(format!("not compared with its source: {}", e.message))
                    }
                }
            }
        }
        rows.push(row);
    }
    // Then each file on its own, through a file beside it: one that cannot be written says so in its row.
    for (row, b) in rows.iter_mut().zip(&files) {
        if let (Some(name), Some(text)) = (&b.name, &b.text) {
            let path = req.folder.join(name);
            match crate::editor::save(&path, text) {
                Ok(()) => row.path = Some(path),
                Err(e) => {
                    row.written = 0;
                    row.error = Some(format!("not written: {}", e));
                }
            }
        }
    }
    Ok(Back {
        rows,
        conflicts: Vec::new(),
    })
}

// ---- the commands

/// The folders looked into, when, and the dumps found in them.
type FoundDumps = (Vec<PathBuf>, Instant, Vec<DumpInfo>);

/// What the import keeps between calls: the dumps found last, and the stop flag of the job that runs.
#[derive(Default)]
pub struct ConvertState {
    dumps: Mutex<Option<FoundDumps>>,
    running: Mutex<Option<Arc<Cancel>>>,
}

type Convert<'a> = State<'a, Arc<ConvertState>>;

/// How far a job is.
#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub job: u32,
    pub done: usize,
    pub total: usize,
}

async fn off_thread<T: Send + 'static, E: Send + 'static>(
    f: impl FnOnce() -> Result<T, E> + Send + 'static,
    gone: impl FnOnce(String) -> E,
) -> Result<T, E> {
    match tauri::async_runtime::spawn_blocking(f).await {
        Ok(r) => r,
        Err(e) => Err(gone(e.to_string())),
    }
}

/// What dropped or picked paths hold.
#[tauri::command]
pub async fn convert_inspect(paths: Vec<PathBuf>) -> Result<Vec<Found>, String> {
    off_thread(move || Ok(inspect(&paths)), |e| e).await
}

/// The dumps under the dump folders, looked into again at most every 30 seconds.
#[tauri::command]
pub async fn convert_dumps(
    state: Convert<'_>,
    folders: Vec<PathBuf>,
    fresh: bool,
) -> Result<Vec<DumpInfo>, String> {
    let st = state.inner().clone();
    off_thread(
        move || {
            let mut cache = st.dumps.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((f, at, d)) = cache.as_ref() {
                if !fresh && *f == folders && at.elapsed() < DUMPS_FRESH {
                    return Ok(d.clone());
                }
            }
            let found = find_dumps(&folders);
            *cache = Some((folders, Instant::now(), found.clone()));
            Ok(found)
        },
        |e| e,
    )
    .await
}

/// Converts one job; `convert-progress` events tell how far it is.
#[tauri::command]
pub async fn convert_run(
    app: AppHandle,
    state: Convert<'_>,
    job: Job,
) -> Result<JobResult, Failure> {
    let cancel = Arc::new(Cancel::new());
    *state.running.lock().unwrap_or_else(|e| e.into_inner()) = Some(cancel.clone());
    let id = job.id;
    let out = off_thread(
        move || {
            run_job(&job, &cancel, &|done, total| {
                let _ = app.emit(
                    "convert-progress",
                    Progress {
                        job: id,
                        done,
                        total,
                    },
                );
            })
        },
        |e| fail("error", e),
    )
    .await;
    *state.running.lock().unwrap_or_else(|e| e.into_inner()) = None;
    out
}

/// Stops the job that runs at its next step. False when none runs.
#[tauri::command]
pub fn convert_stop(state: Convert<'_>) -> bool {
    match state
        .running
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        Some(c) => {
            c.cancel();
            true
        }
        None => false,
    }
}

#[tauri::command]
pub async fn convert_save(request: SaveRequest) -> Result<Saved, Failure> {
    off_thread(move || save(&request), |e| fail("error", e)).await
}

#[tauri::command]
pub async fn convert_back(request: BackRequest) -> Result<Back, Failure> {
    off_thread(move || back(&request), |e| fail("error", e)).await
}

#[cfg(test)]
#[path = "convert_tests.rs"]
mod tests;
