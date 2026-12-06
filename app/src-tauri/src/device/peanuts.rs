//! What Peanuts Native offers a computer over adb, read and written the way Peanuts itself does.
//!
//! - Its control door (`peanuts/docs/CONTROL.md` in Peanuts Native): `am start -n <package>/dev.peanuts.ctl.Command -e cmd ...`, with
//!   the answers and the state of the app in `/sdcard/Android/data/<package>/files/ctl/status.json`.
//! - A game's cheats folder, `files/cheats/<title ID>/` in the app's own storage (`CheatsUi.folder`), reached with `run-as`, so only
//!   on a test or developer build: the merged `<build ID>.txt` and `<build ID>.enabled` a start writes and the host keeps, and the
//!   player's sources in `sources/<id>/` (`<build ID>.txt` per build and `source.tsv`), one of which is Mistel's.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use mncf::signature::sha256_hex;
use serde::Serialize;
use serde_json::Value;

use super::adb::{quote, Adb, Out, LONG, SHORT};

/// The activity of Peanuts' control door.
pub const COMMAND: &str = "dev.peanuts.ctl.Command";

/// Whether a value is safe to put into a path on the device without quoting.
fn plain(s: &str, extra: &[char]) -> bool {
    !s.is_empty()
        && s.len() <= 120
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || extra.contains(&c))
}

/// Only the Peanuts Native test and developer builds get commands, `run-as` and files; the release build and every
/// other build get nothing, whatever a caller asks.
pub fn check_package(p: &str) -> Result<(), String> {
    if super::adb::allowed(p) {
        Ok(())
    } else if p == super::adb::RELEASE_BUILD {
        Err("Mistel sends nothing to the release build of Peanuts Native".into())
    } else {
        Err(format!(
            "{p:?} is not the Peanuts Native test or developer build"
        ))
    }
}

pub fn check_title(t: &str) -> Result<(), String> {
    if t.len() == 16 && t.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(format!("{t:?} is no title ID (16 hexadecimal digits)"))
    }
}

/// A source folder's name as Peanuts makes them (letters, digits, '.', '-' and '_', not starting with '.'): the file's
/// name and six digits of the SHA-256 of `key`, where it lies, so `a/x.mncf` and `b/x.mncf` are two sources.
pub fn source_id(stem: &str, key: &str) -> String {
    format!("{}-{}", name_id(stem), &sha256_hex(key.as_bytes())[..6])
}

fn name_id(stem: &str) -> String {
    let mut id: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    id = id.trim_start_matches('.').chars().take(52).collect();
    format!("mistel-{}", if id.is_empty() { "cheats" } else { &id })
}

// ---- status.json ----

/// The game that runs, from the game's own run record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameRun {
    pub running: bool,
    pub title_id: Option<String>,
    pub name: Option<String>,
    /// When it started, ms on the device's clock.
    pub since: Option<i64>,
    /// The last state the game wrote, when it no longer runs.
    pub ended_as: Option<String>,
}

/// One game of the app's library.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRow {
    pub title_id: String,
    pub name: Option<String>,
    /// `ready`, `build`, `building`, `queued`, `not_in_app`.
    pub state: Option<String>,
    pub pack: Option<String>,
}

/// The answer to one command.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub id: Option<String>,
    pub ok: Option<bool>,
    pub pending: bool,
    pub error: Option<String>,
    pub message: Option<String>,
    pub data: Value,
}

/// What `status.json` says.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// When the app wrote it, ms on the device's clock.
    pub written: Option<i64>,
    pub version: Option<String>,
    pub game: GameRun,
    pub library: Vec<LibraryRow>,
    #[serde(skip)]
    pub results: Vec<Answer>,
}

fn s(v: &Value, k: &str) -> Option<String> {
    match v.get(k) {
        Some(Value::String(x)) if !x.is_empty() => Some(x.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

fn answer(v: &Value) -> Answer {
    Answer {
        id: s(v, "id"),
        ok: v.get("ok").and_then(Value::as_bool),
        pending: v.get("pending").and_then(Value::as_bool).unwrap_or(false),
        error: s(v, "error"),
        message: s(v, "message"),
        data: v.get("data").cloned().unwrap_or(Value::Null),
    }
}

pub fn parse_status(text: &str) -> Result<Status, String> {
    let v: Value =
        serde_json::from_str(text).map_err(|e| format!("status.json cannot be read: {e}"))?;
    let game = v.get("game").cloned().unwrap_or(Value::Null);
    let mut results: Vec<Answer> = v
        .get("results")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(answer).collect())
        .unwrap_or_default();
    if let Some(last) = v.get("last_result").filter(|l| l.is_object()) {
        let a = answer(last);
        if results.first().map(|r| r.id.clone()) != Some(a.id.clone()) {
            results.insert(0, a);
        } else {
            results[0] = a;
        }
    }
    Ok(Status {
        written: v.get("written").and_then(Value::as_i64),
        version: v.get("app").and_then(|a| s(a, "version")),
        game: GameRun {
            running: game
                .get("running")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            title_id: s(&game, "title_id").map(|t| t.to_uppercase()),
            name: s(&game, "name"),
            since: game.get("since").and_then(Value::as_i64),
            ended_as: s(&game, "ended_as"),
        },
        library: v
            .get("library")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(|r| {
                        Some(LibraryRow {
                            title_id: s(r, "title_id")?.to_uppercase(),
                            name: s(r, "name"),
                            state: s(r, "state"),
                            pack: s(r, "pack"),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        results,
    })
}

pub fn status_path(package: &str) -> String {
    format!("/sdcard/Android/data/{package}/files/ctl/status.json")
}

/// Reads status.json; None when the app has written none yet (no command reached it in this app process). The file
/// belongs to the app (mode 0660 on an AYN Thor with Android 13), so it is read as the app; plain `cat` where that fails.
pub fn read_status(adb: &dyn Adb, serial: &str, package: &str) -> Result<Option<Status>, String> {
    check_package(package)?;
    let path = status_path(package);
    let line = format!("run-as {package} cat {path} 2>/dev/null || cat {path} 2>/dev/null");
    let o = adb.run(&["-s", serial, "exec-out", &line], None, SHORT)?;
    if !o.ok {
        return Err(o.why());
    }
    let t = o.text();
    if t.trim().is_empty() {
        return Ok(None);
    }
    parse_status(&t).map(Some)
}

/// The shell line of one command: arguments as `-e key value`, each value quoted.
pub fn command_line(package: &str, args: &[(&str, &str)], id: &str) -> String {
    let mut line = format!("am start -n {package}/{COMMAND}");
    for (k, v) in args.iter().chain(std::iter::once(&("id", id))) {
        line.push_str(&format!(" -e {k} {}", quote(v)));
    }
    line
}

/// Sends one command and waits for its answer in status.json (until it is not pending), at most `limit`.
pub fn command(
    adb: &dyn Adb,
    serial: &str,
    package: &str,
    args: &[(&str, &str)],
    id: &str,
    limit: Duration,
    wait: &dyn Fn(Duration),
) -> Result<Answer, String> {
    check_package(package)?;
    let o = adb.run(
        &["-s", serial, "shell", &command_line(package, args, id)],
        None,
        SHORT,
    )?;
    let said = o.text();
    if !o.ok || said.contains("Error:") || said.contains("SecurityException") {
        return Err(format!("Peanuts did not take the command: {}", o.why()));
    }
    let step = Duration::from_millis(250);
    let mut waited = Duration::ZERO;
    loop {
        if let Some(st) = read_status(adb, serial, package)? {
            if let Some(a) = st.results.iter().find(|a| a.id.as_deref() == Some(id)) {
                if !a.pending {
                    return Ok(a.clone());
                }
            }
        }
        if waited >= limit {
            return Err(format!(
                "Peanuts did not answer within {} s",
                limit.as_secs()
            ));
        }
        wait(step);
        waited += step;
    }
}

// ---- the cheats folder ----

/// One file of the cheats folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    /// Relative to the game's cheats folder, as `sources/mistel-x/1122334455667788.txt`.
    pub path: String,
    pub size: u64,
    /// Seconds since 1970 on the device's clock.
    pub mtime: i64,
}

/// A game's cheats folder as one listing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folder {
    pub exists: bool,
    /// The device's clock while it was read.
    pub now: Option<i64>,
    pub files: Vec<FileInfo>,
    /// The small files read whole: `.enabled`, each `source.tsv`, the merged file of the build and Mistel's own files.
    pub texts: HashMap<String, String>,
}

/// The shell line that lists a game's cheats folder (run as the app: `run-as`). `extra` are more files to read whole.
pub fn listing(title: &str, extra: &[String]) -> String {
    let mut reads = String::from("*.enabled sources/*/source.tsv");
    for e in extra {
        reads.push(' ');
        reads.push_str(e);
    }
    format!(
        "cd files/cheats/{title} 2>/dev/null || {{ echo @@none; exit 0; }}; echo \"@@now $(date +%s)\"; \
find . -maxdepth 3 -type f -exec stat -c \"%n|%s|%Y\" {{}} +; \
for f in {reads}; do [ -f \"$f\" ] && {{ echo \"@@file $f\"; cat \"$f\"; echo; echo @@end; }}; done"
    )
}

pub fn parse_listing(text: &str) -> Folder {
    let mut f = Folder {
        exists: true,
        ..Folder::default()
    };
    let mut open: Option<(String, Vec<&str>)> = None;
    for line in text.lines() {
        if line == "@@end" {
            if let Some((name, lines)) = open.take() {
                // the listing's echo ends each file with one line end: the lines joined are the file
                f.texts.insert(name, lines.join("\n"));
            }
            continue;
        }
        if let Some((_, lines)) = open.as_mut() {
            lines.push(line);
            continue;
        }
        if line == "@@none" {
            f.exists = false;
        } else if let Some(n) = line.strip_prefix("@@now ") {
            f.now = n.trim().parse().ok();
        } else if let Some(n) = line.strip_prefix("@@file ") {
            open = Some((n.to_string(), Vec::new()));
        } else if let Some(rest) = line.strip_prefix("./") {
            let mut p = rest.rsplitn(3, '|');
            let (Some(mtime), Some(size), Some(path)) = (p.next(), p.next(), p.next()) else {
                continue;
            };
            if let (Ok(size), Ok(mtime)) = (size.parse(), mtime.parse()) {
                f.files.push(FileInfo {
                    path: path.to_string(),
                    size,
                    mtime,
                });
            }
        }
    }
    f
}

pub fn read_folder(
    adb: &dyn Adb,
    serial: &str,
    package: &str,
    title: &str,
    extra: &[String],
) -> Result<Folder, String> {
    check_package(package)?;
    check_title(title)?;
    let line = format!("run-as {package} sh -c {}", quote(&listing(title, extra)));
    let o = adb.run(&["-s", serial, "exec-out", &line], None, SHORT)?;
    let t = o.text();
    if !o.ok || t.contains("run-as:") {
        return Err(format!(
            "the app's folders cannot be read: {}",
            if t.contains("run-as:") {
                t.trim().to_string()
            } else {
                o.why()
            }
        ));
    }
    Ok(parse_listing(&t))
}

/// The state lines of a source (`source.tsv`): key, tab, value.
pub fn parse_state(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| l.split_once('\t'))
        .filter(|(k, _)| !k.is_empty())
        .map(|(k, v)| (k.to_string(), v.trim().to_string()))
        .collect()
}

/// The order Peanuts keeps: name, from, added, enabled, then whatever else was there.
pub fn write_state(m: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    let first = ["name", "from", "added", "enabled"];
    for k in first.iter().filter(|k| m.contains_key(**k)) {
        out.push_str(&format!(
            "{k}\t{}\n",
            m[*k].replace(['\t', '\r', '\n'], " ")
        ));
    }
    for (k, v) in m.iter().filter(|(k, _)| !first.contains(&k.as_str())) {
        out.push_str(&format!("{k}\t{}\n", v.replace(['\t', '\r', '\n'], " ")));
    }
    out
}

/// One of the player's sources in Peanuts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// When it was added, ms on the device's clock.
    pub added: Option<i64>,
    /// Its files by build ID, with their time (s, device clock).
    pub builds: Vec<(String, i64)>,
}

impl Folder {
    /// The player's sources (Peanuts' own `.app` left out), in the order Peanuts merges them.
    pub fn sources(&self) -> Vec<SourceInfo> {
        let mut by: BTreeMap<String, SourceInfo> = BTreeMap::new();
        for f in &self.files {
            let parts: Vec<&str> = f.path.split('/').collect();
            if parts.len() != 3 || parts[0] != "sources" || parts[1].starts_with('.') {
                continue;
            }
            let id = parts[1].to_string();
            let e = by.entry(id.clone()).or_insert_with(|| {
                let st = self
                    .texts
                    .get(&format!("sources/{id}/source.tsv"))
                    .map(|t| parse_state(t))
                    .unwrap_or_default();
                SourceInfo {
                    id: id.clone(),
                    name: st.get("name").cloned().unwrap_or_else(|| id.clone()),
                    enabled: st.get("enabled").map(String::as_str) != Some("0"),
                    added: st.get("added").and_then(|a| a.parse().ok()),
                    builds: Vec::new(),
                }
            });
            if let Some(b) = build_of(parts[2], ".txt") {
                e.builds.push((b, f.mtime));
            }
        }
        let mut v: Vec<SourceInfo> = by.into_values().collect();
        v.sort_by(|a, b| {
            a.added
                .unwrap_or(0)
                .cmp(&b.added.unwrap_or(0))
                .then_with(|| a.id.to_lowercase().cmp(&b.id.to_lowercase()))
        });
        v
    }

    /// The builds a start wrote a merged file for, newest first.
    pub fn merged_builds(&self) -> Vec<String> {
        let mut v: Vec<(&FileInfo, String)> = self
            .files
            .iter()
            .filter(|f| !f.path.contains('/'))
            .filter_map(|f| build_of(&f.path, ".txt").map(|b| (f, b)))
            .collect();
        v.sort_by_key(|a| std::cmp::Reverse(a.0.mtime));
        v.into_iter().map(|(_, b)| b).collect()
    }

    /// The keys in `<build>.enabled`: the cheats that are on (masters are not listed: they always are).
    pub fn enabled(&self, build: &str) -> Option<Vec<String>> {
        self.texts.get(&format!("{build}.enabled")).map(|t| {
            t.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(String::from)
                .collect()
        })
    }

    pub fn file(&self, path: &str) -> Option<&FileInfo> {
        self.files.iter().find(|f| f.path == path)
    }
}

/// `1122334455667788` from `1122334455667788.txt` (any case), else None.
pub fn build_of(name: &str, ext: &str) -> Option<String> {
    let stem = name.strip_suffix(ext)?;
    (stem.len() == 16 && stem.chars().all(|c| c.is_ascii_hexdigit())).then(|| stem.to_uppercase())
}

/// The host's key of every entry of a merged file that the player can switch, in file order: its name, `Name #2` for a
/// second entry of the same name (hle_cheats.c cheat_key). Masters, section markers and entries without code are not.
pub fn keys_of(merged: &str) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::new();
    let Ok(entries) = mncf::atmosphere::parse(merged, None) else {
        return out;
    };
    for e in entries {
        if e.master || e.words.is_empty() {
            continue;
        }
        let n = seen.entry(e.name.clone()).or_insert(0);
        *n += 1;
        out.push(if *n == 1 {
            e.name.clone()
        } else {
            format!("{} #{}", e.name, n)
        });
    }
    out
}

/// The key of Mistel's entry `name` in the merged file: the name itself, or the name Peanuts gave it where an earlier
/// source had that name already, `Name (Source)` or `Name (Source 2)` (CheatSources.merge).
pub fn device_key(keys: &[String], name: &str, source: &str) -> Option<String> {
    let own = format!("{name} ({source}");
    keys.iter()
        .find(|k| k.starts_with(&own) && k.ends_with(')'))
        .or_else(|| keys.iter().find(|k| *k == name))
        .cloned()
}

/// Peanuts' way of telling two copies of a cheat file apart: line ends and the blank start and end aside.
pub fn same_text(a: &str, b: &str) -> bool {
    a.replace("\r\n", "\n").trim() == b.replace("\r\n", "\n").trim()
}

// ---- writing ----

/// A file in the shell's own temporary folder, removed from the device when this goes, on every way out.
pub struct Sent<'a> {
    adb: &'a dyn Adb,
    serial: &'a str,
    pub path: String,
}

impl Drop for Sent<'_> {
    fn drop(&mut self) {
        let _ = self.adb.run(
            &[
                "-s",
                self.serial,
                "exec-out",
                &format!("rm -f {}", self.path),
            ],
            None,
            SHORT,
        );
    }
}

/// Puts bytes into a new file in the shell's own temporary folder and checks them there by SHA-256.
///
/// `adb exec-in` with one plain command, because `adb shell` loses the last bytes of its input on Windows (seen with an
/// AYN Thor: 54,256 of 54,272 bytes arrived), and a longer command after `exec-in` may be cut off when adb closes.
pub fn send<'a>(adb: &'a dyn Adb, serial: &'a str, data: &[u8]) -> Result<Sent<'a>, String> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let sent = Sent {
        adb,
        serial,
        path: format!("/data/local/tmp/mistel-{}-{n}", std::process::id()),
    };
    let o = adb.run(
        &["-s", serial, "exec-in", &format!("cat > {}", sent.path)],
        Some(data),
        LONG,
    )?;
    if !o.ok {
        return Err(format!("the file was not sent: {}", o.why()));
    }
    let o = adb.run(
        &[
            "-s",
            serial,
            "exec-out",
            &format!("sha256sum {}", sent.path),
        ],
        None,
        SHORT,
    )?;
    if o.text().split_whitespace().next() == Some(sha256_hex(data).as_str()) {
        Ok(sent)
    } else {
        Err("the file did not arrive whole on the device".into())
    }
}

/// Writes one file into the app's storage: sent and checked ([`send`]), then copied in as the app (`run-as`) and
/// renamed over the old one, so a reader never sees half a file. With `keep_old`, a file that is there and differs is
/// kept beside it as `<name>.bak` (Peanuts reads only `<build ID>.txt`).
pub fn write_file(
    adb: &dyn Adb,
    serial: &str,
    package: &str,
    dir: &str,
    name: &str,
    data: &[u8],
    keep_old: bool,
) -> Result<(), String> {
    check_package(package)?;
    if !dir
        .split('/')
        .all(|p| plain(p, &['.', '-', '_']) && p != "..")
        || !plain(name, &['.', '-', '_'])
    {
        return Err(format!("{dir}/{name} is no path Mistel writes"));
    }
    let sent = send(adb, serial, data).map_err(|e| format!("{name} was not written: {e}"))?;
    let tmp = &sent.path;
    let keep = if keep_old {
        format!("if [ -f {dir}/{name} ] && ! cmp -s {tmp} {dir}/{name}; then cp {dir}/{name} {dir}/{name}.bak; fi && ")
    } else {
        String::new()
    };
    let script = format!("mkdir -p {dir} && {keep}cp {tmp} {dir}/{name}.mistel && mv {dir}/{name}.mistel {dir}/{name} && echo @@written");
    let line = format!("run-as {package} sh -c {}", quote(&script));
    let o: Out = adb.run(&["-s", serial, "exec-out", &line], None, LONG)?;
    if o.ok && o.text().contains("@@written") {
        Ok(())
    } else {
        Err(format!("{name} was not written: {}", o.why()))
    }
}

/// One file of a push: `<build ID>.txt` and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushFile {
    pub build: String,
    pub text: String,
}

/// Where a push goes: the device, the app, the game and the source's folder name and name.
#[derive(Debug, Clone, Copy)]
pub struct PushTo<'a> {
    pub serial: &'a str,
    pub package: &'a str,
    pub title: &'a str,
    pub id: &'a str,
    pub name: &'a str,
}

/// Puts Mistel's source into the game's cheats folder: each build's file (the one it replaces kept as `.bak`), then
/// `source.tsv`, which makes it a source. A source that is there already keeps when it was added (Peanuts merges the
/// sources in that order) and whether the player switched it off. Returns the `source.tsv` it wrote.
pub fn push(
    adb: &dyn Adb,
    to: &PushTo,
    files: &[PushFile],
    state_before: Option<&str>,
    now_ms: i64,
) -> Result<String, String> {
    let PushTo {
        serial,
        package,
        title,
        id,
        name,
    } = *to;
    check_title(title)?;
    if files.is_empty() {
        return Err("the cheat file has no build Peanuts can read".into());
    }
    let dir = format!("files/cheats/{}/sources/{id}", title.to_uppercase());
    for f in files {
        check_title(&f.build).map_err(|_| format!("{:?} is no build ID", f.build))?;
        write_file(
            adb,
            serial,
            package,
            &dir,
            &format!("{}.txt", f.build.to_uppercase()),
            f.text.replace("\r\n", "\n").as_bytes(),
            true,
        )?;
    }
    let mut st = state_before.map(parse_state).unwrap_or_default();
    st.insert("name".into(), name.into());
    st.entry("from".into()).or_insert_with(|| "file".into());
    st.entry("added".into())
        .or_insert_with(|| now_ms.to_string());
    st.entry("enabled".into()).or_insert_with(|| "1".into());
    let text = write_state(&st);
    write_file(
        adb,
        serial,
        package,
        &dir,
        "source.tsv",
        text.as_bytes(),
        false,
    )?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::fake::Fake;

    fn to<'a>(package: &'a str, title: &'a str, id: &'a str, name: &'a str) -> PushTo<'a> {
        PushTo {
            serial: "T1",
            package,
            title,
            id,
            name,
        }
    }

    // Made up: the title, build IDs, names, times and paths.
    const STATUS: &str = r#"{"schema":1,"written":1765000123456,"seq":7,
      "app":{"package":"dev.nxnative.android.test.peanuts","version":"0.1.11-test"},
      "game":{"running":true,"title_id":"0100000000abc000","name":"Lumen Drift","pid":4242,"since":1765000100000,"log":"logs/x.log"},
      "library":[{"title_id":"0100000000ABC000","name":"Lumen Drift","state":"ready","pack":"/sdcard/Peanuts/packs/lumen"},{"title_id":"0100000000DEF000","state":"build"}],
      "last_result":{"id":"m2","cmd":"game","ok":false,"pending":false,"error":"bad_args","message":"do is fps_cap, console_mode here, not cheat","time":1},
      "results":[{"id":"m2","ok":false},{"id":"m1","cmd":"status","ok":true,"pending":false,"data":null}]}"#;

    #[test]
    fn status_json_is_read() {
        let s = parse_status(STATUS).unwrap();
        assert_eq!(s.written, Some(1765000123456));
        assert_eq!(s.version.as_deref(), Some("0.1.11-test"));
        assert!(s.game.running);
        assert_eq!(s.game.title_id.as_deref(), Some("0100000000ABC000"));
        assert_eq!(s.library.len(), 2);
        assert_eq!(
            s.library[0].pack.as_deref(),
            Some("/sdcard/Peanuts/packs/lumen")
        );
        assert_eq!(s.results.len(), 2);
        assert_eq!(s.results[0].error.as_deref(), Some("bad_args"));
        assert_eq!(s.results[1].ok, Some(true));
        assert!(parse_status("{not json").is_err());
    }

    #[test]
    fn a_command_waits_for_its_answer() {
        let pending = STATUS.replace(
            r#""last_result":{"id":"m2","cmd":"game","ok":false,"pending":false"#,
            r#""last_result":{"id":"m3","cmd":"play","ok":null,"pending":true"#,
        );
        let fake = Fake::new(vec![
            (vec!["am start"], "Starting: Intent { cmp=x }\n"),
            (vec!["status.json"], &pending),
        ]);
        let r = command(
            &fake,
            "T1",
            "dev.nxnative.android.test.peanuts",
            &[("cmd", "play"), ("title_id", "0100000000ABC000")],
            "m3",
            Duration::from_secs(1),
            &|_| {},
        );
        assert!(r.unwrap_err().contains("did not answer"));
        let calls = fake.calls.lock().unwrap();
        assert_eq!(calls[0].0, "-s T1 shell am start -n dev.nxnative.android.test.peanuts/dev.peanuts.ctl.Command -e cmd 'play' -e title_id '0100000000ABC000' -e id 'm3'");
        // one read a quarter second for the second it may wait, and the first
        assert_eq!(
            calls.iter().filter(|c| c.0.contains("status.json")).count(),
            5
        );
        drop(calls);
        let fake = Fake::new(vec![
            (vec!["am start"], "Starting\n"),
            (vec!["status.json"], STATUS),
        ]);
        let a = command(
            &fake,
            "T1",
            "dev.nxnative.android.test.peanuts",
            &[("cmd", "status")],
            "m1",
            Duration::from_secs(1),
            &|_| {},
        )
        .unwrap();
        assert_eq!(a.ok, Some(true));
    }

    #[test]
    fn a_refused_start_is_an_error() {
        let fake = Fake::new(vec![(
            vec!["am start"],
            "Error: Activity class {x} does not exist.\n",
        )]);
        let r = command(
            &fake,
            "T1",
            "dev.nxnative.android.test.peanuts",
            &[("cmd", "status")],
            "m1",
            Duration::from_secs(1),
            &|_| {},
        );
        assert!(r
            .unwrap_err()
            .starts_with("Peanuts did not take the command"));
    }

    #[test]
    fn values_are_quoted_and_paths_checked() {
        let l = command_line(
            "dev.nxnative.android.test.peanuts",
            &[("key", "Link's bow; rm -rf /")],
            "x",
        );
        assert!(l.ends_with("-e key 'Link'\\''s bow; rm -rf /' -e id 'x'"));
        assert!(check_package("dev.x; reboot").is_err());
        assert!(check_title("0100000000ABC000").is_ok());
        assert!(check_title("../../etc/passwd").is_err());
        assert_eq!(
            source_id("Lumen Drift (v5)", "lumen-drift.mncf"),
            "mistel-Lumen-Drift--v5--be365f"
        );
        assert_eq!(
            source_id("..hidden", "lumen-drift.mncf"),
            "mistel-hidden-be365f"
        );
        assert_ne!(source_id("x", "one/x.mncf"), source_id("x", "two/x.mncf"));
    }

    const LISTING: &str = "@@now 1765000200\n\
./1122334455667788.txt|412|1765000100\n\
./1122334455667788.enabled|31|1765000150\n\
./A1B2C3D4E5F60718.txt|300|1764000000\n\
./sources/.app.tsv|10|1764000000\n\
./sources/Community/source.tsv|60|1764500000\n\
./sources/Community/1122334455667788.txt|200|1764500000\n\
./sources/mistel-lumen-drift/source.tsv|70|1765000000\n\
./sources/mistel-lumen-drift/1122334455667788.txt|180|1765000000\n\
./sources/mistel-lumen-drift/A1B2C3D4E5F60718.txt|170|1765000000\n\
@@file 1122334455667788.enabled\nCoins never run out\nRun speed (lumen-drift.mncf)\n\n@@end\n\
@@file sources/Community/source.tsv\nname\tCommunity\nfrom\tzip\nadded\t1764500000000\nenabled\t1\n\n@@end\n\
@@file sources/mistel-lumen-drift/source.tsv\nname\tlumen-drift.mncf\nfrom\tfile\nadded\t1765000000000\nenabled\t0\n\n@@end\n\
@@file sources/mistel-lumen-drift/1122334455667788.txt\n[Coins never run out]\n04000000 01A2B3C0 0000270F\n@@end\n";

    #[test]
    fn the_cheats_folder_is_read() {
        let f = parse_listing(LISTING);
        assert!(f.exists);
        assert_eq!(f.now, Some(1765000200));
        assert_eq!(f.files.len(), 9);
        assert_eq!(
            f.merged_builds(),
            vec!["1122334455667788", "A1B2C3D4E5F60718"]
        );
        assert_eq!(
            f.enabled("1122334455667788").unwrap(),
            vec!["Coins never run out", "Run speed (lumen-drift.mncf)"]
        );
        assert_eq!(f.enabled("A1B2C3D4E5F60718"), None);
        let s = f.sources();
        assert_eq!(
            s.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(),
            vec!["Community", "mistel-lumen-drift"]
        );
        assert!(!s[1].enabled);
        assert_eq!(s[1].builds.len(), 2);
        assert_eq!(s[1].added, Some(1765000000000));
        // a file without a final line end keeps its last line
        assert_eq!(
            f.texts["sources/mistel-lumen-drift/1122334455667788.txt"],
            "[Coins never run out]\n04000000 01A2B3C0 0000270F"
        );
        assert!(!parse_listing("@@none\n").exists);
    }

    #[test]
    fn listing_runs_as_the_app_and_names_the_extra_files() {
        let fake = Fake::new(vec![(vec!["run-as"], LISTING)]);
        let f = read_folder(
            &fake,
            "T1",
            "dev.nxnative.android.test.peanuts",
            "0100000000ABC000",
            &["1122334455667788.txt".into()],
        )
        .unwrap();
        assert_eq!(f.files.len(), 9);
        let call = &fake.calls.lock().unwrap()[0].0;
        assert!(call.starts_with("-s T1 exec-out run-as dev.nxnative.android.test.peanuts sh -c 'cd files/cheats/0100000000ABC000"));
        assert!(call.contains("sources/*/source.tsv 1122334455667788.txt;"));
        // a developer build installed without its debuggable flag
        let refused = Fake::new(vec![(
            vec!["run-as"],
            "run-as: package not debuggable: dev.nxnative.android.peanutsdev\n",
        )]);
        assert!(read_folder(
            &refused,
            "T1",
            "dev.nxnative.android.peanutsdev",
            "0100000000ABC000",
            &[]
        )
        .unwrap_err()
        .contains("not debuggable"));
    }

    #[test]
    fn keys_follow_the_host() {
        let merged = "{Master}\n580F0000 01A2B3C0\n\n[Coins never run out]\n04000000 01A2B3C0 0000270F\n\n[--SectionStart:Items--]\n\n\
[Coins never run out]\n04000000 01A2B3C4 0000270F\n\n[Run speed (lumen-drift.mncf)]\n04000000 01A2B3C8 40000000\n";
        let k = keys_of(merged);
        assert_eq!(
            k,
            vec![
                "Coins never run out",
                "Coins never run out #2",
                "Run speed (lumen-drift.mncf)"
            ]
        );
        assert_eq!(
            device_key(&k, "Run speed", "lumen-drift.mncf").as_deref(),
            Some("Run speed (lumen-drift.mncf)")
        );
        assert_eq!(
            device_key(&k, "Coins never run out", "lumen-drift.mncf").as_deref(),
            Some("Coins never run out")
        );
        assert_eq!(device_key(&k, "Moon jump", "lumen-drift.mncf"), None);
        assert!(same_text(
            "[A]\r\n04000000 0 1\r\n\r\n",
            "\n[A]\n04000000 0 1"
        ));
    }

    #[test]
    fn push_writes_each_build_then_the_source() {
        let fake = Fake::device(vec![]);
        let files = vec![PushFile {
            build: "1122334455667788".into(),
            text: "[A]\r\n04000000 0 1\r\n".into(),
        }];
        let before = "name\told name\nfrom\tfile\nadded\t1764000000000\nenabled\t0\n";
        let at = to(
            "dev.nxnative.android.test.peanuts",
            "0100000000abc000",
            "mistel-lumen-drift",
            "lumen-drift.mncf",
        );
        push(&fake, &at, &files, Some(before), 1765000000000).unwrap();
        // each file: sent into the temporary folder, checked there, copied in as the app, the temporary file removed
        let lines = fake.lines();
        assert_eq!(lines.len(), 8);
        assert!(lines[0].starts_with("-s T1 exec-in cat > /data/local/tmp/mistel-"));
        assert!(lines[1].starts_with("-s T1 exec-out sha256sum /data/local/tmp/mistel-"));
        let dir = "files/cheats/0100000000ABC000/sources/mistel-lumen-drift";
        assert!(lines[2].starts_with(
            "-s T1 exec-out run-as dev.nxnative.android.test.peanuts sh -c 'mkdir -p"
        ));
        assert!(lines[2].contains(&format!(
            "{dir}/1122334455667788.txt.mistel && mv {dir}/1122334455667788.txt.mistel {dir}/1122334455667788.txt && echo @@written"
        )));
        assert!(lines[3].contains("rm -f /data/local/tmp/mistel-"));
        let inputs = fake.inputs();
        assert_eq!(inputs[0], "[A]\n04000000 0 1\n");
        // kept: when it was added and the player's off; new: the name
        assert_eq!(
            inputs[1],
            "name\tlumen-drift.mncf\nfrom\tfile\nadded\t1764000000000\nenabled\t0\n"
        );
        let fresh = Fake::device(vec![]);
        push(
            &fresh,
            &to(
                "dev.nxnative.android.test.peanuts",
                "0100000000ABC000",
                "mistel-x",
                "x.mncf",
            ),
            &files,
            None,
            42,
        )
        .unwrap();
        assert_eq!(
            fresh.inputs()[1],
            "name\tx.mncf\nfrom\tfile\nadded\t42\nenabled\t1\n"
        );
    }

    #[test]
    fn push_refuses_what_it_should_not_write() {
        let fake = Fake::device(vec![]);
        let f = vec![PushFile {
            build: "1122334455667788".into(),
            text: "x".into(),
        }];
        assert!(push(
            &fake,
            &to(
                "dev.nxnative.android.test.peanuts",
                "0100000000ABC000",
                "../evil",
                "n"
            ),
            &f,
            None,
            0
        )
        .is_err());
        assert!(push(
            &fake,
            &to(
                "dev.nxnative.android.test.peanuts",
                "0100000000ABC000",
                "mistel-x",
                "n"
            ),
            &[],
            None,
            0
        )
        .is_err());
        let bad = vec![PushFile {
            build: "1122;reboot".into(),
            text: "x".into(),
        }];
        assert!(push(
            &fake,
            &to(
                "dev.nxnative.android.test.peanuts",
                "0100000000ABC000",
                "mistel-x",
                "n"
            ),
            &bad,
            None,
            0
        )
        .is_err());
        assert!(fake.lines().is_empty());
        // a write the device refused is an error, not a silent success
        let refused = Fake::new(vec![
            (vec!["exec-in"], ""),
            (vec!["sha256sum"], "{sha256}  x\n"),
            (vec!["rm -f "], ""),
            (vec!["run-as"], "run-as: package not debuggable\n"),
        ]);
        let e = push(
            &refused,
            &to(
                "dev.nxnative.android.test.peanuts",
                "0100000000ABC000",
                "mistel-x",
                "n",
            ),
            &f,
            None,
            0,
        )
        .unwrap_err();
        assert!(e.contains("not written"), "{e}");
        // a file cut short on its way is caught before it is copied in, and its temporary file goes
        let cut = Fake::new(vec![
            (vec!["exec-in"], ""),
            (vec!["sha256sum"], "0000  x\n"),
            (vec!["rm -f "], ""),
        ]);
        let e = push(
            &cut,
            &to(
                "dev.nxnative.android.test.peanuts",
                "0100000000ABC000",
                "mistel-x",
                "n",
            ),
            &f,
            None,
            0,
        )
        .unwrap_err();
        assert!(e.contains("did not arrive whole"), "{e}");
        assert!(!cut.lines().iter().any(|l| l.contains("run-as")));
        assert!(cut
            .lines()
            .last()
            .unwrap()
            .contains("rm -f /data/local/tmp/mistel-"));
    }
}
