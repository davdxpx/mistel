//! The library: every `.mncf` file and `.mncp` pack in the folders a player chose, by game and game version, and how
//! each cheat fits each version.
//!
//! A game version is a build of the game's main module, named by its build ID. The versions of a game are the builds
//! its files list and the builds of the dumps the player made. For each file and each version, every cheat gets one
//! [`FitState`], the square the app draws:
//!
//! - `fits`: it fits. Checked against the code where a dump of that version is there (`checked`), and otherwise only
//!   as far as the file goes (offsets for that version, patterns not tried).
//! - `needs-port`: it has offsets only for another version; `mistel port` can find them in this one.
//! - `stays-off`: a runtime leaves it off, with the reason code of the spec (`expect-mismatch`, `build-unknown`, ...).
//! - `not-there`: the file has nothing of it for this version (raw code for another version), or leaves it out (the
//!   cheat breaks a rule of the spec).
//!
//! A rescan reads again only the files whose size or time changed, and works the fits out again only where a file or
//! the dumps changed. Every file is untrusted: sizes are bounded before anything is read, and a file that cannot be
//! read is listed with its error instead of stopping the scan.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use mncf::model::LocKind;
use mncf::module::{module_from_bytes, CodeModule};
use mncf::pack::{read_pack, MAX_TOTAL};
use mncf::{Choices, MncfFile, Module, Runtime};
use serde::Serialize;

use crate::check::WHOLE;
use crate::error::Error;
use crate::{Cancel, Progress};

/// How deep a scan goes into folders.
pub const MAX_DEPTH: usize = 12;
/// How many cheat files (or dump modules) a scan takes, at most.
pub const MAX_FILES: usize = 200_000;
/// How many folder entries a scan looks at, at most, so that a wrong folder (a whole drive) ends.
pub const MAX_ENTRIES: usize = 2_000_000;
/// The code modules a dump's exefs folder may hold.
const MODULES: [&str; 12] = [
    "rtld", "main", "subsdk0", "subsdk1", "subsdk2", "subsdk3", "subsdk4", "subsdk5", "subsdk6", "subsdk7", "subsdk8",
    "sdk",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FitState {
    Fits,
    NeedsPort,
    StaysOff,
    NotThere,
}

/// One cheat on one game version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Fit {
    pub cheat: String,
    pub state: FitState,
    /// The spec's reason code where a runtime leaves it off, else empty.
    pub reason: String,
}

/// One file on one game version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VersionFit {
    /// The main module's build ID (16 hexadecimal digits).
    pub build_id: String,
    /// Whether a dump of this version was there, so that every pattern and `expect` was tried.
    pub checked: bool,
    pub cheats: Vec<Fit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheatInfo {
    pub id: String,
    pub name: Option<String>,
    pub group: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BuildInfo {
    pub key: String,
    /// The version players see.
    pub version: String,
    /// The main module's build ID, where the build names one.
    pub main: Option<String>,
}

/// An `.mncf` file, on its own or in a pack.
#[derive(Debug, Clone, Serialize)]
pub struct FileEntry {
    pub path: PathBuf,
    /// The path in the pack, for a file in a pack.
    pub in_pack: Option<String>,
    pub modified: u64,
    pub size: u64,
    /// Why the file cannot be used; nothing else is filled then.
    pub error: Option<Error>,
    pub name: String,
    pub game_id: String,
    pub game_name: Option<String>,
    pub file_version: Option<String>,
    pub id: Option<String>,
    pub authors: Vec<String>,
    /// verified, unsigned, unknown-key, invalid or revoked.
    pub signature: String,
    /// Key ids of the signature lines, so the app can tell the player's own files from others'.
    pub key_ids: Vec<String>,
    pub cheats: Vec<CheatInfo>,
    pub builds: Vec<BuildInfo>,
    pub warnings: Vec<String>,
    pub fits: Vec<VersionFit>,
}

/// A pack: its manifest and the paths of its files, which are in [`Index::files`].
#[derive(Debug, Clone, Serialize)]
pub struct PackEntry {
    pub path: PathBuf,
    pub modified: u64,
    pub size: u64,
    pub error: Option<Error>,
    pub name: String,
    pub id: Option<String>,
    pub file_version: Option<String>,
    pub signature: String,
    /// Key ids of the pack's signature lines.
    pub key_ids: Vec<String>,
    /// Each file's path in the pack and its status: ok, missing or hash.
    pub files: Vec<(String, String)>,
}

/// Code modules by name, as a dump holds them.
pub type Modules = Vec<(String, Arc<CodeModule>)>;

/// A dump folder of the player's: its code modules by name.
#[derive(Debug, Clone, Serialize)]
pub struct Dump {
    pub path: PathBuf,
    /// The title ID, where the path says it.
    pub game_id: Option<String>,
    /// The main module's build ID.
    pub build_id: String,
    pub modules: Vec<String>,
}

/// A version of a game: a build of its main module.
#[derive(Debug, Clone, Serialize)]
pub struct GameVersion {
    pub build_id: String,
    /// The versions players see, as the files name this build.
    pub versions: Vec<String>,
    pub dump: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Game {
    pub game_id: String,
    pub name: Option<String>,
    pub versions: Vec<GameVersion>,
    /// Indexes into [`Index::files`].
    pub files: Vec<usize>,
}

/// What a scan found.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Index {
    pub games: Vec<Game>,
    pub files: Vec<FileEntry>,
    pub packs: Vec<PackEntry>,
    pub dumps: Vec<Dump>,
    /// Files and folders that could not be read at all, with why.
    pub problems: Vec<(PathBuf, String)>,
}

#[derive(Clone)]
struct Seen {
    modified: u64,
    size: u64,
    files: Vec<FileEntry>,
    pack: Option<PackEntry>,
    /// The dumps the fits were worked out with.
    dumps: u64,
}

/// The library between scans: what each path held when it was read last, and the problems of the dumps read for it.
#[derive(Default)]
pub struct Library {
    seen: HashMap<PathBuf, Seen>,
    /// Modules of a dump that did not read, by build ID, for the dumps of `dumps_stamp`.
    dump_problems: BTreeMap<String, Vec<(PathBuf, String)>>,
    dumps_stamp: u64,
}

fn stamp(meta: &std::fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64)
}

fn hex16(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The files under the folders that `keep` takes, with their metadata, not following links, at most MAX_DEPTH deep.
fn walk(
    folders: &[PathBuf],
    problems: &mut Vec<(PathBuf, String)>,
    keep: &dyn Fn(&Path) -> bool,
) -> Vec<(PathBuf, std::fs::Metadata)> {
    walk_limited(folders, problems, keep, MAX_FILES, MAX_ENTRIES)
}

/// `walk` with its limits: at most `max_files` files taken and `max_entries` entries looked at. Where a limit stops
/// the walk, that is a problem of the folder it stopped in.
fn walk_limited(
    folders: &[PathBuf],
    problems: &mut Vec<(PathBuf, String)>,
    keep: &dyn Fn(&Path) -> bool,
    max_files: usize,
    max_entries: usize,
) -> Vec<(PathBuf, std::fs::Metadata)> {
    let mut out = Vec::new();
    let mut entries = 0;
    let mut todo: Vec<(PathBuf, usize)> = folders.iter().map(|f| (f.clone(), 0)).collect();
    while let Some((dir, depth)) = todo.pop() {
        let rd = match std::fs::read_dir(&dir) {
            Ok(r) => r,
            Err(e) => {
                problems.push((dir, e.to_string()));
                continue;
            }
        };
        let mut items: Vec<_> = rd.filter_map(|e| e.ok()).collect();
        items.sort_by_key(|e| e.file_name());
        for e in items {
            entries += 1;
            if entries > max_entries {
                problems
                    .push((dir, format!("more than {} entries in these folders; the rest is left out", max_entries)));
                return out;
            }
            let Ok(meta) = std::fs::symlink_metadata(e.path()) else { continue };
            if meta.is_dir() {
                if depth + 1 < MAX_DEPTH {
                    todo.push((e.path(), depth + 1));
                }
            } else if meta.is_file() && keep(&e.path()) {
                if out.len() == max_files {
                    problems
                        .push((dir, format!("more than {} files in these folders; the rest is left out", max_files)));
                    return out;
                }
                out.push((e.path(), meta));
            }
        }
    }
    out
}

/// The build ID in an NSO file's header, without reading the rest.
fn nso_build_id(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut head = [0u8; 0x60];
    std::fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
    if &head[..4] != b"NSO0" {
        return None;
    }
    let id: String = head[0x40..0x48].iter().map(|b| format!("{:02X}", b)).collect();
    (id != "0000000000000000").then_some(id)
}

/// The dumps under the folders: each folder with a main module in it (an `exefs` folder, or the folder itself).
pub fn find_dumps(folders: &[PathBuf], problems: &mut Vec<(PathBuf, String)>) -> Vec<Dump> {
    let mut out: Vec<Dump> = Vec::new();
    for (path, _) in walk(folders, problems, &|p| p.file_name().is_some_and(|n| n == "main")) {
        let Some(build_id) = nso_build_id(&path) else { continue };
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let modules = MODULES.iter().filter(|m| dir.join(m).is_file()).map(|m| m.to_string()).collect();
        let game_id = dir
            .ancestors()
            .filter_map(|a| a.file_name()?.to_str())
            .find(|n| hex16(n) && n.starts_with("01"))
            .map(str::to_uppercase);
        out.push(Dump { path: dir, game_id, build_id, modules });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// A dump's code modules, each read and checked as an NSO. A module that does not read is left out and named.
pub fn read_dump(d: &Dump) -> (Modules, Vec<(PathBuf, String)>) {
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for name in &d.modules {
        let p = d.path.join(name);
        let module = std::fs::metadata(&p)
            .map_err(|e| e.to_string())
            .and_then(|m| {
                // an NSO a little larger than its largest image, at most
                if m.len() > (mncf::module::MAX_IMAGE as u64) + 0x1000 {
                    Err("larger than any code module".to_string())
                } else {
                    std::fs::read(&p).map_err(|e| e.to_string())
                }
            })
            .and_then(|data| module_from_bytes(&data).map_err(|e| e.0));
        match module {
            Ok(m) => out.push((name.clone(), Arc::new(m))),
            Err(e) => problems.push((p, e)),
        }
    }
    (out, problems)
}

/// Whether a cheat has a place with offsets for some build but this one: what a port can work on.
fn has_other_offsets(c: &mncf::model::Cheat, key: Option<&str>) -> bool {
    c.ops.iter().any(|op| {
        let at = op.at();
        at.kind == LocKind::ModuleBuilds && at.offsets.iter().any(|(b, _)| Some(b.as_str()) != key)
    })
}

/// Every cheat of a file on one game version, with the dump's modules where there is a dump.
pub fn fit(f: &MncfFile, build_id: &str, modules: Option<&[(String, Arc<CodeModule>)]>) -> VersionFit {
    let key = crate::port::build_key(f, build_id);
    let mut rt = Runtime::new(f.platform.name);
    rt.regions = f.platform.regions.iter().map(|r| (r.to_string(), WHOLE)).collect();
    rt.build = key.clone();
    match modules {
        Some(ms) => rt.modules = ms.iter().map(|(n, m)| (n.clone(), m.reader_module(0))).collect(),
        None => rt.modules = vec![("main".into(), Module::new(Some(build_id), 0, None, None, None))],
    }
    let checked = modules.is_some();
    let ev = mncf::evaluate(f, &rt, &Choices::default());
    let cheats = f
        .cheats
        .iter()
        .zip(&ev.cheats)
        .map(|(c, r)| {
            let reason = r.reason.clone();
            let state = if c.problem.is_some() {
                FitState::NotThere
            } else if r.state != "refused"
                // without a dump, nothing to try a pattern or `expect` on
                || (!checked && matches!(reason.as_str(), "pattern-not-found" | "outside" | "module-unknown"))
            {
                FitState::Fits
            } else if reason == "build-unknown" && has_other_offsets(c, key.as_deref()) {
                FitState::NeedsPort
            } else if reason == "build-unknown" && !c.has_core_ops() {
                FitState::NotThere // raw code for other versions only
            } else {
                FitState::StaysOff
            };
            let reason = if matches!(state, FitState::Fits) { String::new() } else { reason };
            Fit { cheat: c.id.clone(), state, reason }
        })
        .collect();
    VersionFit { build_id: build_id.to_string(), checked, cheats }
}

fn file_entry(path: &Path, in_pack: Option<String>, meta: (u64, u64), data: &[u8]) -> (FileEntry, Option<MncfFile>) {
    let mut e = FileEntry {
        path: path.to_path_buf(),
        in_pack,
        modified: meta.0,
        size: meta.1,
        error: None,
        name: String::new(),
        game_id: String::new(),
        game_name: None,
        file_version: None,
        id: None,
        authors: vec![],
        signature: String::new(),
        key_ids: vec![],
        cheats: vec![],
        builds: vec![],
        warnings: vec![],
        fits: vec![],
    };
    match mncf::load(data, None) {
        Err(err) => {
            e.error = Some(err.into());
            (e, None)
        }
        Ok(f) => {
            e.name = f.name.clone();
            e.game_id = f.game_id.to_uppercase();
            e.game_name = f.game_name.clone();
            e.file_version = f.file_version.clone();
            e.id = f.id.clone();
            e.authors = f.authors.clone();
            e.signature = f.signature.result.clone();
            e.key_ids = f.signature.key_ids.clone();
            e.cheats = f
                .cheats
                .iter()
                .map(|c| CheatInfo { id: c.id.clone(), name: c.name.clone(), group: c.group.clone() })
                .collect();
            e.builds = f
                .builds
                .iter()
                .map(|b| BuildInfo {
                    key: b.key.clone(),
                    version: b.version.clone(),
                    main: b.module("main").map(str::to_uppercase),
                })
                .collect();
            e.warnings = f.warnings.clone();
            (e, Some(f))
        }
    }
}

/// The files of one path: an `.mncf` file, or a pack and its files. Reads at most the bytes the spec allows.
fn read_path(path: &Path, meta: (u64, u64)) -> (Vec<(FileEntry, Option<MncfFile>)>, Option<PackEntry>) {
    let is_pack = path.extension().is_some_and(|x| x == "mncp");
    let limit = if is_pack { MAX_TOTAL as u64 } else { mncf::MAX_FILE as u64 };
    let fail = |msg: String| Error::Io(msg);
    let data = if meta.1 > limit {
        Err(fail(format!("{}: more than {} bytes", path.display(), limit)))
    } else {
        crate::error::read(path)
    };
    if !is_pack {
        return match data {
            Ok(d) => (vec![file_entry(path, None, meta, &d)], None),
            Err(err) => {
                let (mut e, _) = file_entry(path, None, meta, b"");
                e.error = Some(err);
                (vec![(e, None)], None)
            }
        };
    }
    let mut p = PackEntry {
        path: path.to_path_buf(),
        modified: meta.0,
        size: meta.1,
        error: None,
        name: String::new(),
        id: None,
        file_version: None,
        signature: String::new(),
        key_ids: vec![],
        files: vec![],
    };
    let pack = data.and_then(|d| read_pack(&d, None).map_err(Error::from));
    match pack {
        Err(err) => {
            p.error = Some(err);
            (vec![], Some(p))
        }
        Ok(pack) => {
            p.name = pack.name.clone();
            p.id = pack.id.clone();
            p.file_version = pack.file_version.clone();
            p.signature = pack.signature.result.clone();
            p.key_ids = pack.signature.key_ids.clone();
            p.files = pack.files.iter().map(|f| (f.path.clone(), f.status.clone())).collect();
            let files = pack
                .files
                .iter()
                .filter_map(|f| f.data.as_ref().map(|d| file_entry(path, Some(f.path.clone()), meta, d)))
                .collect();
            (files, Some(p))
        }
    }
}

fn dumps_stamp(dumps: &[Dump]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for d in dumps {
        d.path.hash(&mut h);
        d.build_id.hash(&mut h);
        for m in &d.modules {
            m.hash(&mut h);
            if let Ok(meta) = std::fs::metadata(d.path.join(m)) {
                stamp(&meta).hash(&mut h);
                meta.len().hash(&mut h);
            }
        }
    }
    h.finish()
}

impl Library {
    pub fn new() -> Library {
        Library::default()
    }

    /// Scans the folders for files and packs and the dump folders for dumps. `progress` hears (done, total) per file;
    /// `cancel` stops the scan between files, keeping what was read for the next scan.
    pub fn scan(
        &mut self,
        folders: &[PathBuf],
        dump_folders: &[PathBuf],
        progress: Option<&Progress<'_>>,
        cancel: Option<&Cancel>,
    ) -> crate::error::Result<Index> {
        let mut index = Index::default();
        let dumps = find_dumps(dump_folders, &mut index.problems);
        let dstamp = dumps_stamp(&dumps);
        let by_build: HashMap<&str, &Dump> = dumps.iter().map(|d| (d.build_id.as_str(), d)).collect();
        let mut loaded: HashMap<String, Modules> = HashMap::new();
        if dstamp != self.dumps_stamp {
            // other dumps: the problems of the old ones say nothing about them
            self.dump_problems.clear();
            self.dumps_stamp = dstamp;
        }
        let mut dump_problems = BTreeMap::new();
        let paths = walk(folders, &mut index.problems, &|p| p.extension().is_some_and(|x| x == "mncf" || x == "mncp"));
        let total = paths.len();
        let found: HashSet<PathBuf> = paths.iter().map(|(p, _)| p.clone()).collect();
        let mut seen = HashMap::new();
        for (i, (path, meta)) in paths.into_iter().enumerate() {
            if cancel.is_some_and(Cancel::is_cancelled) {
                // keep what was read and what was not reached yet for the next scan
                // files gone from the folders leave the cache with the stop
                self.seen.retain(|p, _| found.contains(p));
                self.seen.extend(seen);
                self.dump_problems.extend(dump_problems);
                return Err(Error::Cancelled);
            }
            let m = (stamp(&meta), meta.len());
            let entry = match self.seen.remove(&path) {
                Some(s) if (s.modified, s.size) == m && s.dumps == dstamp => s,
                old => {
                    // read again where the file or the dumps changed
                    let _ = old;
                    let (files, pack) = read_path(&path, m);
                    let files = files
                        .into_iter()
                        .map(|(mut e, f)| {
                            if let Some(f) = f {
                                e.fits = versions_of(&f, &dumps)
                                    .into_iter()
                                    .map(|b| {
                                        let mods = by_build.get(b.as_str()).map(|d| {
                                            loaded
                                                .entry(d.build_id.clone())
                                                .or_insert_with(|| {
                                                    let (ms, probs) = read_dump(d);
                                                    dump_problems.insert(d.build_id.clone(), probs);
                                                    ms
                                                })
                                                .clone()
                                        });
                                        fit(&f, &b, mods.as_deref())
                                    })
                                    .collect();
                            }
                            e
                        })
                        .collect();
                    Seen { modified: m.0, size: m.1, files, pack, dumps: dstamp }
                }
            };
            index.files.extend(entry.files.iter().cloned());
            index.packs.extend(entry.pack.iter().cloned());
            seen.insert(path, entry);
            if let Some(p) = progress {
                p(i + 1, total);
            }
        }
        self.seen = seen;
        // a dump's problems come again with every scan, also when its files were not read again
        self.dump_problems.extend(dump_problems);
        index.problems.extend(self.dump_problems.values().flatten().cloned());
        index.games = games(&index.files, &dumps);
        index.dumps = dumps;
        Ok(index)
    }
}

/// The builds of a file's game it is worked out for: those it lists and those of the dumps of its game.
fn versions_of(f: &MncfFile, dumps: &[Dump]) -> Vec<String> {
    let mut out: Vec<String> = f.builds.iter().filter_map(|b| b.module("main").map(str::to_uppercase)).collect();
    let game = f.game_id.to_uppercase();
    for d in dumps {
        let mine = d.game_id.as_deref() == Some(game.as_str())
            || (d.game_id.is_none() && out.iter().any(|b| f.platform.module_id_matches(b, &d.build_id)));
        if mine && !out.iter().any(|b| f.platform.module_id_matches(b, &d.build_id)) {
            out.push(d.build_id.clone());
        }
    }
    out
}

fn games(files: &[FileEntry], dumps: &[Dump]) -> Vec<Game> {
    let mut by: BTreeMap<String, Game> = BTreeMap::new();
    for (i, f) in files.iter().enumerate().filter(|(_, f)| f.error.is_none()) {
        let g = by.entry(f.game_id.clone()).or_insert_with(|| Game {
            game_id: f.game_id.clone(),
            name: None,
            versions: vec![],
            files: vec![],
        });
        g.files.push(i);
        if g.name.is_none() {
            g.name = f.game_name.clone();
        }
        for v in &f.fits {
            let gv = match g.versions.iter_mut().position(|x| x.build_id == v.build_id) {
                Some(k) => &mut g.versions[k],
                None => {
                    let dump = dumps.iter().find(|d| d.build_id == v.build_id).map(|d| d.path.clone());
                    g.versions.push(GameVersion { build_id: v.build_id.clone(), versions: vec![], dump });
                    g.versions.last_mut().expect("just pushed")
                }
            };
            for b in f.builds.iter().filter(|b| b.main.as_deref() == Some(v.build_id.as_str())) {
                if !gv.versions.contains(&b.version) {
                    gv.versions.push(b.version.clone());
                }
            }
        }
    }
    by.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_kept_files_count_and_a_limit_is_a_problem() {
        let d = std::env::temp_dir().join(format!("mistel-core-walk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for n in ["a.txt", "b.txt", "c.txt", "d.mncf", "e.mncf"] {
            std::fs::write(d.join(n), b"x").unwrap();
        }
        let cheats = |p: &Path| p.extension().is_some_and(|x| x == "mncf");
        let folders = std::slice::from_ref(&d);
        let mut problems = vec![];
        assert_eq!(walk_limited(folders, &mut problems, &cheats, 2, 100).len(), 2);
        assert!(problems.is_empty(), "other files do not count against the limit");
        assert_eq!(walk_limited(folders, &mut problems, &cheats, 1, 100).len(), 1);
        assert_eq!(problems.len(), 1, "a file left out is named");
        assert!(walk_limited(folders, &mut problems, &cheats, 10, 3).is_empty());
        assert_eq!(problems.len(), 2, "so is a walk stopped by the entries it looked at");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_stopped_scan_forgets_files_that_are_gone() {
        let d = std::env::temp_dir().join(format!("mistel-core-gone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for n in ["a", "b", "c"] {
            std::fs::write(d.join(format!("{n}.mncf")), "not a cheat file").unwrap();
        }
        let folders = std::slice::from_ref(&d);
        let mut lib = Library::new();
        lib.scan(folders, &[], None, None).unwrap();
        std::fs::remove_file(d.join("c.mncf")).unwrap();
        let cancel = Cancel::new();
        let stop = |done: usize, _: usize| {
            if done == 1 {
                cancel.cancel();
            }
        };
        assert!(lib.scan(folders, &[], Some(&stop), Some(&cancel)).is_err());
        let mut kept: Vec<_> = lib.seen.keys().filter_map(|p| p.file_name()).collect();
        kept.sort();
        assert_eq!(kept, ["a.mncf", "b.mncf"]);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
