//! The Port screen's commands. A cheat file, on its own or in a pack, is moved to a new game version by
//! `mistel-core`'s port, off the window's thread, with progress events and a stop. What became of each cheat comes
//! back with the code at its old and its new place, listed by the editor's disassembler. The new file is written
//! through the format writer with the cheats the player left out as they were, never into a pack, and checked after
//! it is written. A port writes nothing until the player says so, so a stopped port leaves no file behind.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use mistel_core::check::runtime;
use mistel_core::error::io_error;
use mistel_core::port::{self as core_port, Place, OPS};
use mistel_core::{Cancel, Error, Result};
use mncf::module::{module_from_bytes, CodeModule};
use mncf::scalar::{hex_bytes, integer, parse_bytes, parse_pattern};
use mncf::value::repr_eq;
use mncf::{Choices, MncfFile, Table, Value};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

/// The largest main module file a port reads; a port holds two. The largest real main on hand when this was set is a
/// 10 MiB file that unpacks to 19.4 MiB (a racing game's update), so a game's main is far below both limits.
pub const MAX_MAIN: u64 = 256 << 20;
/// The most an NSO main may unpack to, read from its header before anything is unpacked: every segment, its zeroed
/// memory, and the image they make.
pub const MAX_UNPACKED: u64 = 512 << 20;

/// A cheat file on its own, or one file in a pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub path: PathBuf,
    #[serde(default)]
    pub in_pack: Option<String>,
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

impl Source {
    /// The name a person reads: the file's name, or the pack's and the file's.
    fn name(&self) -> String {
        match &self.in_pack {
            Some(inner) => format!("{} in {}", inner, file_name(&self.path)),
            None => file_name(&self.path),
        }
    }
}

/// Reads at most `limit` bytes of a file: larger files are refused before they are read.
fn limited(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let f = std::fs::File::open(path).map_err(|e| io_error(path, &e))?;
    let meta = f.metadata().map_err(|e| io_error(path, &e))?;
    if !meta.is_file() {
        return Err(Error::Value(format!("{} is not a file", path.display())));
    }
    if meta.len() > limit {
        return Err(Error::Value(format!(
            "{} is larger than {} bytes",
            path.display(),
            limit
        )));
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    // a file that grew since it was looked at is still read no further than the limit
    f.take(limit + 1)
        .read_to_end(&mut data)
        .map_err(|e| io_error(path, &e))?;
    if data.len() as u64 > limit {
        return Err(Error::Value(format!(
            "{} is larger than {} bytes",
            path.display(),
            limit
        )));
    }
    Ok(data)
}

/// The bytes of the cheat file: the file, or the file out of its pack, which must have its manifest's hash.
pub fn read_source(src: &Source) -> Result<Vec<u8>> {
    let Some(inner) = &src.in_pack else {
        return limited(&src.path, mncf::MAX_FILE as u64);
    };
    let data = limited(&src.path, mncf::pack::MAX_TOTAL as u64)?;
    let pack = mncf::pack::read_pack(&data, None)?;
    let f = pack
        .files
        .iter()
        .find(|f| &f.path == inner)
        .ok_or_else(|| Error::Value(format!("{} has no file {}", file_name(&src.path), inner)))?;
    match (&f.data, f.status.as_str()) {
        (Some(d), "ok") => Ok(d.clone()),
        (_, "hash") => Err(Error::Value(format!(
            "{}: its bytes are not the ones the pack's manifest names",
            src.name()
        ))),
        _ => Err(Error::Value(format!(
            "{}: the pack does not hold it",
            src.name()
        ))),
    }
}

/// One build of a file, as the setup shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildFacts {
    pub key: String,
    pub version: String,
    /// The main module's build ID, upper case, where the build names one.
    pub main: Option<String>,
}

/// What the setup needs to know of a cheat file picked outside the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileFacts {
    /// The file's own name on disk (or in its pack).
    pub file: String,
    /// The name inside the file.
    pub name: String,
    pub game_id: String,
    pub game_name: Option<String>,
    pub builds: Vec<BuildFacts>,
    pub cheats: usize,
    /// verified, unsigned, unknown-key, invalid or revoked.
    pub signature: String,
}

fn builds_of(f: &MncfFile) -> Vec<BuildFacts> {
    f.builds
        .iter()
        .map(|b| BuildFacts {
            key: b.key.clone(),
            version: b.version.clone(),
            main: b.module("main").map(str::to_uppercase),
        })
        .collect()
}

pub fn file_facts(src: &Source) -> Result<FileFacts> {
    let f = mncf::load(&read_source(src)?, None)?;
    Ok(FileFacts {
        file: src
            .in_pack
            .as_deref()
            .map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p).to_string())
            .unwrap_or_else(|| file_name(&src.path)),
        name: f.name.clone(),
        game_id: f.game_id.to_uppercase(),
        game_name: f.game_name.clone(),
        builds: builds_of(&f),
        cheats: f.cheats.len(),
        signature: f.signature.result.clone(),
    })
}

/// The main module a path names: the file itself, or `main` in the folder or in its `exefs` folder.
pub fn main_path(p: &Path) -> PathBuf {
    if p.is_dir() {
        for c in [p.join("main"), p.join("exefs").join("main")] {
            if c.is_file() {
                return c;
            }
        }
        return p.join("main");
    }
    p.to_path_buf()
}

/// A main module as the setup shows it, from its header alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MainFacts {
    pub path: PathBuf,
    /// The build ID in the NSO header (16 hexadecimal digits), or None for a file that is no NSO.
    pub build_id: Option<String>,
    pub size: u64,
}

pub fn main_facts(p: &Path) -> Result<MainFacts> {
    let path = main_path(p);
    let mut f = std::fs::File::open(&path).map_err(|e| io_error(&path, &e))?;
    let meta = f.metadata().map_err(|e| io_error(&path, &e))?;
    if !meta.is_file() {
        return Err(Error::Value(format!("{} is not a file", path.display())));
    }
    let mut head = Vec::with_capacity(0x60);
    (&mut f)
        .take(0x60)
        .read_to_end(&mut head)
        .map_err(|e| io_error(&path, &e))?;
    let build_id = (head.len() == 0x60 && head.starts_with(b"NSO0"))
        .then(|| {
            head[0x40..0x48]
                .iter()
                .map(|b| format!("{:02X}", b))
                .collect::<String>()
        })
        .filter(|id| id != "0000000000000000");
    Ok(MainFacts {
        path,
        build_id,
        size: meta.len(),
    })
}

/// The size an NSO's header says its image unpacks to: the end of its data segment and the zeroed memory after it.
fn unpacked_size(data: &[u8]) -> Option<u64> {
    if data.len() < 0x40 || !data.starts_with(b"NSO0") {
        return None;
    }
    let u32_at =
        |at: usize| u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]) as u64;
    // code, read-only data and data: (place in memory, size); then the zeroed memory after the data
    let segments = [
        (u32_at(0x14), u32_at(0x18)),
        (u32_at(0x24), u32_at(0x28)),
        (u32_at(0x34), u32_at(0x38)),
    ];
    let bss = u32_at(0x3C);
    // each segment is unpacked on its own before the image is made: both have to fit
    let unpacked: u64 = segments.iter().map(|s| s.1).sum::<u64>() + bss;
    let image = segments.iter().map(|s| s.0 + s.1).max().unwrap_or(0) + bss;
    Some(unpacked.max(image))
}

/// Reads and unpacks a main module of at most `limit` bytes that unpacks to at most `unpacked` bytes.
pub fn read_main_within(p: &Path, limit: u64, unpacked: u64) -> Result<CodeModule> {
    let path = main_path(p);
    let data = limited(&path, limit)?;
    if let Some(size) = unpacked_size(&data).filter(|&s| s > unpacked) {
        return Err(Error::Module(format!(
            "{}: unpacks to {} bytes, more than a main module of a game",
            path.display(),
            size
        )));
    }
    module_from_bytes(&data).map_err(|e| Error::Module(format!("{}: {}", path.display(), e.0)))
}

pub fn read_main(p: &Path) -> Result<CodeModule> {
    read_main_within(p, MAX_MAIN, MAX_UNPACKED)
}

/// What the window asks a port to do.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRequest {
    /// The window's name for this run (its tab): one run of a name at a time.
    pub run: String,
    pub source: Source,
    /// The main module of the build the file has, or its dump folder.
    pub old: PathBuf,
    /// The main module of the new build, or its dump folder.
    pub new: PathBuf,
    /// The file's build key of the old main, where the player picked it.
    #[serde(default)]
    pub from: Option<String>,
    /// The version players see for the new build, such as 1.1.0; it names the new build in the file.
    #[serde(default)]
    pub version: Option<String>,
    /// The window's count of runs of this name, sent back with each progress event.
    #[serde(default)]
    pub attempt: u64,
}

/// One side of the port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    pub key: String,
    pub version: String,
    pub build_id: String,
}

/// One line of a listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    /// Offset in the module, six hexadecimal digits at least.
    pub addr: String,
    pub text: String,
    pub bytes: String,
    /// The instruction at the place, or the one that gives the address of a place in data.
    pub mark: bool,
}

/// How a place was found, with offsets as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HowView {
    pub by: String,
    pub alike: Option<i64>,
    pub function: bool,
    /// (old, new) offset of the code that found the place.
    pub via: Option<(String, String)>,
    pub agree: Option<(usize, usize)>,
    pub into: Option<String>,
}

/// One place of a cheat: what became of it and the code at it in both builds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceView {
    pub op: String,
    pub outcome: String,
    /// Offsets in main, as text; for a pattern, where it finds its place.
    pub old: Option<String>,
    pub new: Option<String>,
    pub path: bool,
    pub inside: bool,
    pub how: HowView,
    /// code, rodata or data: the section of main the old place lies in.
    pub section: Option<String>,
    pub expect: Option<String>,
    pub old_bytes: Option<String>,
    pub new_bytes: Option<String>,
    /// place (the code at the place) or uses (the code that uses a place in data), or empty without a listing.
    pub listed: String,
    pub old_listing: Vec<Line>,
    pub new_listing: Vec<Line>,
}

/// One cheat after the port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheatView {
    pub index: usize,
    pub id: String,
    pub name: String,
    pub group: Option<String>,
    /// The port's outcome: fits, ported, raw, or the first problem of its places.
    pub outcome: String,
    /// The outcome in words.
    pub words: String,
    /// fits or ported: its places are found in the new build.
    pub good: bool,
    /// The port changed the cheat's table (new offsets): leaving it out keeps it as it was.
    pub changes: bool,
    /// A runtime of the new build runs it from the file as it was.
    pub fit_before: bool,
    /// A runtime of the new build runs it from the ported file.
    pub fit_after: bool,
    /// The reason code it stays off with in the new build after the port, else empty.
    pub reason: String,
    pub raw: bool,
    pub places: Vec<PlaceView>,
}

/// What a port found, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortView {
    pub file: String,
    pub name: String,
    pub game_id: String,
    pub game_name: Option<String>,
    pub old: Side,
    pub new: Side,
    /// The new build is not in the file yet: the port adds it.
    pub added: bool,
    /// The file is signed: the new text needs a new signature.
    pub signed: bool,
    pub cheats: Vec<CheatView>,
    /// Cheats a runtime of the new build runs before and after the port.
    pub before: usize,
    pub fit: usize,
    pub total: usize,
}

/// A finished port, kept for writing: the file (at most `MAX_FILE` bytes twice) and where the new main is. The main
/// itself is read again for the check before writing, so a tab left open holds no module.
pub struct Finished {
    pub source: Source,
    /// The cheat file as the port read it.
    pub data: Vec<u8>,
    /// The file with every cheat ported.
    pub text: String,
    /// The new main module file and its build ID.
    pub new_main: PathBuf,
    pub new_id: String,
    pub new_key: String,
    pub version: String,
}

/// Without the texts: they are up to megabytes long.
impl std::fmt::Debug for Finished {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Finished")
            .field("source", &self.source)
            .field("new_main", &self.new_main)
            .field("new_key", &self.new_key)
            .finish_non_exhaustive()
    }
}

fn hex(n: i128) -> String {
    if n < 0 {
        format!("-0x{:X}", -n)
    } else {
        format!("0x{:X}", n)
    }
}

/// The bytes of an image at [at, at + n), as far as it has them.
fn bytes_at(image: &[u8], at: i128, n: i128) -> &[u8] {
    let len = image.len() as i128;
    let (a, b) = (at.clamp(0, len), (at + n).clamp(0, len));
    &image[a as usize..b.max(a) as usize]
}

/// The most bytes of a place a view lists and shows: a patch of a megabyte stays a short listing.
const LISTED: i128 = 64;

/// Bytes as text, with "..." where the place has more than `LISTED`.
fn bytes_text(b: &[u8], length: i128) -> String {
    let text = hex_bytes(b);
    if length > LISTED {
        format!("{text} ...")
    } else {
        text
    }
}

/// Lines of the code at [lo, hi), aligned to instructions, with the instructions in [mark_lo, mark_hi) marked.
fn listing(image: &[u8], lo: i128, hi: i128, mark_lo: i128, mark_hi: i128) -> Vec<Line> {
    let lo = lo.max(0) & !3;
    let hi = hi.min(image.len() as i128);
    if lo >= hi {
        return Vec::new();
    }
    let code = &image[lo as usize..hi as usize];
    crate::editor::disasm(code, lo as usize)
        .into_iter()
        .zip(code.chunks(4))
        .enumerate()
        .map(|(i, (text, w))| {
            let at = lo + 4 * i as i128;
            // an ADRP shows the page it gives, as code moves between builds that is what changes
            let word = u32::from_le_bytes(w.try_into().unwrap_or([0; 4]));
            let text = match mncf::arm64::pc_relative_target(word, at) {
                Some(page) if w.len() == 4 && mncf::arm64::is_adrp(word) => {
                    format!("{}, 0x{:X}", text.split(',').next().unwrap_or("adrp"), page)
                }
                _ => text,
            };
            Line {
                addr: format!("{:06X}", at),
                text,
                bytes: hex_bytes(w),
                mark: at + 4 > mark_lo && at < mark_hi,
            }
        })
        .collect()
}

/// The lines of the code that uses a place in data, from its ADRP to the instruction that gives the address (marked),
/// and the instruction after it; a long run keeps its first two and its last four lines.
fn uses_listing(image: &[u8], at: i128, length: i128) -> Vec<Line> {
    let mut lines = listing(image, at, at + length + 4, at + length - 4, at + length);
    if lines.len() > 8 {
        let tail = lines.split_off(lines.len() - 4);
        lines.truncate(2);
        lines.push(Line {
            addr: String::new(),
            text: "...".into(),
            bytes: String::new(),
            mark: false,
        });
        lines.extend(tail);
    }
    lines
}

/// One location of a cheat with what its operation says about the bytes there, in the order the port reports places.
struct Loc {
    table: Table,
    expect: Option<Vec<u8>>,
    bytes: Option<Vec<u8>>,
}

fn bytes_of(op: &Table, key: &str) -> Option<Vec<u8>> {
    op.get(key)
        .filter(|v| matches!(v, Value::Str(_)))
        .and_then(parse_bytes)
}

fn locations(cheat: &Table) -> Vec<Option<Loc>> {
    let mut out = Vec::new();
    for (kind, key) in OPS {
        let Some(Value::Array(ops)) = cheat.get(kind) else {
            continue;
        };
        for op in ops {
            let Value::Table(op) = op else { continue };
            let expect = bytes_of(op, "expect");
            let bytes = bytes_of(op, "bytes");
            out.push(match op.get(key) {
                Some(Value::Table(t)) => Some(Loc {
                    table: t.clone(),
                    expect: expect.clone(),
                    bytes: bytes.clone(),
                }),
                _ => None,
            });
            // as the port does: a place for every `at` of a value, also one that is no table
            if kind == "when" {
                if let Some(Value::Table(v)) = op.get("value") {
                    if v.contains_key("at") {
                        out.push(match v.get("at") {
                            Some(Value::Table(t)) => Some(Loc {
                                table: t.clone(),
                                expect: None,
                                bytes: None,
                            }),
                            _ => None,
                        });
                    }
                }
            }
        }
    }
    out
}

/// Where a pattern finds its place in a main, where it finds exactly one.
fn pattern_place(m: &CodeModule, loc: &Table) -> Option<i128> {
    let items = loc.get("find").and_then(parse_pattern)?;
    if items.is_empty() {
        return None;
    }
    let section = loc.get("section").and_then(Value::as_str);
    let hits = core_port::find(m, &items, section, 2);
    let shift = loc.get("offset").and_then(integer).unwrap_or(0);
    (hits.len() == 1).then(|| hits[0] as i128 + shift)
}

fn place_view(p: &Place, loc: Option<&Loc>, old: &CodeModule, new: &CodeModule) -> PlaceView {
    let found = |m: &CodeModule, at: Option<i128>| {
        at.or_else(|| {
            loc.filter(|l| l.table.contains_key("find"))
                .and_then(|l| pattern_place(m, &l.table))
        })
    };
    let (o, n) = (found(old, p.old), found(new, p.new));
    let size = loc
        .and_then(|l| l.expect.as_ref().or(l.bytes.as_ref()))
        .map_or(4, |b| b.len() as i128);
    let length = if loc.is_some_and(|l| l.table.contains_key("path")) {
        8
    } else {
        size
    };
    let section = o
        .and_then(|o| usize::try_from(o).ok())
        .and_then(|o| old.section_of(o))
        .map(str::to_string);
    let mut v = PlaceView {
        op: p.op.clone(),
        outcome: p.outcome.clone(),
        old: o.map(hex),
        new: n.map(hex),
        path: p.path,
        inside: p.inside,
        how: HowView {
            by: p.how.by.clone(),
            alike: p.how.alike.map(|a| a as i64),
            function: p.how.function,
            via: p.how.via.map(|(a, b, _)| (hex(a), hex(b))),
            agree: p.how.agree,
            into: p.how.into.map(hex),
        },
        section: section.clone(),
        expect: loc.and_then(|l| l.expect.as_deref()).map(hex_bytes),
        old_bytes: o
            .map(|o| bytes_at(&old.image, o, length.min(LISTED)))
            .filter(|b| !b.is_empty())
            .map(|b| bytes_text(b, length)),
        new_bytes: n
            .map(|n| bytes_at(&new.image, n, length.min(LISTED)))
            .filter(|b| !b.is_empty())
            .map(|b| bytes_text(b, length)),
        listed: String::new(),
        old_listing: vec![],
        new_listing: vec![],
    };
    if let Some((vo, vn, len)) = p.how.via.filter(|_| section.as_deref() == Some("data")) {
        v.listed = "uses".into();
        v.old_listing = uses_listing(&old.image, vo, len);
        v.new_listing = uses_listing(&new.image, vn, len);
    } else if matches!(section.as_deref(), Some("code" | "rodata")) {
        // two instructions before the place and two after it, in both builds
        let list = |m: &CodeModule, at: i128| {
            let shown = length.min(LISTED);
            listing(&m.image, at - 8, at + shown + 8, at, at + shown)
        };
        v.listed = "place".into();
        v.old_listing = o.map_or(vec![], |o| list(old, o));
        v.new_listing = n.map_or(vec![], |n| list(new, n));
    }
    v
}

/// The `cheat` tables of a document, in file order.
fn cheat_tables(doc: &Table) -> Vec<&Table> {
    match doc.get("cheat") {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_table).collect(),
        _ => Vec::new(),
    }
}

fn check_cancel(cancel: &Cancel) -> Result<()> {
    if cancel.is_cancelled() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

/// Hears how far a run is: (stage, done, total). Stages: read (the two mains), places (the cheats), check.
pub type Stages<'a> = dyn Fn(&'static str, usize, usize) + Send + Sync + 'a;

/// Runs the port. Nothing is written: the result waits for the player's decisions.
pub fn run(
    req: &RunRequest,
    progress: &Stages<'_>,
    cancel: &Cancel,
) -> Result<(PortView, Finished)> {
    let (old_path, new_path) = (main_path(&req.old), main_path(&req.new));
    if old_path == new_path {
        return Err(Error::Value(
            "The old and the new main are the same file: pick the dump of the new version".into(),
        ));
    }
    let data = read_source(&req.source)?;
    let f = mncf::load(&data, None)?;
    progress("read", 0, 2);
    let old = read_main(&old_path)?;
    check_cancel(cancel)?;
    progress("read", 1, 2);
    let new = Arc::new(read_main(&new_path)?);
    check_cancel(cancel)?;
    progress("read", 2, 2);

    let Some(new_id) = new.short_id() else {
        return Err(Error::Port(format!(
            "{} has no build ID: pick the main module of a dump (an NSO file)",
            new_path.display()
        )));
    };
    let old_id = old.short_id();
    if old_id.as_deref() == Some(new_id.as_str()) {
        return Err(Error::Value(format!(
            "Both mains are build {}: pick the dump of the new version",
            new_id
        )));
    }
    let matches =
        |main: Option<&str>, id: &str| main.is_some_and(|m| f.platform.module_id_matches(m, id));
    let old_key = match req.from.as_deref().filter(|k| !k.is_empty()) {
        Some(k) => {
            let b = f
                .build(k)
                .ok_or_else(|| Error::Value(format!("The file has no build {}", k)))?;
            if let (Some(main), Some(id)) = (b.module("main"), old_id.as_deref()) {
                if !f.platform.module_id_matches(main, id) {
                    return Err(Error::Value(format!(
                        "The old main is build {}, but {} in the file is build {}: pick the dump of {}",
                        id,
                        b.version,
                        main.to_uppercase(),
                        b.version
                    )));
                }
            }
            k.to_string()
        }
        None => old_id
            .as_deref()
            .and_then(|id| core_port::build_key(&f, id))
            .ok_or_else(|| {
                Error::Value(format!(
                    "The file has no build for the old main (build {}): pick the dump of a version the file has",
                    old_id.as_deref().unwrap_or("unknown")
                ))
            })?,
    };
    let version = req.version.clone().filter(|v| !v.trim().is_empty());
    let existing = f.builds.iter().find(|b| matches(b.module("main"), &new_id));
    if existing.is_none() {
        if let Some(v) = &version {
            if f.build(v).is_some() {
                return Err(Error::Value(format!(
                    "The file has a build {} for another main already: give the new version another name",
                    v
                )));
            }
        }
    }

    let options = core_port::Options {
        old_key: Some(old_key),
        new_key: None,
        version: version.clone(),
    };
    let places = |done: usize, total: usize| progress("places", done, total);
    let p = core_port::port(&data, &old, &new, &options, Some(&places), Some(cancel))?;
    check_cancel(cancel)?;
    progress("check", 0, 1);
    let ev = mncf::evaluate(
        &f,
        &runtime(&f, &[("main".into(), &new)]),
        &Choices::default(),
    );
    let ported = mncf::load(p.text.as_bytes(), None)?;
    let (tables_old, tables_new) = (cheat_tables(&f.doc), cheat_tables(&ported.doc));
    let cheats: Vec<CheatView> = p
        .cheats
        .iter()
        .enumerate()
        .map(|(i, c)| {
            // listing the places reads both mains again: a stop ends it here too
            check_cancel(cancel)?;
            let locs = tables_old.get(i).map(|t| locations(t)).unwrap_or_default();
            let changes = match (tables_old.get(i), tables_new.get(i)) {
                (Some(a), Some(b)) => {
                    !repr_eq(&Value::Table((*a).clone()), &Value::Table((*b).clone()))
                }
                _ => false,
            };
            Ok(CheatView {
                index: i,
                id: c.id.clone(),
                name: c.name.clone(),
                group: f.cheats.get(i).and_then(|x| x.group.clone()),
                outcome: c.outcome.clone(),
                words: core_port::words(&c.outcome).to_string(),
                good: matches!(c.outcome.as_str(), "fits" | "ported"),
                changes,
                fit_before: ev.cheats.get(i).is_some_and(|r| r.state != "refused"),
                fit_after: c.fit,
                reason: c.reason.clone(),
                raw: c.raw,
                places: c
                    .places
                    .iter()
                    .enumerate()
                    .map(|(k, pl)| {
                        // a cheat that breaks the spec has one place of its own, no operation's
                        let loc = locs
                            .get(k)
                            .and_then(Option::as_ref)
                            .filter(|_| pl.op != "cheat");
                        place_view(pl, loc, &old, &new)
                    })
                    .collect(),
            })
        })
        .collect::<Result<_>>()?;
    progress("check", 1, 1);
    let side = |file: &MncfFile, key: &str, id: String| Side {
        key: key.to_string(),
        version: file
            .build(key)
            .map_or(key.to_string(), |b| b.version.clone()),
        build_id: id,
    };
    let view = PortView {
        file: req
            .source
            .in_pack
            .as_deref()
            .map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p).to_string())
            .unwrap_or_else(|| file_name(&req.source.path)),
        name: f.name.clone(),
        game_id: f.game_id.to_uppercase(),
        game_name: f.game_name.clone(),
        old: side(
            &f,
            &p.old_key,
            f.build(&p.old_key)
                .and_then(|b| b.module("main"))
                .map(str::to_uppercase)
                .or(old_id)
                .unwrap_or_default(),
        ),
        new: side(&ported, &p.new_key, new_id),
        added: existing.is_none(),
        signed: f.signature.result != "unsigned",
        before: cheats.iter().filter(|c| c.fit_before).count(),
        fit: p.fit,
        total: p.total,
        cheats,
    };
    let finished = Finished {
        source: req.source.clone(),
        data,
        text: p.text,
        new_main: new_path,
        new_id: view.new.build_id.clone(),
        version: view.new.version.clone(),
        new_key: p.new_key,
    };
    Ok((view, finished))
}

/// The new file with the cheats `take` names ported and the others as they were. The new build is in it either way.
pub fn merged(fin: &Finished, take: &[bool]) -> Result<String> {
    let orig = mncf::load(&fin.data, None)?.doc;
    let mut doc = mncf::load(fin.text.as_bytes(), None)?.doc;
    let before: Vec<Value> = match orig.get("cheat") {
        Some(Value::Array(a)) => a.clone(),
        _ => Vec::new(),
    };
    let after = match doc.get_mut("cheat") {
        Some(Value::Array(a)) => a,
        _ if take.is_empty() => return Ok(mncf::write::dumps(&doc)),
        _ => return Err(Error::Port("the ported file has no cheats".into())),
    };
    if before.len() != after.len() || after.len() != take.len() {
        return Err(Error::Value(format!(
            "{} decisions for {} cheats",
            take.len(),
            after.len()
        )));
    }
    for (i, t) in take.iter().enumerate() {
        if !t {
            after[i] = before[i].clone();
        }
    }
    Ok(mncf::write::dumps(&doc))
}

/// Where the window offers to write a port's result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    /// The file itself for a file on its own; for a file in a pack, its name beside the pack.
    pub path: PathBuf,
    pub exists: bool,
    pub in_pack: bool,
}

/// Whether a path names a pack: Mistel never writes into one.
fn is_pack(p: &Path) -> bool {
    p.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("mncp"))
}

pub fn target(fin: &Finished) -> Result<Target> {
    let path = match &fin.source.in_pack {
        None => fin.source.path.clone(),
        Some(inner) => {
            let name = inner.rsplit(['/', '\\']).next().unwrap_or_default();
            if name.is_empty() || name.contains(':') || name == "." || name == ".." {
                return Err(Error::Value(format!(
                    "{:?} is not a file name Mistel writes",
                    inner
                )));
            }
            fin.source.path.parent().unwrap_or(Path::new("")).join(name)
        }
    };
    Ok(Target {
        exists: path.exists(),
        in_pack: fin.source.in_pack.is_some(),
        path,
    })
}

/// What the window asks to write.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteRequest {
    pub run: String,
    /// For each cheat in file order: take its new places (true) or keep it as it was (false).
    pub take: Vec<bool>,
    pub to: PathBuf,
    /// The player said to replace the file there.
    #[serde(default)]
    pub replace: bool,
}

/// What a write did, checked after writing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Written {
    pub path: PathBuf,
    pub build: String,
    pub version: String,
    pub taken: usize,
    /// Cheats a runtime of the new build runs from the written file.
    pub fit: usize,
    pub total: usize,
}

/// Writes `data` to `dest` through a file beside it, so that a failed write never leaves half a file under the real
/// name. The staged file has a name of its own and is gone when the write or the rename fails.
fn write_staged(dest: &Path, data: &[u8], replace: bool) -> Result<()> {
    static N: AtomicUsize = AtomicUsize::new(0);
    let name = dest.file_name().unwrap_or_default().to_string_lossy();
    let part = dest.with_file_name(format!(
        ".{name}.{}-{}.porting",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let staged = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)
        .and_then(|mut f| {
            f.write_all(data)?;
            f.sync_all()
        })
        .map_err(|e| io_error(&part, &e))
        .and_then(|()| {
            if !replace && dest.exists() {
                return Err(Error::Value(format!("{} is there already", dest.display())));
            }
            std::fs::rename(&part, dest).map_err(|e| io_error(dest, &e))
        });
    if staged.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    staged
}

/// Whether bytes start like a ZIP file, which a pack is whatever its name.
fn is_zip(head: &[u8]) -> bool {
    matches!(
        head,
        [b'P', b'K', 3, 4, ..] | [b'P', b'K', 5, 6, ..] | [b'P', b'K', 7, 8, ..]
    )
}

/// Refuses a target Mistel must not write: a pack by its name or by its bytes, the pack the file came from, a
/// folder, and names that Windows reads as another file (a trailing dot or space, a stream after `:`, `\\?\` paths)
/// or that climb out of their folder.
fn check_target(fin: &Finished, to: &Path) -> Result<()> {
    let refuse = |why: &str| Err(Error::Value(format!("{}: {}", to.display(), why)));
    if to.components().any(|c| c == Component::ParentDir) {
        return refuse("a path with `..` is not a place Mistel writes to");
    }
    // Windows reads these names as other files; on Linux they are plain names (a GVFS share, "Lumen: Drift.mncf")
    if cfg!(windows) {
        if let Err(why) = windows_names(to) {
            return refuse(why);
        }
    }
    let name = to
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if name.is_empty() {
        return refuse("this names no file");
    }
    if is_pack(to) {
        return refuse("Mistel never writes into a pack: save the ported file beside it");
    }
    if to.is_dir() {
        return refuse("this is a folder");
    }
    if fin.source.in_pack.is_some() {
        let same = |a: &Path, b: &Path| matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y);
        if same(to, &fin.source.path) {
            return refuse("this is the pack the file is in: Mistel never writes into a pack");
        }
    }
    if let Ok(mut f) = std::fs::File::open(to) {
        let mut head = [0u8; 4];
        let n = f.read(&mut head).map_err(|e| io_error(to, &e))?;
        if is_zip(&head[..n]) {
            return refuse("this is a pack (a ZIP file): Mistel never writes into a pack");
        }
    }
    Ok(())
}

/// The names Windows reads as another file than they say: a device path, a stream after `:` (past the drive), and a
/// name ending in a dot or a space, which Windows drops. Checked on Windows only.
fn windows_names(to: &Path) -> std::result::Result<(), &'static str> {
    let text = to.to_string_lossy();
    if [r"\\?\", r"\\.\", "//?/", "//./"]
        .iter()
        .any(|d| text.starts_with(d))
    {
        return Err("a device path is not a place Mistel writes to");
    }
    let mut parts = to.components().peekable();
    while matches!(
        parts.peek(),
        Some(Component::Prefix(_) | Component::RootDir)
    ) {
        parts.next();
    }
    for part in parts {
        let Component::Normal(n) = part else { continue };
        let n = n.to_string_lossy();
        if n.contains(':') {
            return Err("a name with a `:` is a stream of another file on Windows");
        }
        if n.ends_with(['.', ' ']) {
            return Err("a name that ends in a dot or a space is another file on Windows");
        }
    }
    Ok(())
}

/// The text a write puts down, checked before anything is written: within the size a reader takes, a cheat file
/// that reads, with the new build for the new main.
pub fn ready(fin: &Finished, text: &str) -> Result<MncfFile> {
    if text.len() > mncf::MAX_FILE {
        return Err(Error::Value(format!(
            "the ported file would have {} bytes, more than a cheat file may ({})",
            text.len(),
            mncf::MAX_FILE
        )));
    }
    let f = mncf::load(text.as_bytes(), None)?;
    if core_port::build_key(&f, &fin.new_id).as_deref() != Some(fin.new_key.as_str()) {
        return Err(Error::Port(format!(
            "the ported file has no build {} for the new main",
            fin.new_key
        )));
    }
    Ok(f)
}

pub fn write(fin: &Finished, req: &WriteRequest) -> Result<Written> {
    check_target(fin, &req.to)?;
    if !req.replace && req.to.exists() {
        return Err(Error::Value(format!(
            "{} is there already",
            req.to.display()
        )));
    }
    // the player may have changed the file since the port read it: those changes are never written over
    let now = read_source(&fin.source)?;
    if now != fin.data {
        return Err(Error::Port(format!(
            "{} changed since the port read it: run the port again",
            fin.source.name()
        )));
    }
    // everything is checked before the file is written: the text, and against the new main as the port read it
    let text = merged(fin, &req.take)?;
    let f = ready(fin, &text)?;
    let new = read_main(&fin.new_main)?;
    if new.short_id().as_deref() != Some(fin.new_id.as_str()) {
        return Err(Error::Port(format!(
            "{} changed since the port read it: run the port again",
            fin.new_main.display()
        )));
    }
    let ev = mncf::evaluate(
        &f,
        &runtime(&f, &[("main".into(), &new)]),
        &Choices::default(),
    );
    write_staged(&req.to, text.as_bytes(), req.replace)?;
    // and after it: the bytes on disk are the ones written
    let back = limited(&req.to, mncf::MAX_FILE as u64)?;
    if back != text.as_bytes() {
        return Err(Error::Io(format!(
            "{} does not hold what Mistel wrote",
            req.to.display()
        )));
    }
    Ok(Written {
        path: req.to.clone(),
        build: fin.new_key.clone(),
        version: fin.version.clone(),
        taken: req.take.iter().filter(|t| **t).count(),
        fit: ev.cheats.iter().filter(|r| r.state != "refused").count(),
        total: ev.cheats.len(),
    })
}

/// A port of the window: running with its stop, or done and kept for writing.
enum Slot {
    Running(Arc<Cancel>),
    Done(Arc<Finished>),
}

/// The ports of the window, by the window's name for each.
#[derive(Default)]
pub struct PortState {
    runs: Mutex<HashMap<String, Slot>>,
}

/// A port going on. When it is dropped without a result (an error, a stop, a panic), its run is gone.
struct Running<'a> {
    state: &'a PortState,
    run: String,
    cancel: Arc<Cancel>,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        let mut runs = self
            .state
            .runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if matches!(runs.get(&self.run), Some(Slot::Running(c)) if Arc::ptr_eq(c, &self.cancel)) {
            runs.remove(&self.run);
        }
    }
}

impl PortState {
    /// A new run of this name; refused while one runs, and the result of the one before is dropped.
    fn start(&self, run: &str) -> Result<Running<'_>> {
        let mut runs = self.runs.lock().unwrap_or_else(PoisonError::into_inner);
        // a run that was stopped or forgotten ends on its own; a new one may start beside it
        if matches!(runs.get(run), Some(Slot::Running(c)) if !c.is_cancelled()) {
            return Err(Error::Value("This port is running already".into()));
        }
        let cancel = Arc::new(Cancel::new());
        runs.insert(run.to_string(), Slot::Running(cancel.clone()));
        Ok(Running {
            state: self,
            run: run.to_string(),
            cancel,
        })
    }

    /// Keeps a result for writing, unless its run was stopped or forgotten meanwhile: then it is dropped.
    fn finish(&self, running: &Running<'_>, fin: Finished) -> bool {
        let mut runs = self.runs.lock().unwrap_or_else(PoisonError::into_inner);
        let mine = matches!(runs.get(&running.run), Some(Slot::Running(c)) if Arc::ptr_eq(c, &running.cancel));
        if !mine || running.cancel.is_cancelled() {
            return false;
        }
        runs.insert(running.run.clone(), Slot::Done(Arc::new(fin)));
        true
    }

    /// Stops a port going on; false when none of that name runs.
    pub fn stop(&self, run: &str) -> bool {
        match self
            .runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(run)
        {
            Some(Slot::Running(c)) => {
                c.cancel();
                true
            }
            _ => false,
        }
    }

    /// Lets go of a port's result (its tab closed). A port going on is stopped.
    pub fn forget(&self, run: &str) {
        let mut runs = self.runs.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(Slot::Running(c)) = runs.get(run) {
            c.cancel();
            return;
        }
        runs.remove(run);
    }

    fn finished(&self, run: &str) -> Result<Arc<Finished>> {
        match self
            .runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(run)
        {
            Some(Slot::Done(f)) => Ok(f.clone()),
            Some(Slot::Running(_)) => Err(Error::Value("The port is still running".into())),
            None => Err(Error::Value(
                "This port is no longer in memory: run it again".into(),
            )),
        }
    }

    /// Runs a port under this state: one per name, stopped by `stop`, kept for writing when it is done.
    pub fn run(&self, req: &RunRequest, progress: &Stages<'_>) -> Result<PortView> {
        let running = self.start(&req.run)?;
        let (view, fin) = run(req, progress, &running.cancel)?;
        if !self.finish(&running, fin) {
            return Err(Error::Cancelled);
        }
        Ok(view)
    }

    pub fn target(&self, run: &str) -> Result<Target> {
        target(&*self.finished(run)?)
    }

    pub fn write(&self, req: &WriteRequest) -> Result<Written> {
        write(&*self.finished(&req.run)?, req)
    }
}

/// How far a port is, as the `port-progress` event carries it.
#[derive(Debug, Clone, Serialize)]
pub struct PortProgress {
    pub run: String,
    pub attempt: u64,
    pub stage: &'static str,
    pub done: usize,
    pub total: usize,
}

type Ports<'a> = State<'a, Arc<PortState>>;

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| Error::Io(e.to_string()))?
}

/// What the setup needs of a cheat file: its game and builds.
#[tauri::command]
pub async fn port_file(source: Source) -> Result<FileFacts> {
    blocking(move || file_facts(&source)).await
}

/// The build ID of a main module, a dump folder, or its exefs folder, from the header alone.
#[tauri::command]
pub async fn port_main(path: PathBuf) -> Result<MainFacts> {
    blocking(move || main_facts(&path)).await
}

/// Runs a port off the window's thread; `port-progress` events tell how far.
#[tauri::command]
pub async fn port_run(app: AppHandle, state: Ports<'_>, request: RunRequest) -> Result<PortView> {
    let st = state.inner().clone();
    blocking(move || {
        let (run, attempt) = (request.run.clone(), request.attempt);
        let progress = move |stage: &'static str, done: usize, total: usize| {
            let _ = app.emit(
                "port-progress",
                PortProgress {
                    run: run.clone(),
                    attempt,
                    stage,
                    done,
                    total,
                },
            );
        };
        st.run(&request, &progress)
    })
    .await
}

/// Stops a port between two cheats. False when it was not running.
#[tauri::command]
pub fn port_stop(state: Ports<'_>, run: String) -> bool {
    state.stop(&run)
}

/// Lets go of a port's result.
#[tauri::command]
pub fn port_forget(state: Ports<'_>, run: String) {
    state.forget(&run)
}

/// Where the result would go, and whether a file is there.
#[tauri::command]
pub fn port_target(state: Ports<'_>, run: String) -> Result<Target> {
    state.target(&run)
}

/// Writes the result with the player's decisions and checks the file after writing.
#[tauri::command]
pub async fn port_write(state: Ports<'_>, request: WriteRequest) -> Result<Written> {
    let st = state.inner().clone();
    blocking(move || st.write(&request)).await
}

#[cfg(test)]
#[path = "port_tests.rs"]
mod tests;
