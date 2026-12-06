//! Test on a device: find devices over adb, put a cheat file or a pack's files into Peanuts Native's cheats folder of
//! the game, start and stop the game, and read back what the game does with them.
//!
//! What Peanuts offers a computer is in [`peanuts`]; the live log in [`log`]. Where Peanuts offers nothing (a cheat
//! switched from the computer, monitor values, a crash guard and a save backup on Android), the state says so and the
//! screen shows that instead of a value.

pub mod adb;
#[cfg(test)]
mod fake;
pub mod log;
pub mod peanuts;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mistel_core::library::{fit, FitState};
use mncf::convert::{to_atmosphere_all, to_atmosphere_merged, BackSource, ATMOSPHERE_LIMITS};
use mncf::MncfFile;
use serde::{Deserialize, Serialize};

use adb::{Adb, Found, Installed, Link, Reach, SHORT};
use peanuts::{GameRun, LibraryRow, SourceInfo};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Where adb is, from the player's choice and this computer's environment.
pub fn find_adb(chosen: Option<&Path>) -> Result<PathBuf, Vec<String>> {
    adb::find(chosen, &|k| std::env::var(k).ok(), &|p| p.is_file())
}

// ---- devices ----

/// adb itself: where it is, or where it was looked for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdbInfo {
    pub path: Option<String>,
    pub looked: Vec<String>,
    /// adb is there but could not list devices.
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub serial: String,
    pub reach: Reach,
    pub state: String,
    pub link: Link,
    pub maker: Option<String>,
    pub model: Option<String>,
    pub android: Option<String>,
    pub peanuts: Vec<Installed>,
    /// The device's clock minus this computer's, s: file times on the device are compared with that taken out.
    pub clock_skew: Option<i64>,
    /// A ready device that did not answer the questions about itself.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Discovery {
    pub adb: AdbInfo,
    pub devices: Vec<Device>,
    /// Wireless debugging offers on the network that adb is not connected to yet.
    pub found: Vec<Found>,
}

/// Every device adb knows, with what a ready one tells of itself, and what wireless debugging offers.
/// What ready devices told of themselves, kept a while: the screen looks for devices every few seconds, and a device
/// someone plays on should not answer `dumpsys` that often.
#[derive(Default)]
pub struct Seen(Mutex<HashMap<String, (Instant, adb::About, i64)>>);

/// How long a device's answer about itself is kept.
pub const SEEN_FOR: Duration = Duration::from_secs(30);

pub fn discover(adb: &dyn Adb, path: &Path, seen: &Seen) -> Discovery {
    let mut d = Discovery {
        adb: AdbInfo {
            path: Some(path.display().to_string()),
            ..AdbInfo::default()
        },
        ..Discovery::default()
    };
    let listed = match adb.run(&["devices", "-l"], None, SHORT) {
        Ok(o) if o.ok => adb::parse_devices(&o.text()),
        Ok(o) => {
            d.adb.error = Some(o.why());
            return d;
        }
        Err(e) => {
            d.adb.error = Some(e);
            return d;
        }
    };
    let pc = now_ms() / 1000;
    for l in listed {
        let mut dev = Device {
            serial: l.serial.clone(),
            reach: l.reach,
            state: l.state,
            link: l.link,
            maker: None,
            model: l.model,
            android: None,
            peanuts: Vec::new(),
            clock_skew: None,
            problem: None,
        };
        if l.reach == Reach::Ready {
            let kept = seen
                .0
                .lock()
                .unwrap()
                .get(&l.serial)
                .filter(|(at, _, _)| at.elapsed() < SEEN_FOR)
                .cloned();
            let about = match kept {
                Some((_, a, skew)) => Ok((a, skew)),
                None => match adb.run(&["-s", &l.serial, "exec-out", adb::ABOUT], None, SHORT) {
                    Ok(o) if o.ok => {
                        let a = adb::parse_about(&o.text());
                        let skew = a.now.map_or(0, |n| n - pc);
                        seen.0
                            .lock()
                            .unwrap()
                            .insert(l.serial.clone(), (Instant::now(), a.clone(), skew));
                        Ok((a, skew))
                    }
                    Ok(o) => Err(o.why()),
                    Err(e) => Err(e),
                },
            };
            match about {
                Ok((a, skew)) => {
                    dev.maker = a.maker;
                    dev.model = a.model.or(dev.model);
                    dev.android = a.android;
                    dev.peanuts = a.peanuts;
                    dev.clock_skew = a.now.map(|_| skew);
                }
                Err(e) => dev.problem = Some(e),
            }
        }
        d.devices.push(dev);
    }
    if let Ok(o) = adb.run(&["mdns", "services"], None, SHORT) {
        let connected: Vec<&str> = d.devices.iter().map(|x| x.serial.as_str()).collect();
        d.found = adb::parse_mdns(&o.text())
            .into_iter()
            .filter(|f| {
                !connected
                    .iter()
                    .any(|s| s.starts_with(&f.name) || *s == f.address)
            })
            .collect();
    }
    d
}

fn check_address(a: &str) -> Result<(), String> {
    let ok = a.contains(':')
        && a.len() < 80
        && a.chars()
            .all(|c| c.is_ascii_alphanumeric() || ".:-_[]".contains(c));
    if ok {
        Ok(())
    } else {
        Err(format!("{a:?} is no address: write it as host:port, as the device's Wireless debugging shows it"))
    }
}

/// `adb connect`: a device with wireless debugging on, or one listening with `adb tcpip`.
pub fn connect(adb: &dyn Adb, address: &str) -> Result<String, String> {
    check_address(address)?;
    let o = adb.run(&["connect", address], None, SHORT)?;
    let t = o.text();
    let t = t.trim();
    if t.contains("connected to") {
        Ok(t.to_string())
    } else {
        Err(if t.is_empty() { o.why() } else { t.to_string() })
    }
}

/// `adb pair`: Android 11 and later want the code that Wireless debugging › Pair device with pairing code shows.
pub fn pair(adb: &dyn Adb, address: &str, code: &str) -> Result<String, String> {
    check_address(address)?;
    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return Err("the pairing code is the six digits the device shows".into());
    }
    let o = adb.run(&["pair", address, code], None, SHORT)?;
    let t = o.text();
    if t.contains("Successfully paired") {
        Ok(t.trim().to_string())
    } else {
        Err(if t.trim().is_empty() {
            o.why()
        } else {
            t.trim().to_string()
        })
    }
}

// ---- the cheat source on this computer ----

/// What the screen tests: one cheat file, one file of a pack, or every file of a pack.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SourceRef {
    pub path: PathBuf,
    /// The path of one file in the pack, where `path` is a pack and only that file is meant.
    pub in_pack: Option<String>,
}

/// The cheat files read from it.
pub struct Loaded {
    /// The file's or the pack's name, as Peanuts lists the source.
    pub label: String,
    pub stem: String,
    pub is_pack: bool,
    pub files: Vec<MncfFile>,
    /// When the file or pack was last changed, s since 1970.
    pub modified: i64,
}

pub fn load(r: &SourceRef) -> Result<Loaded, String> {
    let data =
        std::fs::read(&r.path).map_err(|e| format!("{} cannot be read: {e}", r.path.display()))?;
    let modified = std::fs::metadata(&r.path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64);
    let name = r
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let is_pack = r
        .path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mncp"));
    let mut l = load_bytes(&name, &data, is_pack, r.in_pack.as_deref())?;
    l.modified = modified;
    Ok(l)
}

pub fn load_bytes(
    name: &str,
    data: &[u8],
    is_pack: bool,
    in_pack: Option<&str>,
) -> Result<Loaded, String> {
    let stem = Path::new(name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !is_pack {
        let f =
            mncf::load(data, None).map_err(|e| format!("{name} does not read: {}", e.message))?;
        return Ok(Loaded {
            label: name.to_string(),
            stem,
            is_pack,
            files: vec![f],
            modified: 0,
        });
    }
    let p = mncf::pack::read_pack(data, None)
        .map_err(|e| format!("{name} does not read as a pack: {}", e.message))?;
    let mut files = Vec::new();
    for pf in p
        .files
        .iter()
        .filter(|pf| in_pack.is_none_or(|w| pf.path == w))
    {
        let Some(bytes) = &pf.data else { continue };
        let f = mncf::load(bytes, None)
            .map_err(|e| format!("{} in {name} does not read: {}", pf.path, e.message))?;
        files.push(f);
    }
    if files.is_empty() {
        return Err(match in_pack {
            Some(w) => format!("{name} has no file {w}"),
            None => format!("{name} holds no cheat file"),
        });
    }
    match in_pack {
        Some(w) => {
            let label = Path::new(w)
                .file_name()
                .map_or(w.to_string(), |n| n.to_string_lossy().into_owned());
            let stem = Path::new(&label)
                .file_stem()
                .map_or(label.clone(), |s| s.to_string_lossy().into_owned());
            Ok(Loaded {
                label,
                stem,
                is_pack: false,
                files,
                modified: 0,
            })
        }
        None => Ok(Loaded {
            label: name.to_string(),
            stem,
            is_pack: true,
            files,
            modified: 0,
        }),
    }
}

/// One build as Peanuts reads it: an Atmosphère cheat file, and which entry is which cheat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub build: String,
    pub text: String,
    /// (file index, cheat id, entry name) of every switchable entry.
    pub names: Vec<(usize, String, String)>,
    /// (file index, cheat id, reason) of the cheats the file cannot hold for this build.
    pub left: Vec<(usize, String, String)>,
}

fn upper16(s: &str) -> String {
    s.chars().take(16).collect::<String>().to_uppercase()
}

/// The entries of a made file that the player switches, in order, paired with the cheats written in that order.
fn pair_names(text: &str, written: Vec<(usize, String)>) -> Vec<(usize, String, String)> {
    let entries = mncf::atmosphere::parse(text, None).unwrap_or_default();
    let names = entries
        .into_iter()
        .filter(|e| !e.master && !e.words.is_empty())
        .map(|e| e.name);
    written
        .into_iter()
        .zip(names)
        .map(|((k, id), n)| (k, id, n))
        .collect()
}

/// The game's files of every build, as Peanuts takes them: one file for one cheat file, all files of a pack merged
/// into one a build. The code is the file's own meaning (`core`), its raw Atmosphère code where that cannot be said.
pub fn make(files: &[&MncfFile]) -> Result<Vec<Made>, String> {
    let not_master = |k: usize, id: &str| files[k].cheat(id).is_some_and(|c| !c.master);
    if let [f] = files {
        let backs = to_atmosphere_all(f, None, "core", None, None, &ATMOSPHERE_LIMITS)
            .map_err(|e| e.message)?;
        return Ok(backs
            .into_iter()
            .filter_map(|b| {
                let (name, text, report) = (b.name?, b.text?, b.report?);
                let written = report
                    .written
                    .into_iter()
                    .filter(|(id, _)| not_master(0, id))
                    .map(|(id, _)| (0, id))
                    .collect();
                Some(Made {
                    build: upper16(&name),
                    names: pair_names(&text, written),
                    left: report
                        .reasons
                        .into_iter()
                        .map(|(id, r)| (0, id, r))
                        .collect(),
                    text,
                })
            })
            .collect());
    }
    let sources: Vec<BackSource> = files
        .iter()
        .map(|f| BackSource {
            file: (*f).clone(),
            choices: None,
            prefer: "core".into(),
            prefer_cheats: None,
        })
        .collect();
    let merged = to_atmosphere_merged(&sources, None, &ATMOSPHERE_LIMITS).map_err(|e| e.message)?;
    Ok(merged
        .into_iter()
        .filter_map(|m| {
            let (build, text, reports) = (m.build_id?, m.text?, m.reports?);
            let mut written = Vec::new();
            let mut left = Vec::new();
            for (k, r) in reports.into_iter().enumerate() {
                written.extend(
                    r.written
                        .into_iter()
                        .filter(|(id, _)| not_master(k, id))
                        .map(|(id, _)| (k, id)),
                );
                left.extend(r.reasons.into_iter().map(|(id, why)| (k, id, why)));
            }
            Some(Made {
                build: upper16(&build),
                names: pair_names(&text, written),
                left,
                text,
            })
        })
        .collect())
}

// ---- the screen's state ----

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub serial: String,
    pub package: String,
    /// The device's clock minus this computer's, s, as discovery measured it.
    #[serde(default)]
    pub clock_skew: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StateRequest {
    pub target: Target,
    pub source: SourceRef,
    /// The game, where a pack holds several.
    pub game: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameChoice {
    pub id: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileView {
    pub label: String,
    pub is_pack: bool,
    /// The file's version line (`v5`), for one file.
    pub version: Option<String>,
    pub game_id: String,
    pub game_name: Option<String>,
    /// Every game of a pack; one for a file.
    pub games: Vec<GameChoice>,
    pub files: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildView {
    pub id: String,
    /// The version players see, where a file names this build.
    pub version: Option<String>,
    /// `pack`: the game's pack on the device names it; `last-start`: the file the last start wrote is for it.
    pub from: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheatRow {
    pub file: usize,
    pub id: String,
    pub name: String,
    pub group: Option<String>,
    pub run: String,
    pub master: bool,
    pub touches_save: bool,
    /// The default value, as the file writes it, where the cheat has a value.
    pub value: Option<String>,
    pub fit: FitState,
    /// The spec's reason where it does not fit, else empty.
    pub reason: String,
    /// Why Peanuts' file for this build leaves it out (`atmosphere:too-many` and the like).
    pub left_out: Option<String>,
    /// Its name in the device's file: what `.enabled` and the host's log lines call it.
    pub key: Option<String>,
    /// On in the device's `.enabled` (the last start's or the in-game panel's choice); None where nothing tells.
    pub on: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorView {
    pub id: String,
    pub name: String,
    pub labels: Vec<String>,
}

/// Mistel's copy of one build on the device against the one it would push now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CopyState {
    /// The same text.
    Same,
    /// Another text, written before this computer's file was last changed.
    Older,
    /// Another text, written after it: pushed from another file or computer since.
    Newer,
    /// No copy of this build on the device.
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildCopy {
    pub build: String,
    pub copy: CopyState,
    /// When the device's copy was written, s on this computer's clock.
    pub written: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PushView {
    pub source_id: String,
    pub source_name: String,
    /// Mistel's source is on the device.
    pub there: bool,
    /// The player switched it off in Peanuts.
    pub enabled: bool,
    pub builds: Vec<BuildCopy>,
    /// The other sources of the game, in the order Peanuts merges them.
    pub others: Vec<SourceInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestState {
    pub file: FileView,
    /// The app's status file was there; false before the first command reached the app in its process.
    pub status_known: bool,
    pub app_version: Option<String>,
    pub game: GameRun,
    /// This game in the app's library.
    pub library: Option<LibraryRow>,
    pub build: Option<BuildView>,
    pub fits: usize,
    pub total: usize,
    pub cheats: Vec<CheatRow>,
    pub monitors: Vec<MonitorView>,
    pub push: PushView,
    /// The cheats folder could not be read (a release build, a device that went away).
    pub problem: Option<String>,
}

fn games_of(files: &[MncfFile]) -> Vec<GameChoice> {
    let mut g: Vec<GameChoice> = Vec::new();
    for f in files {
        if !g.iter().any(|x| x.id.eq_ignore_ascii_case(&f.game_id)) {
            g.push(GameChoice {
                id: f.game_id.to_uppercase(),
                name: f.game_name.clone(),
            });
        }
    }
    g
}

/// The build ID a pack's `pack.tsv` names for main (`build` rows: `main=<build ID>`).
pub fn pack_build(pack_tsv: &str) -> Option<String> {
    pack_tsv
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .find_map(|(k, v)| {
            let id = v.trim().strip_prefix("main=")?;
            (k == "build" && id.len() >= 16 && id.chars().take(16).all(|c| c.is_ascii_hexdigit()))
                .then(|| upper16(id))
        })
}

fn read_pack_build(adb: &dyn Adb, t: &Target, pack: &str) -> Option<String> {
    if pack.contains('\'') || pack.contains('\n') {
        return None;
    }
    let path = adb::quote(&format!("{}/pack.tsv", pack.trim_end_matches('/')));
    let plain = adb
        .run(
            &[
                "-s",
                &t.serial,
                "exec-out",
                &format!("cat {path} 2>/dev/null"),
            ],
            None,
            SHORT,
        )
        .ok()?;
    if let Some(b) = pack_build(&plain.text()) {
        return Some(b);
    }
    let line = format!("run-as {} cat {path} 2>/dev/null", t.package);
    pack_build(
        &adb.run(&["-s", &t.serial, "exec-out", &line], None, SHORT)
            .ok()?
            .text(),
    )
}

fn value_text(c: &mncf::model::Cheat) -> Option<String> {
    c.values.first().map(|v| v.default.to_string())
}

/// Everything the screen shows for one source on one device.
pub fn state(adb: &dyn Adb, req: &StateRequest, loaded: &Loaded) -> Result<TestState, String> {
    let t = &req.target;
    peanuts::check_package(&t.package)?;
    let games = games_of(&loaded.files);
    let game = req
        .game
        .as_deref()
        .and_then(|g| games.iter().find(|x| x.id.eq_ignore_ascii_case(g)))
        .or(games.first())
        .ok_or("the source holds no cheat file")?
        .clone();
    peanuts::check_title(&game.id)?;
    let files: Vec<&MncfFile> = loaded
        .files
        .iter()
        .filter(|f| f.game_id.eq_ignore_ascii_case(&game.id))
        .collect();
    let made = make(&files)?;

    let status = peanuts::read_status(adb, &t.serial, &t.package)?;
    let library = status
        .as_ref()
        .and_then(|s| s.library.iter().find(|r| r.title_id == game.id).cloned());
    let source_id = peanuts::source_id(&loaded.stem);
    let pack_id = library
        .as_ref()
        .and_then(|r| r.pack.as_deref())
        .and_then(|p| read_pack_build(adb, t, p));
    // Mistel's own files always, the merged file of the build where the pack names it
    let mut extra: Vec<String> = made
        .iter()
        .map(|m| format!("sources/{source_id}/{}.txt", m.build))
        .collect();
    extra.extend(pack_id.iter().map(|b| format!("{b}.txt")));
    let (folder, problem) = match peanuts::read_folder(adb, &t.serial, &t.package, &game.id, &extra)
    {
        Ok(f) => (f, None),
        Err(e) => (peanuts::Folder::default(), Some(e)),
    };
    let (build_id, from) = match (&pack_id, folder.merged_builds().first()) {
        (Some(b), _) => (Some(b.clone()), "pack"),
        (None, Some(b)) => (Some(b.clone()), "last-start"),
        (None, None) => (None, ""),
    };
    // a build learnt from the last start: its merged file is read too
    let folder = match &build_id {
        Some(b) if from == "last-start" => {
            extra.push(format!("{b}.txt"));
            peanuts::read_folder(adb, &t.serial, &t.package, &game.id, &extra).unwrap_or(folder)
        }
        _ => folder,
    };

    let ours = folder.sources().into_iter().find(|s| s.id == source_id);
    let skew = t.clock_skew.unwrap_or(0);
    let builds: Vec<BuildCopy> = made
        .iter()
        .map(|m| {
            let path = format!("sources/{source_id}/{}.txt", m.build);
            let on_dev = folder.file(&path);
            let written = on_dev.map(|f| f.mtime - skew);
            let copy = match (on_dev, folder.texts.get(&path)) {
                (None, _) => CopyState::Missing,
                (Some(_), Some(text)) if peanuts::same_text(text, &m.text) => CopyState::Same,
                (Some(_), _) if written.unwrap_or(0) >= loaded.modified => CopyState::Newer,
                _ => CopyState::Older,
            };
            BuildCopy {
                build: m.build.clone(),
                copy,
                written,
            }
        })
        .collect();

    let version_of = |b: &str| {
        files.iter().find_map(|f| {
            f.builds
                .iter()
                .find(|x| x.module("main").is_some_and(|m| upper16(m) == b))
                .map(|x| x.version.clone())
        })
    };
    let build = build_id.as_ref().map(|b| BuildView {
        id: b.clone(),
        version: version_of(b),
        from,
    });
    let this = build_id
        .as_ref()
        .and_then(|b| made.iter().find(|m| &m.build == b));
    let keys = build_id
        .as_ref()
        .and_then(|b| folder.texts.get(&format!("{b}.txt")))
        .map(|t| peanuts::keys_of(t))
        .unwrap_or_default();
    let enabled = build_id.as_ref().and_then(|b| folder.enabled(b));

    let mut cheats = Vec::new();
    let mut monitors = Vec::new();
    let (mut fits, mut total) = (0, 0);
    for (k, f) in files.iter().enumerate() {
        let fitted = build_id.as_ref().map(|b| fit(f, b, None));
        for (i, c) in f.cheats.iter().enumerate() {
            let name = c.name.clone().unwrap_or_else(|| c.id.clone());
            if c.run == "monitor" {
                let labels = c
                    .ops
                    .iter()
                    .filter_map(|o| match o {
                        mncf::model::Op::Read(r) => {
                            Some(r.label.clone().unwrap_or_else(|| name.clone()))
                        }
                        _ => None,
                    })
                    .collect();
                monitors.push(MonitorView {
                    id: c.id.clone(),
                    name,
                    labels,
                });
                continue;
            }
            let (state, reason) = match fitted.as_ref().and_then(|v| v.cheats.get(i)) {
                Some(x) => (x.state, x.reason.clone()),
                None => (FitState::NotThere, "build-unknown".to_string()),
            };
            if !c.master {
                total += 1;
                fits += usize::from(state == FitState::Fits);
            }
            let entry = this
                .and_then(|m| m.names.iter().find(|(fk, id, _)| *fk == k && *id == c.id))
                .map(|(_, _, n)| n.clone());
            let left_out = this
                .and_then(|m| m.left.iter().find(|(fk, id, _)| *fk == k && *id == c.id))
                .map(|(_, _, r)| r.clone());
            let key = entry
                .as_deref()
                .and_then(|n| peanuts::device_key(&keys, n, &loaded.label));
            let on = if c.master {
                enabled.as_ref().map(|_| true)
            } else {
                match (&key, &enabled) {
                    (Some(k), Some(e)) => Some(e.iter().any(|x| x.eq_ignore_ascii_case(k))),
                    _ => None,
                }
            };
            cheats.push(CheatRow {
                file: k,
                id: c.id.clone(),
                name,
                group: c.group.clone(),
                run: c.run.clone(),
                master: c.master,
                touches_save: c.tags.iter().any(|t| t == "touches_save"),
                value: value_text(c),
                fit: state,
                reason,
                left_out,
                key,
                on,
            });
        }
    }

    let first = files[0];
    Ok(TestState {
        file: FileView {
            label: loaded.label.clone(),
            is_pack: loaded.is_pack,
            version: if loaded.is_pack {
                None
            } else {
                first.file_version.clone()
            },
            game_id: game.id.clone(),
            game_name: game
                .name
                .clone()
                .or_else(|| library.as_ref().and_then(|r| r.name.clone())),
            games,
            files: files.len(),
        },
        status_known: status.is_some(),
        app_version: status.as_ref().and_then(|s| s.version.clone()),
        game: status.map(|s| s.game).unwrap_or_default(),
        library,
        build,
        fits,
        total,
        cheats,
        monitors,
        push: PushView {
            source_id: source_id.clone(),
            source_name: loaded.label.clone(),
            there: ours.is_some(),
            enabled: ours.as_ref().is_none_or(|s| s.enabled),
            builds,
            others: folder
                .sources()
                .into_iter()
                .filter(|s| s.id != source_id)
                .collect(),
        },
        problem,
    })
}

/// Puts the source's files into the game's cheats folder on the device.
pub fn push(adb: &dyn Adb, req: &StateRequest, loaded: &Loaded) -> Result<usize, String> {
    let t = &req.target;
    let games = games_of(&loaded.files);
    let game = req
        .game
        .clone()
        .or_else(|| games.first().map(|g| g.id.clone()))
        .ok_or("the source holds no cheat file")?;
    let files: Vec<&MncfFile> = loaded
        .files
        .iter()
        .filter(|f| f.game_id.eq_ignore_ascii_case(&game))
        .collect();
    if files.is_empty() {
        return Err(format!("the source has no file for {game}"));
    }
    let made = make(&files)?;
    let id = peanuts::source_id(&loaded.stem);
    let folder = peanuts::read_folder(adb, &t.serial, &t.package, &game, &[])?;
    let before = folder
        .texts
        .get(&format!("sources/{id}/source.tsv"))
        .cloned();
    let out: Vec<peanuts::PushFile> = made
        .iter()
        .map(|m| peanuts::PushFile {
            build: m.build.clone(),
            text: m.text.clone(),
        })
        .collect();
    let to = peanuts::PushTo {
        serial: &t.serial,
        package: &t.package,
        title: &game,
        id: &id,
        name: &loaded.label,
    };
    peanuts::push(
        adb,
        &to,
        &out,
        before.as_deref(),
        now_ms() + t.clock_skew.unwrap_or(0) * 1000,
    )?;
    // read back: every file must be there with the text that was sent
    let check: Vec<String> = made
        .iter()
        .map(|m| format!("sources/{id}/{}.txt", m.build))
        .collect();
    let after = peanuts::read_folder(adb, &t.serial, &t.package, &game, &check)?;
    for m in &made {
        let p = format!("sources/{id}/{}.txt", m.build);
        if !after
            .texts
            .get(&p)
            .is_some_and(|x| peanuts::same_text(x, &m.text))
        {
            return Err(format!("{} did not arrive whole: push again", m.build));
        }
    }
    Ok(made.len())
}

// ---- the game ----

/// What one command to Peanuts came back with.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Said {
    pub ok: bool,
    pub error: Option<String>,
    pub message: Option<String>,
    /// The command is not in this Peanuts build: `game` answers `bad_args` for an action it does not know.
    pub missing: bool,
    /// A start: the copy of the save the game plays on, where the build plays on one.
    pub save_copy: Option<String>,
}

fn said(a: peanuts::Answer, action: &str) -> Said {
    let missing = a.error.as_deref() == Some("unknown_command")
        || (a.error.as_deref() == Some("bad_args")
            && a.message
                .as_deref()
                .is_some_and(|m| m.contains(&format!("not {action}"))));
    Said {
        ok: a.ok == Some(true),
        error: a.error,
        message: a.message,
        missing,
        save_copy: None,
    }
}

fn token() -> String {
    format!("mistel-{}", now_ms())
}

fn sleep(d: Duration) {
    std::thread::sleep(d)
}

/// Wakes the control door, so the app writes its status file (Peanuts writes it only after a command in its process).
pub fn hello(adb: &dyn Adb, t: &Target) -> Result<Said, String> {
    peanuts::command(
        adb,
        &t.serial,
        &t.package,
        &[("cmd", "status")],
        &token(),
        Duration::from_secs(8),
        &sleep,
    )
    .map(|a| said(a, "status"))
}

/// Starts the game as Home's Play does, or ends it as its panel's Stop does (unsaved progress is lost).
pub fn run_game(adb: &dyn Adb, t: &Target, title: &str, start: bool) -> Result<Said, String> {
    peanuts::check_title(title)?;
    if !start {
        let args = [("cmd", "game"), ("do", "stop"), ("confirm", "true")];
        return peanuts::command(
            adb,
            &t.serial,
            &t.package,
            &args,
            &token(),
            adb::LONG,
            &sleep,
        )
        .map(|a| said(a, "stop"));
    }
    let copy = if plays_on_copy(&t.package) {
        Some(save::prepare(adb, t, title)?)
    } else {
        None
    };
    let args = [("cmd", "play"), ("title_id", title)];
    let answer = peanuts::command(
        adb,
        &t.serial,
        &t.package,
        &args,
        &token(),
        adb::LONG,
        &sleep,
    );
    let Some(prepared) = copy else {
        return answer.map(|a| said(a, "play"));
    };
    // the game reads env-<title>.txt as it starts: once it runs, the file is put back as it was
    if answer.as_ref().is_ok_and(|a| a.ok == Some(true)) {
        for _ in 0..60 {
            let st = peanuts::read_status(adb, &t.serial, &t.package)
                .ok()
                .flatten();
            if st.is_some_and(|s| s.game.running && s.game.title_id.as_deref() == Some(title)) {
                break;
            }
            sleep(Duration::from_secs(1));
        }
    }
    let back = save::put_back(adb, t, title, prepared.env_before.as_deref());
    let mut s = said(answer?, "play");
    back?;
    s.save_copy = Some(prepared.copy);
    Ok(s)
}

/// The test build plays a game on the save `DM_SAVE` names in its `env-<title ID>.txt` (GameActivity's test save).
pub fn plays_on_copy(package: &str) -> bool {
    package == "dev.nxnative.android.test.peanuts"
}

/// A copy of the game's save for a start from Mistel: `files/saves-mistel/<title ID>` beside the app's `files/saves`,
/// named in `files/env-<title ID>.txt` until the game runs. The player's save is not touched.
pub mod save {
    use super::adb::{quote, Adb, LONG, SHORT};
    use super::{peanuts, Target};

    pub struct Prepared {
        pub copy: String,
        /// The env file as it was, None where there was none.
        pub env_before: Option<String>,
    }

    fn files(package: &str) -> String {
        format!("/sdcard/Android/data/{package}/files")
    }

    pub fn env_path(package: &str, title: &str) -> String {
        format!("{}/env-{title}.txt", files(package))
    }

    /// The env file's text with `DM_SAVE` set to the copy, its other lines kept.
    pub fn with_copy(before: Option<&str>, copy: &str) -> String {
        let mut out: String = before
            .unwrap_or("")
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with("DM_SAVE="))
            .map(|l| format!("{l}\n"))
            .collect();
        out.push_str(&format!("DM_SAVE={copy}\n"));
        out
    }

    /// Writes the env file (None: removes it), as the shell user first and as the app where that fails, until `check`
    /// prints @@ok on the device.
    fn write_env(
        adb: &dyn Adb,
        t: &Target,
        path: &str,
        text: Option<&str>,
        check: &str,
    ) -> Result<(), String> {
        let tmp = match text {
            Some(body) => Some(peanuts::send(adb, &t.serial, body.as_bytes())?),
            None => None,
        };
        let write = match &tmp {
            Some(tmp) => format!("cp {tmp} {path}.mistel && mv {path}.mistel {path}"),
            None => format!("rm -f {path}"),
        };
        for as_app in [false, true] {
            let wrap = |s: &str| {
                if as_app {
                    format!("run-as {} sh -c {}", t.package, quote(s))
                } else {
                    format!("sh -c {}", quote(s))
                }
            };
            let _ = adb.run(&["-s", &t.serial, "exec-out", &wrap(&write)], None, LONG)?;
            let o = adb.run(&["-s", &t.serial, "exec-out", &wrap(check)], None, SHORT)?;
            if o.text().contains("@@ok") {
                if let Some(tmp) = &tmp {
                    peanuts::drop_tmp(adb, &t.serial, tmp);
                }
                return Ok(());
            }
        }
        if let Some(tmp) = &tmp {
            peanuts::drop_tmp(adb, &t.serial, tmp);
        }
        Err(format!(
            "{path} could not be written: the game would play on the player's own save"
        ))
    }

    /// Copies the save and names the copy in the env file. Nothing starts when this fails.
    pub fn prepare(adb: &dyn Adb, t: &Target, title: &str) -> Result<Prepared, String> {
        peanuts::check_package(&t.package)?;
        peanuts::check_title(title)?;
        let f = files(&t.package);
        let copy = format!("{f}/saves-mistel/{title}");
        let script = format!(
            "rm -rf {copy} && mkdir -p {copy} && if [ -d {f}/saves/{title} ]; then cp -r {f}/saves/{title}/. {copy}/; fi && chmod -R g+w {f}/saves-mistel && echo @@copied"
        );
        let o = adb.run(
            &[
                "-s",
                &t.serial,
                "exec-out",
                &format!("run-as {} sh -c {}", t.package, quote(&script)),
            ],
            None,
            LONG,
        )?;
        if !o.text().contains("@@copied") {
            return Err(format!("the save could not be copied: {}", o.why()));
        }
        let path = env_path(&t.package, title);
        // as the app first: it reads both the files it made and the ones adb made
        let read = format!(
            "[ -f {path} ] && {{ echo @@there; cat {path} 2>/dev/null || echo @@unreadable; }}"
        );
        let mut before = adb
            .run(
                &[
                    "-s",
                    &t.serial,
                    "exec-out",
                    &format!("run-as {} sh -c {}", t.package, quote(&read)),
                ],
                None,
                SHORT,
            )?
            .text();
        if !before.starts_with("@@there") || before.contains("@@unreadable") {
            before = adb
                .run(&["-s", &t.serial, "exec-out", &read], None, SHORT)?
                .text();
        }
        if before.contains("@@unreadable") {
            return Err(format!(
                "{path} cannot be read, so it could not be put back after the start"
            ));
        }
        let env_before = before.strip_prefix("@@there\n").map(str::to_string);
        let check = format!(
            "grep -qx {} {path} && echo @@ok",
            quote(&format!("DM_SAVE={copy}"))
        );
        write_env(
            adb,
            t,
            &path,
            Some(&with_copy(env_before.as_deref(), &copy)),
            &check,
        )?;
        Ok(Prepared { copy, env_before })
    }

    /// Puts the env file back as it was before the start.
    pub fn put_back(
        adb: &dyn Adb,
        t: &Target,
        title: &str,
        before: Option<&str>,
    ) -> Result<(), String> {
        let path = env_path(&t.package, title);
        match before {
            None => write_env(
                adb,
                t,
                &path,
                None,
                &format!("[ ! -e {path} ] && echo @@ok"),
            ),
            Some(text) => {
                let check = match text.lines().find(|l| !l.trim().is_empty()) {
                    Some(l) => format!(
                        "grep -qxF {} {path} && ! grep -q {} {path} && echo @@ok",
                        quote(l),
                        quote("DM_SAVE=.*saves-mistel")
                    ),
                    None => format!("[ -e {path} ] && ! grep -q DM_SAVE {path} && echo @@ok"),
                };
                write_env(adb, t, &path, Some(text), &check)
            }
        }
    }
}

/// A cheat on or off in the running game, by its key. Peanuts' interface for it (see the app README, "Test on a
/// device"): `game` with `do=cheat`, `key` and `value` `on` or `off`, answered by `nxhost_cheat_set`.
pub fn set_cheat(
    adb: &dyn Adb,
    t: &Target,
    title: &str,
    key: &str,
    on: bool,
) -> Result<Said, String> {
    peanuts::check_title(title)?;
    let args = [
        ("cmd", "game"),
        ("do", "cheat"),
        ("title_id", title),
        ("key", key),
        ("value", if on { "on" } else { "off" }),
    ];
    peanuts::command(
        adb,
        &t.serial,
        &t.package,
        &args,
        &token(),
        Duration::from_secs(8),
        &sleep,
    )
    .map(|a| said(a, "cheat"))
}

/// Asks the running game for one `stats` line in its log: the frame rate comes back through the live log.
pub fn ask_stats(adb: &dyn Adb, t: &Target) -> Result<Said, String> {
    let args = [("cmd", "game"), ("do", "ctl"), ("line", "stats")];
    peanuts::command(
        adb,
        &t.serial,
        &t.package,
        &args,
        &token(),
        Duration::from_secs(8),
        &sleep,
    )
    .map(|a| said(a, "ctl"))
}

#[cfg(test)]
mod tests;
