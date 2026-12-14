//! Test on a device: find devices over adb, put a cheat file or a pack's files into Peanuts Native's cheats folder of
//! the game, start and stop the game, and read back what the game does with them.
//!
//! What Peanuts offers a computer is in [`peanuts`]; the live log in [`log`]. Where Peanuts offers nothing (a cheat
//! switched from the computer, monitor values, a crash guard and a save backup on Android), the state says so and the
//! screen shows that instead of a value.

pub mod adb;
#[cfg(test)]
mod fake;
pub mod install;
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

use adb::{Adb, Found, Installed, Link, Reach, MDNS_TIMEOUT, SHORT, TCPIP_PORT};
use peanuts::{GameRun, LibraryRow, SourceInfo};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Where adb is, from the player's choice, Mistel's managed install, and this computer's environment.
pub fn find_adb(chosen: Option<&Path>, managed_dir: Option<&Path>) -> Result<PathBuf, Vec<String>> {
    adb::find(chosen, managed_dir, &|k| std::env::var(k).ok(), &|p| {
        p.is_file()
    })
}

/// Whether `adb_path` points to Mistel's managed platform-tools binary.
pub fn is_managed(adb_path: &Path, managed_dir: Option<&Path>) -> bool {
    let Some(dir) = managed_dir else {
        return false;
    };
    let expected = dir.join(install::adb_exe_name(std::env::consts::OS));
    if cfg!(windows) {
        adb_path
            .to_string_lossy()
            .eq_ignore_ascii_case(&expected.to_string_lossy())
    } else {
        adb_path == expected
    }
}

// ---- devices ----

/// adb itself: where it is, or where it was looked for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdbInfo {
    pub path: Option<String>,
    pub version: Option<String>,
    pub managed: bool,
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

fn is_daemon_error(msg: &str) -> bool {
    let m = msg.to_ascii_lowercase();
    m.contains("daemon")
        || m.contains("cannot connect")
        || m.contains("didn't ack")
        || m.contains("could not read ok from adb server")
        || m.contains("failed to start")
}

pub fn discover(adb: &dyn Adb, path: &Path, seen: &Seen) -> Discovery {
    discover_with(adb, path, false, seen)
}

pub fn discover_with(adb: &dyn Adb, path: &Path, managed: bool, seen: &Seen) -> Discovery {
    let mut d = Discovery {
        adb: AdbInfo {
            path: Some(path.display().to_string()),
            version: adb::version(adb),
            managed,
            ..AdbInfo::default()
        },
        ..Discovery::default()
    };
    let mut devices_res = adb.run(&["devices", "-l"], None, SHORT);
    let should_retry = match &devices_res {
        Ok(o) if !o.ok => is_daemon_error(&o.why()),
        Err(e) => is_daemon_error(e),
        _ => false,
    };
    if should_retry {
        let _ = adb.run(&["start-server"], None, SHORT);
        devices_res = adb.run(&["devices", "-l"], None, SHORT);
    }
    let listed = match devices_res {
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
    if let Ok(o) = adb.run(&["mdns", "services"], None, MDNS_TIMEOUT) {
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

fn check_target_id(s: &str, kind: &str) -> Result<(), String> {
    let ok = !s.is_empty()
        && s.len() < 120
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || ".:-_[]".contains(c));
    if ok {
        Ok(())
    } else {
        Err(format!("{s:?} is not a valid {kind}"))
    }
}

fn host_of(address: &str) -> Option<&str> {
    address.rsplit_once(':').map(|(h, _)| h)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairOutcome {
    pub paired: bool,
    pub connected: bool,
    pub address: Option<String>,
    pub message: String,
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
/// Accepts spaces or hyphens in the 6-digit code, then polls mDNS briefly to auto-connect to `_adb-tls-connect._tcp`.
pub fn pair(adb: &dyn Adb, address: &str, code: &str) -> Result<PairOutcome, String> {
    pair_with_wait(adb, address, code, &sleep)
}

pub fn pair_with_wait(
    adb: &dyn Adb,
    address: &str,
    code: &str,
    wait: &dyn Fn(Duration),
) -> Result<PairOutcome, String> {
    check_address(address)?;
    let clean_code: String = code
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != '-')
        .collect();
    if clean_code.len() != 6 || !clean_code.chars().all(|c| c.is_ascii_digit()) {
        return Err("the pairing code is the six digits the device shows".into());
    }
    let o = adb.run(&["pair", address, &clean_code], None, SHORT)?;
    let t = o.text();
    if !t.to_ascii_lowercase().contains("successfully paired") {
        return Err(if t.trim().is_empty() {
            o.why()
        } else {
            t.trim().to_string()
        });
    }
    let host = host_of(address);
    for attempt in 0..3 {
        if attempt > 0 {
            wait(Duration::from_millis(500));
        }
        if let Ok(mdns) = adb.run(&["mdns", "services"], None, MDNS_TIMEOUT) {
            for svc in adb::parse_mdns(&mdns.text()) {
                if !svc.pairing
                    && host.is_some_and(|h| {
                        host_of(&svc.address).is_some_and(|sh| sh.eq_ignore_ascii_case(h))
                    })
                    && connect(adb, &svc.address).is_ok()
                {
                    return Ok(PairOutcome {
                        paired: true,
                        connected: true,
                        address: Some(svc.address.clone()),
                        message: format!("Paired and connected to {}", svc.address),
                    });
                }
            }
        }
    }
    Ok(PairOutcome {
        paired: true,
        connected: false,
        address: None,
        message: "Paired. Enter the main Wireless debugging IP address and port to connect.".into(),
    })
}

/// Stops and restarts the adb server, clears cached device properties, and runs discovery.
pub fn restart_server(
    adb: &dyn Adb,
    path: &Path,
    managed: bool,
    seen: &Seen,
) -> Result<Discovery, String> {
    let _ = adb.run(&["kill-server"], None, SHORT);
    let o = adb.run(&["start-server"], None, SHORT)?;
    if !o.ok {
        return Err(o.why());
    }
    seen.0.lock().unwrap().clear();
    Ok(discover_with(adb, path, managed, seen))
}

/// Asks adb to reconnect any offline devices and refreshes discovery.
pub fn reconnect_offline(
    adb: &dyn Adb,
    path: &Path,
    managed: bool,
    seen: &Seen,
) -> Result<Discovery, String> {
    let o = adb.run(&["reconnect", "offline"], None, SHORT)?;
    if !o.ok {
        return Err(o.why());
    }
    seen.0.lock().unwrap().clear();
    Ok(discover_with(adb, path, managed, seen))
}

/// Disconnects a wireless adb target and refreshes discovery.
pub fn disconnect(
    adb: &dyn Adb,
    path: &Path,
    managed: bool,
    seen: &Seen,
    address: &str,
) -> Result<Discovery, String> {
    check_target_id(address, "device address")?;
    let o = adb.run(&["disconnect", address], None, SHORT)?;
    if !o.ok {
        return Err(o.why());
    }
    seen.0.lock().unwrap().remove(address);
    Ok(discover_with(adb, path, managed, seen))
}

/// Switches a ready USB device to Wi-Fi debugging (`adb tcpip`) and connects to its WLAN IP.
pub fn enable_wifi(adb: &dyn Adb, serial: &str) -> Result<String, String> {
    enable_wifi_with_wait(adb, serial, &sleep)
}

pub fn enable_wifi_with_wait(
    adb: &dyn Adb,
    serial: &str,
    wait: &dyn Fn(Duration),
) -> Result<String, String> {
    check_target_id(serial, "device serial")?;
    let wlan = adb
        .run(
            &["-s", serial, "shell", "ip", "-4", "addr", "show", "wlan0"],
            None,
            SHORT,
        )
        .ok()
        .filter(|o| o.ok)
        .and_then(|o| adb::parse_ip(&o.text()));
    let ip = match wlan {
        Some(ip) => ip,
        None => adb
            .run(&["-s", serial, "shell", "ip", "route"], None, SHORT)
            .ok()
            .filter(|o| o.ok)
            .and_then(|o| adb::parse_ip(&o.text()))
            .ok_or_else(|| {
                "Could not read the device's Wi-Fi IP address. Connect the device to Wi-Fi first."
                    .to_string()
            })?,
    };
    let port = TCPIP_PORT.to_string();
    let tcpip = adb.run(&["-s", serial, "tcpip", &port], None, SHORT)?;
    if !tcpip.ok {
        return Err(tcpip.why());
    }
    let addr = format!("{ip}:{TCPIP_PORT}");
    wait(Duration::from_millis(600));
    match connect(adb, &addr) {
        Ok(_) => Ok(addr),
        Err(_) => {
            wait(Duration::from_millis(600));
            connect(adb, &addr)?;
            Ok(addr)
        }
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
    /// Where it lies (and the file in the pack): two files of the same name are two sources on the device.
    pub key: String,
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
    l.key = key_of(&r.path.display().to_string(), r.in_pack.as_deref());
    Ok(l)
}

fn key_of(path: &str, in_pack: Option<&str>) -> String {
    match in_pack {
        Some(w) => format!("{path}#{w}"),
        None => path.to_string(),
    }
}

pub fn load_bytes(
    name: &str,
    data: &[u8],
    is_pack: bool,
    in_pack: Option<&str>,
) -> Result<Loaded, String> {
    let key = key_of(name, in_pack);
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
            key,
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
                key,
            })
        }
        None => Ok(Loaded {
            label: name.to_string(),
            stem,
            is_pack: true,
            files,
            modified: 0,
            key,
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
    let source_id = peanuts::source_id(&loaded.stem, &loaded.key);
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

/// Puts the source's files into the game's cheats folder on the device. A copy there that is newer than the file (pushed
/// from elsewhere since) is replaced only with `replace_newer`: else the answer starts with `newer:`. The copies it
/// replaces stay beside the new ones as `.bak`.
pub fn push(
    adb: &dyn Adb,
    req: &StateRequest,
    loaded: &Loaded,
    replace_newer: bool,
) -> Result<usize, String> {
    let t = &req.target;
    peanuts::check_package(&t.package)?;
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
    let id = peanuts::source_id(&loaded.stem, &loaded.key);
    let ours: Vec<String> = made
        .iter()
        .map(|m| format!("sources/{id}/{}.txt", m.build))
        .collect();
    let folder = peanuts::read_folder(adb, &t.serial, &t.package, &game, &ours)?;
    let skew = t.clock_skew.unwrap_or(0);
    if !replace_newer {
        for m in &made {
            let path = format!("sources/{id}/{}.txt", m.build);
            let (Some(f), text) = (folder.file(&path), folder.texts.get(&path)) else {
                continue;
            };
            let differs = text.is_none_or(|x| !peanuts::same_text(x, &m.text));
            if differs && f.mtime - skew >= loaded.modified {
                return Err(format!(
                    "newer: the device has a newer copy of {} than {}",
                    m.build, loaded.label
                ));
            }
        }
    }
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
    let state = peanuts::push(adb, &to, &out, before.as_deref(), now_ms() + skew * 1000)?;
    // read back: every file must be there with the text that was sent, source.tsv too
    let mut check = ours;
    check.push(format!("sources/{id}/source.tsv"));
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
    if !after
        .texts
        .get(&format!("sources/{id}/source.tsv"))
        .is_some_and(|x| peanuts::same_text(x, &state))
    {
        return Err("source.tsv did not arrive whole: push again".into());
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
    /// A start: the save the game plays on, where the build plays on a copy.
    pub save_copy: Option<String>,
    /// A start: the env file could not be put back yet; the next start of the game plays on the copy too until it is.
    pub env_left: Option<String>,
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
        env_left: None,
    }
}

/// A command's id, unique in this app's life: Peanuts' answer is found by it.
fn token() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("mistel-{}-{}-{n}", std::process::id(), now_ms())
}

pub fn sleep(d: Duration) {
    std::thread::sleep(d)
}

/// Wakes the control door, so the app writes its status file (Peanuts writes it only after a command in its process),
/// and puts back what an earlier start from Mistel left in an env file.
pub fn hello(adb: &dyn Adb, t: &Target, journal: &save::Journal) -> Result<Said, String> {
    peanuts::check_package(&t.package)?;
    let back = save::recover_all(adb, t, journal);
    let mut s = peanuts::command(
        adb,
        &t.serial,
        &t.package,
        &[("cmd", "status")],
        &token(),
        Duration::from_secs(8),
        &sleep,
    )
    .map(|a| said(a, "status"))?;
    s.env_left = back.err();
    Ok(s)
}

/// How long a start from Mistel waits for the game to run before it puts the env file back: polls, one a second.
pub const GRACE_POLLS: usize = 180;

/// Starts the game as Home's Play does, or ends it as its panel's Stop does (unsaved progress is lost).
///
/// The game plays on a copy of its save ([`save`]): the test and the developer build both take `DM_SAVE` from
/// `env-<title ID>.txt` (both are `-PnxApp=peanuts` builds, which Peanuts' `GameActivity.testApp()` counts as test apps). The env file that names the copy is put back
/// only once the game is seen running, Peanuts refused the start, or [`GRACE_POLLS`] passed, also when the command
/// itself timed out: a game that starts late must not find the player's own save named. What could not be put back is
/// said in the answer and stays in the journal, which the next start or [`hello`] puts back.
pub fn run_game(
    adb: &dyn Adb,
    t: &Target,
    title: &str,
    start: bool,
    journal: &save::Journal,
    wait: &dyn Fn(Duration),
) -> Result<Said, String> {
    peanuts::check_package(&t.package)?;
    peanuts::check_title(title)?;
    if !start {
        let args = [("cmd", "game"), ("do", "stop"), ("confirm", "true")];
        return peanuts::command(adb, &t.serial, &t.package, &args, &token(), adb::LONG, wait)
            .map(|a| said(a, "stop"));
    }
    let p = save::prepare(adb, t, title, journal)?;
    let id = token();
    let args = [("cmd", "play"), ("title_id", title)];
    let answer = peanuts::command(adb, &t.serial, &t.package, &args, &id, adb::LONG, wait);
    if !p.made {
        // the env file named a save already: it stays as it was, nothing to put back
        let mut s = said(answer?, "play");
        s.save_copy = Some(p.copy);
        return Ok(s);
    }
    let refused = matches!(&answer, Ok(a) if a.ok == Some(false));
    if !refused {
        for _ in 0..GRACE_POLLS {
            if let Ok(Some(st)) = peanuts::read_status(adb, &t.serial, &t.package) {
                if st.game.running && st.game.title_id.as_deref() == Some(title) {
                    break;
                }
                if st.results.iter().any(|a| {
                    a.id.as_deref() == Some(id.as_str()) && !a.pending && a.ok == Some(false)
                }) {
                    break;
                }
            }
            wait(Duration::from_secs(1));
        }
    }
    let back = save::put_back(adb, t, title, p.env_before.as_deref(), journal);
    match (answer, back) {
        (Ok(a), back) => {
            let mut s = said(a, "play");
            s.save_copy = Some(p.copy);
            s.env_left = back.err().map(|e| {
                format!("The env file could not be put back ({e}): the next start of this game plays on the copy too, until Mistel puts it back")
            });
            Ok(s)
        }
        (Err(e), Ok(())) => Err(e),
        (Err(e), Err(b)) => Err(format!("{e}; and the env file could not be put back ({b}): the next start of this game plays on the copy too, until Mistel puts it back")),
    }
}

/// A copy of the game's save for a start from Mistel: `files/saves-mistel/<title ID>` beside the app's `files/saves`,
/// named in `files/env-<title ID>.txt` until the game runs. The player's save is not touched. An env file that names a
/// save already is left as it is, and the game plays on that one.
pub mod save {
    use std::path::PathBuf;

    use super::adb::{quote, Adb, LONG, SHORT};
    use super::{peanuts, Target};

    pub struct Prepared {
        /// The save the game plays on.
        pub copy: String,
        /// The env file as it was, None where there was none.
        pub env_before: Option<String>,
        /// Mistel wrote the env file (false: it named a save already, and stays as it was).
        pub made: bool,
    }

    /// What Mistel has to put back, kept on this computer before the env file on the device changes, so that a crash
    /// or a lost device in between does not leave the copy named for good: one file per device, build and game.
    pub struct Journal(pub PathBuf);

    impl Journal {
        fn file(&self, t: &Target, title: &str) -> PathBuf {
            let serial: String = t
                .serial
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            self.0
                .join(format!("env-{serial}-{}-{title}.txt", t.package))
        }

        /// Keeps the env file as it is now: `absent`, or `there` and its text.
        pub fn keep(&self, t: &Target, title: &str, before: Option<&str>) -> Result<(), String> {
            std::fs::create_dir_all(&self.0)
                .map_err(|e| format!("{} cannot be made: {e}", self.0.display()))?;
            let text = match before {
                None => "absent\n".to_string(),
                Some(b) => format!("there\n{b}"),
            };
            let f = self.file(t, title);
            std::fs::write(&f, text).map_err(|e| format!("{} cannot be written: {e}", f.display()))
        }

        /// The env file to put back for this game, where one is kept.
        pub fn kept(&self, t: &Target, title: &str) -> Option<Option<String>> {
            let text = std::fs::read_to_string(self.file(t, title)).ok()?;
            if text.starts_with("absent\n") {
                Some(None)
            } else {
                text.strip_prefix("there\n").map(|b| Some(b.to_string()))
            }
        }

        pub fn done(&self, t: &Target, title: &str) {
            let _ = std::fs::remove_file(self.file(t, title));
        }

        /// The games of this device and build with something kept.
        pub fn titles(&self, t: &Target) -> Vec<String> {
            let serial: String = t
                .serial
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            let lead = format!("env-{serial}-{}-", t.package);
            let Ok(dir) = std::fs::read_dir(&self.0) else {
                return Vec::new();
            };
            dir.filter_map(|e| e.ok()?.file_name().into_string().ok())
                .filter_map(|n| {
                    n.strip_prefix(&lead)?
                        .strip_suffix(".txt")
                        .map(str::to_string)
                })
                .filter(|title| peanuts::check_title(title).is_ok())
                .collect()
        }
    }

    fn files(package: &str) -> String {
        format!("/sdcard/Android/data/{package}/files")
    }

    pub fn env_path(package: &str, title: &str) -> String {
        format!("{}/env-{title}.txt", files(package))
    }

    fn save_line(l: &str) -> Option<&str> {
        l.trim().strip_prefix("DM_SAVE=").map(str::trim)
    }

    /// The save an env file names, if it does: as Peanuts reads the file, the last `DM_SAVE` line wins, and an empty
    /// one names no folder.
    pub fn named_save(env: Option<&str>) -> Option<String> {
        env?.lines()
            .filter_map(save_line)
            .next_back()
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    }

    /// The env file's text with one `DM_SAVE` line, naming the copy, and its other lines kept. Used only where
    /// [`named_save`] found no save, so a `DM_SAVE` line there names none and goes.
    pub fn with_copy(before: Option<&str>, copy: &str) -> String {
        let mut out: String = before
            .unwrap_or("")
            .lines()
            .filter(|l| !l.trim().is_empty() && save_line(l).is_none())
            .map(|l| format!("{l}\n"))
            .collect();
        out.push_str(&format!("DM_SAVE={copy}\n"));
        out
    }

    /// Writes the env file (None: removes it), as the shell user first and as the app where that fails, until `check`
    /// prints @@ok on the device. The temporary file goes on every way out.
    fn write_env(
        adb: &dyn Adb,
        t: &Target,
        path: &str,
        text: Option<&str>,
        check: &str,
    ) -> Result<(), String> {
        let sent = match text {
            Some(body) => Some(peanuts::send(adb, &t.serial, body.as_bytes())?),
            None => None,
        };
        let write = match &sent {
            Some(s) => format!("cp {} {path}.mistel && mv {path}.mistel {path}", s.path),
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
                return Ok(());
            }
        }
        Err(format!("{path} could not be written"))
    }

    fn read_env(adb: &dyn Adb, t: &Target, path: &str) -> Result<Option<String>, String> {
        // as the app first: it reads both the files it made and the ones adb made
        let read = format!(
            "[ -f {path} ] && {{ echo @@there; cat {path} 2>/dev/null || echo @@unreadable; }}"
        );
        let as_app = format!("run-as {} sh -c {}", t.package, quote(&read));
        let mut before = adb
            .run(&["-s", &t.serial, "exec-out", &as_app], None, SHORT)?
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
        Ok(before.strip_prefix("@@there\n").map(str::to_string))
    }

    /// Copies the save and names the copy in the env file, after the journal keeps the env file as it was. An earlier
    /// start's env file is put back first. Nothing starts when this fails.
    pub fn prepare(
        adb: &dyn Adb,
        t: &Target,
        title: &str,
        journal: &Journal,
    ) -> Result<Prepared, String> {
        peanuts::check_package(&t.package)?;
        peanuts::check_title(title)?;
        // a game that runs may play on the copy a new start would replace
        let o = adb.run(
            &[
                "-s",
                &t.serial,
                "shell",
                &format!("pidof {}:game", t.package),
            ],
            None,
            SHORT,
        )?;
        if o.text()
            .split_whitespace()
            .any(|w| w.parse::<u32>().is_ok())
        {
            return Err("a game runs in Peanuts Native: stop it before a new start".into());
        }
        recover(adb, t, title, journal)?;
        let path = env_path(&t.package, title);
        let env_before = read_env(adb, t, &path)?;
        if let Some(named) = named_save(env_before.as_deref()) {
            return Ok(Prepared {
                copy: named,
                env_before,
                made: false,
            });
        }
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
        journal.keep(t, title, env_before.as_deref())?;
        // exactly one DM_SAVE line, and it is ours
        let check = format!(
            "grep -qx {} {path} && [ \"$(grep -c '^[[:space:]]*DM_SAVE=' {path})\" = 1 ] && echo @@ok",
            quote(&format!("DM_SAVE={copy}"))
        );
        if let Err(e) = write_env(
            adb,
            t,
            &path,
            Some(&with_copy(env_before.as_deref(), &copy)),
            &check,
        ) {
            // it may be written in part: put back what is kept, and keep it where even that fails
            let back = put_back(adb, t, title, env_before.as_deref(), journal);
            return Err(match back {
                Ok(()) => format!(
                    "{e}: the game would play on the player's own save, so it does not start"
                ),
                Err(b) => format!(
                    "{e}, and it could not be put back ({b}): Mistel tries again at its next start"
                ),
            });
        }
        Ok(Prepared {
            copy,
            env_before,
            made: true,
        })
    }

    /// Puts the env file back as it was before the start; the journal forgets it once that is done.
    pub fn put_back(
        adb: &dyn Adb,
        t: &Target,
        title: &str,
        before: Option<&str>,
        journal: &Journal,
    ) -> Result<(), String> {
        let path = env_path(&t.package, title);
        let done = match before {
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
        };
        if done.is_ok() {
            journal.done(t, title);
        }
        done
    }

    /// Puts back an env file a start from Mistel left (a crash, a lost device); Ok(false) when there was none.
    pub fn recover(
        adb: &dyn Adb,
        t: &Target,
        title: &str,
        journal: &Journal,
    ) -> Result<bool, String> {
        match journal.kept(t, title) {
            Some(before) => put_back(adb, t, title, before.as_deref(), journal).map(|()| true),
            None => Ok(false),
        }
    }

    /// [`recover`] for every game of this device and build.
    pub fn recover_all(adb: &dyn Adb, t: &Target, journal: &Journal) -> Result<(), String> {
        let mut left = Vec::new();
        for title in journal.titles(t) {
            if let Err(e) = recover(adb, t, &title, journal) {
                left.push(format!("{title}: {e}"));
            }
        }
        if left.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "env files Mistel could not put back yet: {}",
                left.join("; ")
            ))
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
