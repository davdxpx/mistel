//! The Library and Packs screens' commands: the folders the player chose, the scan of those folders through
//! `mistel-core`'s library index, a pack's details through the `mncf` pack reader, and copying cheat files to the
//! places they run. Scans and copies are long runs: they report progress as `run-progress` events and stop when
//! `cancel_run` names them.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use mistel_core::error::{io_error, read};
use mistel_core::keystore::{KeyInfo, Keychain, Keys};
use mistel_core::library::{Index, Library};
use mistel_core::{Cancel, Error, Result};
use serde::{Deserialize, Serialize};

/// What the player chose for the library, kept in `library.json` in the app's config folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// Folders with `.mncf` files and `.mncp` packs.
    pub folders: Vec<PathBuf>,
    /// Folders with dumps of the player's own games, to check fits against the code.
    pub dump_folders: Vec<PathBuf>,
    /// Places the cheats run from: a device's cheats folder, an SD card, a folder on this PC.
    pub targets: Vec<Target>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub name: String,
    pub path: PathBuf,
}

/// The library between scans, so that a rescan reads only what changed, and the cancel flags of the runs going on.
#[derive(Default)]
pub struct Runs {
    library: Mutex<Library>,
    cancels: Mutex<HashMap<String, Arc<Cancel>>>,
}

/// A run going on, with its cancel flag. The run ends when this is dropped, also when its work panics, so that a
/// failed run never blocks the next one.
struct Run<'a> {
    runs: &'a Runs,
    name: &'static str,
    cancel: Arc<Cancel>,
}

impl Drop for Run<'_> {
    fn drop(&mut self) {
        self.runs
            .cancels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(self.name);
    }
}

impl Runs {
    /// A new run; refused while a run of that name goes on, so that its cancel flag stays its own.
    fn start(&self, name: &'static str) -> Result<Run<'_>> {
        let mut cancels = self.cancels.lock().unwrap_or_else(PoisonError::into_inner);
        if cancels.contains_key(name) {
            return Err(Error::Value(format!("a {name} is running already")));
        }
        let cancel = Arc::new(Cancel::new());
        cancels.insert(name.to_string(), cancel.clone());
        Ok(Run {
            runs: self,
            name,
            cancel,
        })
    }
    pub fn cancel(&self, run: &str) -> bool {
        self.cancels
            .lock()
            .expect("cancel map")
            .get(run)
            .map(|c| c.cancel())
            .is_some()
    }
}

/// How far a run is, as the `run-progress` event carries it.
#[derive(Debug, Clone, Serialize)]
pub struct RunProgress {
    pub run: String,
    pub done: usize,
    pub total: usize,
}

fn config_file(dir: &Path) -> PathBuf {
    dir.join("library.json")
}

pub fn load_config(dir: &Path) -> Result<Config> {
    let file = config_file(dir);
    match std::fs::read(&file) {
        Ok(data) => serde_json::from_slice(&data)
            .map_err(|e| Error::Value(format!("{}: {}", file.display(), e))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(io_error(&file, &e)),
    }
}

pub fn save_config(dir: &Path, config: &Config) -> Result<()> {
    std::fs::create_dir_all(dir).map_err(|e| io_error(dir, &e))?;
    let data = serde_json::to_vec_pretty(config).map_err(|e| Error::Value(e.to_string()))?;
    mistel_core::error::write(&config_file(dir), &data)
}

/// The player's own signing keys, public facts only (the secrets stay in the keychain, unread).
pub fn own_keys(dir: &Path) -> Result<Vec<KeyInfo>> {
    Keys::new(dir, Box::new(Keychain::new())).list()
}

/// Scans the configured folders, reading again only what changed since the last scan.
pub fn scan(
    runs: &Runs,
    config: &Config,
    progress: &(dyn Fn(usize, usize) + Send + Sync),
) -> Result<Index> {
    let run = runs.start("scan")?;
    // a scan that panicked leaves the cache as it was then: still usable, at worst read again
    let mut library = runs.library.lock().unwrap_or_else(PoisonError::into_inner);
    library.scan(
        &config.folders,
        &config.dump_folders,
        Some(progress),
        Some(&run.cancel),
    )
}

/// One file of a pack, with what its manifest says and what the file itself says.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackFileInfo {
    pub path: String,
    pub sha256: String,
    /// ok, hash (the bytes differ from the manifest) or missing.
    pub status: String,
    pub size: u64,
    pub game_id: Option<String>,
    pub game_name: Option<String>,
    pub file_version: Option<String>,
    pub signature: Option<String>,
    pub key_ids: Vec<String>,
    pub authors: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeInfo {
    pub version: String,
    pub date: Option<String>,
    pub text: Option<String>,
}

/// A pack as the pack reader sees it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackDetails {
    pub path: PathBuf,
    pub size: u64,
    pub name: String,
    pub about: Option<String>,
    pub authors: Vec<String>,
    pub id: Option<String>,
    pub file_version: Option<String>,
    /// verified, unsigned, unknown-key, invalid or revoked, against the player's own keys.
    pub signature: String,
    /// Names of the player's keys that signed it.
    pub signers: Vec<String>,
    pub key_ids: Vec<String>,
    pub update_url: Option<String>,
    pub changes: Vec<ChangeInfo>,
    pub files: Vec<PackFileInfo>,
    pub warnings: Vec<String>,
}

fn limited_read(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let meta = std::fs::metadata(path).map_err(|e| io_error(path, &e))?;
    if meta.len() > limit as u64 {
        return Err(Error::Io(format!(
            "{}: more than {} bytes",
            path.display(),
            limit
        )));
    }
    read(path)
}

/// Reads a pack with the `mncf` pack reader, checking every file's hash and the signature against the player's keys.
pub fn read_pack(path: &Path, config_dir: &Path) -> Result<PackDetails> {
    let data = limited_read(path, mncf::pack::MAX_TOTAL)?;
    // keys.toml that does not read only means no own keys are known
    let trust = Keys::new(config_dir, Box::new(Keychain::new()))
        .trust_list()
        .ok();
    let p = mncf::pack::read_pack(&data, trust.as_ref())?;
    let files = p
        .files
        .iter()
        .map(|f| {
            let loaded = f
                .data
                .as_deref()
                .and_then(|d| mncf::load(d, trust.as_ref()).ok());
            PackFileInfo {
                path: f.path.clone(),
                sha256: f.sha256.clone(),
                status: f.status.clone(),
                size: f.data.as_ref().map_or(0, |d| d.len() as u64),
                game_id: loaded.as_ref().map(|m| m.game_id.to_uppercase()),
                game_name: loaded.as_ref().and_then(|m| m.game_name.clone()),
                file_version: loaded.as_ref().and_then(|m| m.file_version.clone()),
                signature: loaded.as_ref().map(|m| m.signature.result.clone()),
                key_ids: loaded
                    .as_ref()
                    .map_or(vec![], |m| m.signature.key_ids.clone()),
                authors: loaded.as_ref().map_or(vec![], |m| m.authors.clone()),
            }
        })
        .collect();
    Ok(PackDetails {
        path: path.to_path_buf(),
        size: data.len() as u64,
        name: p.name,
        about: p.about,
        authors: p.authors,
        id: p.id,
        file_version: p.file_version,
        signature: p.signature.result,
        signers: p.signature.signers,
        key_ids: p.signature.key_ids,
        update_url: p.update.map(|u| u.url),
        changes: p
            .changes
            .into_iter()
            .map(|c| ChangeInfo {
                version: c.version,
                date: c.date,
                text: c.text,
            })
            .collect(),
        files,
        warnings: p.warnings,
    })
}

/// One file to copy: a cheat file, a whole pack, or (with `in_pack`) one file out of a pack, into a folder or onto a
/// file path. Into a folder it keeps its own file name.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyItem {
    pub from: PathBuf,
    #[serde(default)]
    pub in_pack: Option<String>,
    /// A folder; or, with `as_file`, the file to write.
    pub to: PathBuf,
    #[serde(default)]
    pub as_file: bool,
    /// Leave another file of the same name where it lands as it is (the player decides about it).
    #[serde(default)]
    pub keep_other: bool,
}

/// Windows device names: with any extension, such a name is the device, not a file.
const DEVICES: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];

/// Whether `name` is one plain file name on every system the app writes to: one part, no `:` (a drive or an NTFS
/// stream on Windows), no control character, no device name, no trailing dot or space (Windows drops those).
fn plain_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    let one =
        matches!((parts.next(), parts.next()), (Some(Component::Normal(n)), None) if n == name);
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_uppercase();
    // COM1 to COM9 and LPT1 to LPT9, also with the superscript digits Windows takes for 1 to 3
    let numbered = ["COM", "LPT"].iter().any(|p| {
        stem.strip_prefix(p).is_some_and(|n| {
            matches!(n.as_bytes(), [b'1'..=b'9']) || matches!(n, "\u{b9}" | "\u{b2}" | "\u{b3}")
        })
    });
    one && !name.contains(':')
        && !name.chars().any(char::is_control)
        && !name.ends_with(['.', ' '])
        && !DEVICES.contains(&stem.as_str())
        && !numbered
}

/// Where an item lands: the file name is the last part of its own name, never a path out of the folder, and a file
/// out of a pack is a cheat file (`.mncf`), as packs hold nothing else.
fn destination(item: &CopyItem) -> Result<PathBuf> {
    if item.as_file {
        return Ok(item.to.clone());
    }
    let name = match &item.in_pack {
        Some(p) => p.rsplit(['/', '\\']).next().unwrap_or_default().to_string(),
        None => item
            .from
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    let cheat = item.in_pack.is_none() || name.to_ascii_lowercase().ends_with(".mncf");
    if !plain_name(&name) || !cheat {
        return Err(Error::Value(format!(
            "{}: {:?} is not a file name Mistel writes",
            item.from.display(),
            name
        )));
    }
    Ok(item.to.join(name))
}

/// The bytes an item carries. A file out of a pack must have its manifest's hash.
fn source(item: &CopyItem, packs: &mut HashMap<PathBuf, mncf::pack::Pack>) -> Result<Vec<u8>> {
    let Some(inner) = &item.in_pack else {
        let limit = if item.from.extension().is_some_and(|x| x == "mncp") {
            mncf::pack::MAX_TOTAL
        } else {
            mncf::MAX_FILE
        };
        return limited_read(&item.from, limit);
    };
    if !packs.contains_key(&item.from) {
        let data = limited_read(&item.from, mncf::pack::MAX_TOTAL)?;
        packs.insert(item.from.clone(), mncf::pack::read_pack(&data, None)?);
    }
    let f = packs[&item.from]
        .files
        .iter()
        .find(|f| &f.path == inner)
        .ok_or_else(|| Error::Value(format!("{} has no file {}", item.from.display(), inner)))?;
    match (&f.data, f.status.as_str()) {
        (Some(d), "ok") => Ok(d.clone()),
        _ => Err(Error::Value(format!(
            "{} in {}: {}",
            inner,
            item.from.display(),
            f.status
        ))),
    }
}

/// The numbers of a version word, to order 1.10 after 1.9 and v13 after v8.
fn version_numbers(v: &str) -> Vec<u64> {
    v.split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty())
        .map(|p| p.parse().unwrap_or(u64::MAX))
        .collect()
}

/// Whether `there` is a newer version of the same cheat file (same id) than `data`: copying would take it back.
fn newer_there(there: &[u8], data: &[u8]) -> bool {
    let (Ok(a), Ok(b)) = (mncf::load(there, None), mncf::load(data, None)) else {
        return false;
    };
    match (a.id, b.id, a.file_version, b.file_version) {
        (Some(x), Some(y), Some(va), Some(vb)) if x == y => {
            version_numbers(&va) > version_numbers(&vb)
        }
        _ => false,
    }
}

/// What each item finds where it would land: `same` (those bytes are there), `newer` (a newer version of the same
/// file, which a copy leaves alone), `differs` (another copy) or `missing`.
pub fn copy_states(items: &[CopyItem]) -> Vec<String> {
    let mut packs = HashMap::new();
    items
        .iter()
        .map(|it| {
            let (Ok(dest), Ok(data)) = (destination(it), source(it, &mut packs)) else {
                return "missing".into();
            };
            match std::fs::read(&dest) {
                Ok(there) if there == data => "same",
                Ok(there) if newer_there(&there, &data) => "newer",
                Ok(_) => "differs",
                Err(_) => "missing",
            }
            .to_string()
        })
        .collect()
}

/// What a copy did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Copied {
    pub written: usize,
    /// Places that hold a newer version of the same file, left as they were.
    pub kept: Vec<PathBuf>,
    /// Places with another file of the same name, left as they were because the item asked to keep it.
    pub others: Vec<PathBuf>,
    /// Stopped before the last item; what is above was done.
    pub stopped: bool,
}

/// Writes `data` to `dest` through a file beside it, so that a stopped copy never leaves half a file under the
/// real name. The staged file has a name of its own, never replaces another file, and is gone when the write or the
/// rename fails.
fn write_staged(dest: &Path, data: &[u8]) -> Result<()> {
    static N: AtomicUsize = AtomicUsize::new(0);
    let name = dest.file_name().unwrap_or_default().to_string_lossy();
    let part = dest.with_file_name(format!(
        "{name}.{}-{}.part",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let staged = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)
        .and_then(|mut f| f.write_all(data))
        .map_err(|e| io_error(&part, &e))
        .and_then(|()| std::fs::rename(&part, dest).map_err(|e| io_error(dest, &e)));
    if staged.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    staged
}

/// Copies every item, creating folders as needed, but never over a newer version of the same file, nor over another
/// file where the item says to keep it. Stops between files when cancelled and says so with what it did.
pub fn copy(
    items: &[CopyItem],
    progress: &(dyn Fn(usize, usize) + Send + Sync),
    cancel: &Cancel,
) -> Result<Copied> {
    let mut packs = HashMap::new();
    let mut out = Copied::default();
    for (i, it) in items.iter().enumerate() {
        if cancel.is_cancelled() {
            out.stopped = true;
            return Ok(out);
        }
        let data = source(it, &mut packs)?;
        let dest = destination(it)?;
        match std::fs::read(&dest) {
            Ok(there) if newer_there(&there, &data) => out.kept.push(dest),
            Ok(there) if it.keep_other && there != data => out.others.push(dest),
            _ => {
                if let Some(dir) = dest.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| io_error(dir, &e))?;
                }
                write_staged(&dest, &data)?;
                out.written += 1;
            }
        }
        progress(i + 1, items.len());
    }
    Ok(out)
}

pub fn copy_run(
    runs: &Runs,
    items: &[CopyItem],
    progress: &(dyn Fn(usize, usize) + Send + Sync),
) -> Result<Copied> {
    let run = runs.start("copy")?;
    copy(items, progress, &run.cancel)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: &str = "0100000000ABC000";
    const BUILD: &str = "0123456789ABCDEF";

    fn file(name: &str) -> String {
        format!(
            "format = \"mncf/1\"\nname = \"{name}\"\n\n[game]\nplatform = \"switch\"\nid = \"{GAME}\"\nname = \"Made-up game\"\n\n\
             [builds.\"1.0.0\"]\nmodules = {{ main = \"{BUILD}\" }}\n\n[[cheat]]\nid = \"money\"\nname = \"Money\"\n\n  \
             [[cheat.patch]]\n  at = {{ module = \"main\", offsets = {{ \"1.0.0\" = 0x10 }} }}\n  bytes = \"69 12 00 B9\"\n"
        )
    }

    fn pack(files: &[(&str, String)]) -> Vec<u8> {
        let files: Vec<(String, Vec<u8>)> = files
            .iter()
            .map(|(p, t)| (p.to_string(), t.as_bytes().to_vec()))
            .collect();
        let m = mistel_core::pack::Manifest {
            name: "Made-up pack".into(),
            id: Some("example.org/packs/made-up".into()),
            file_version: Some("2".into()),
            ..Default::default()
        };
        mistel_core::pack::make_pack(&files, &m, &[]).expect("pack")
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mistel-app-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn config_round_trips_and_starts_empty() {
        let d = tmp("config");
        assert_eq!(load_config(&d).unwrap(), Config::default());
        let c = Config {
            folders: vec![d.join("cheats")],
            dump_folders: vec![d.join("dumps")],
            targets: vec![Target {
                name: "Folder on this PC".into(),
                path: d.join("out"),
            }],
        };
        save_config(&d, &c).unwrap();
        assert_eq!(load_config(&d).unwrap(), c);
        std::fs::write(config_file(&d), b"{ not json").unwrap();
        assert_eq!(load_config(&d).unwrap_err().kind(), "value");
    }

    #[test]
    fn scan_finds_files_and_packs_and_rescans() {
        let d = tmp("scan");
        std::fs::write(d.join("one.mncf"), file("One")).unwrap();
        std::fs::write(d.join("set.mncp"), pack(&[("two.mncf", file("Two"))])).unwrap();
        std::fs::write(d.join("broken.mncf"), b"not toml [").unwrap();
        let runs = Runs::default();
        let config = Config {
            folders: vec![d.clone()],
            ..Default::default()
        };
        let seen = Mutex::new(vec![]);
        let idx = scan(&runs, &config, &|done, total| {
            seen.lock().unwrap().push((done, total))
        })
        .unwrap();
        assert_eq!(idx.files.len(), 3);
        assert_eq!(idx.packs.len(), 1);
        assert_eq!(idx.games.len(), 1);
        assert_eq!(idx.games[0].files.len(), 2, "the broken file is no game's");
        assert!(idx.files.iter().any(|f| f.error.is_some()));
        assert_eq!(seen.lock().unwrap().last(), Some(&(3, 3)));
        let again = scan(&runs, &config, &|_, _| {}).unwrap();
        assert_eq!(again.files.len(), 3);
        assert!(!runs.cancel("scan"), "no scan runs after it ended");
    }

    #[test]
    fn pack_details_name_every_file_and_its_hash() {
        let d = tmp("pack");
        let p = d.join("set.mncp");
        std::fs::write(
            &p,
            pack(&[("games/one.mncf", file("One")), ("two.mncf", file("Two"))]),
        )
        .unwrap();
        let det = read_pack(&p, &d).unwrap();
        assert_eq!(det.name, "Made-up pack");
        assert_eq!(det.id.as_deref(), Some("example.org/packs/made-up"));
        assert_eq!(det.file_version.as_deref(), Some("2"));
        assert_eq!(det.signature, "unsigned");
        assert_eq!(det.files.len(), 2);
        assert!(det
            .files
            .iter()
            .all(|f| f.status == "ok" && f.game_id.as_deref() == Some(GAME)));
        assert_eq!(det.size, std::fs::metadata(&p).unwrap().len());
        std::fs::write(d.join("bad.mncp"), b"PK no zip").unwrap();
        assert_eq!(
            read_pack(&d.join("bad.mncp"), &d).unwrap_err().kind(),
            "mncf"
        );
    }

    #[test]
    fn copy_writes_files_out_of_packs_and_reports_states() {
        let d = tmp("copy");
        let p = d.join("set.mncp");
        std::fs::write(&p, pack(&[("games/one.mncf", file("One"))])).unwrap();
        std::fs::write(d.join("solo.mncf"), file("Solo")).unwrap();
        let out = d.join("device");
        let items = vec![
            CopyItem {
                from: p.clone(),
                in_pack: Some("games/one.mncf".into()),
                to: out.clone(),
                as_file: false,
                keep_other: false,
            },
            CopyItem {
                from: d.join("solo.mncf"),
                in_pack: None,
                to: out.clone(),
                as_file: false,
                keep_other: false,
            },
            CopyItem {
                from: p.clone(),
                in_pack: None,
                to: d.join("saved/copy.mncp"),
                as_file: true,
                keep_other: false,
            },
        ];
        assert_eq!(copy_states(&items), ["missing", "missing", "missing"]);
        let runs = Runs::default();
        let steps = Mutex::new(0);
        assert_eq!(
            copy_run(&runs, &items, &|_, _| *steps.lock().unwrap() += 1)
                .unwrap()
                .written,
            3
        );
        assert_eq!(*steps.lock().unwrap(), 3);
        assert_eq!(
            std::fs::read_to_string(out.join("one.mncf")).unwrap(),
            file("One")
        );
        assert_eq!(
            std::fs::read(d.join("saved/copy.mncp")).unwrap(),
            std::fs::read(&p).unwrap()
        );
        assert!(!out.join("one.part").exists());
        assert_eq!(copy_states(&items), ["same", "same", "same"]);
        std::fs::write(out.join("solo.mncf"), "older").unwrap();
        assert_eq!(copy_states(&items)[1], "differs");
    }

    #[test]
    fn copy_never_takes_a_place_back_to_an_older_version() {
        let d = tmp("newer");
        let with = |v: &str| {
            file("Solo").replace(
                "name = \"Solo\"",
                &format!(
                    "name = \"Solo\"
id = \"example.org/solo\"
file_version = \"{v}\""
                ),
            )
        };
        std::fs::write(d.join("solo.mncf"), with("9")).unwrap();
        let out = d.join("out");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("solo.mncf"), with("10")).unwrap();
        let item = CopyItem {
            from: d.join("solo.mncf"),
            in_pack: None,
            to: out.clone(),
            as_file: false,
            keep_other: false,
        };
        assert_eq!(copy_states(std::slice::from_ref(&item)), ["newer"]);
        let done = copy(std::slice::from_ref(&item), &|_, _| {}, &Cancel::new()).unwrap();
        assert_eq!(
            done,
            Copied {
                kept: vec![out.join("solo.mncf")],
                ..Default::default()
            }
        );
        assert_eq!(
            std::fs::read_to_string(out.join("solo.mncf")).unwrap(),
            with("10")
        );
        std::fs::write(out.join("solo.mncf"), with("8")).unwrap();
        assert_eq!(
            copy(&[item], &|_, _| {}, &Cancel::new()).unwrap().written,
            1
        );
        assert_eq!(
            std::fs::read_to_string(out.join("solo.mncf")).unwrap(),
            with("9")
        );
    }

    #[test]
    fn copy_stops_when_cancelled_and_refuses_unknown_pack_files() {
        let d = tmp("cancel");
        std::fs::write(d.join("solo.mncf"), file("Solo")).unwrap();
        let item = CopyItem {
            from: d.join("solo.mncf"),
            in_pack: None,
            to: d.join("out"),
            as_file: false,
            keep_other: false,
        };
        let c = Cancel::new();
        c.cancel();
        let done = copy(&[item], &|_, _| {}, &c).unwrap();
        assert!(done.stopped && done.written == 0);
        assert!(!d.join("out").exists());
        let p = d.join("set.mncp");
        std::fs::write(&p, pack(&[("one.mncf", file("One"))])).unwrap();
        let bad = CopyItem {
            from: p,
            in_pack: Some("../evil.mncf".into()),
            to: d.join("out"),
            as_file: false,
            keep_other: false,
        };
        assert_eq!(
            copy(&[bad], &|_, _| {}, &Cancel::new()).unwrap_err().kind(),
            "value"
        );
    }

    #[test]
    fn a_stopped_copy_says_what_it_wrote() {
        let d = tmp("stopped");
        let items: Vec<_> = ["one", "two", "three"]
            .iter()
            .map(|n| {
                std::fs::write(d.join(format!("{n}.mncf")), file(n)).unwrap();
                CopyItem {
                    from: d.join(format!("{n}.mncf")),
                    in_pack: None,
                    to: d.join("out"),
                    as_file: false,
                    keep_other: false,
                }
            })
            .collect();
        let c = Cancel::new();
        let done = copy(
            &items,
            &|n, _| {
                if n == 2 {
                    c.cancel()
                }
            },
            &c,
        )
        .unwrap();
        assert_eq!((done.written, done.stopped), (2, true));
        assert!(!d.join("out").join("three.mncf").exists());
    }

    #[test]
    fn another_file_of_the_same_name_stays_where_the_item_says_so() {
        let d = tmp("others");
        std::fs::write(d.join("solo.mncf"), file("Solo")).unwrap();
        let out = d.join("library");
        std::fs::create_dir_all(&out).unwrap();
        // the player's own file: no id or version, so nothing tells which is newer
        std::fs::write(out.join("solo.mncf"), file("Mine")).unwrap();
        let mut item = CopyItem {
            from: d.join("solo.mncf"),
            in_pack: None,
            to: out.clone(),
            as_file: false,
            keep_other: true,
        };
        let done = copy(std::slice::from_ref(&item), &|_, _| {}, &Cancel::new()).unwrap();
        assert_eq!(
            (done.written, done.others.clone()),
            (0, vec![out.join("solo.mncf")])
        );
        assert_eq!(
            std::fs::read_to_string(out.join("solo.mncf")).unwrap(),
            file("Mine")
        );
        // the same bytes are no other file
        std::fs::write(out.join("solo.mncf"), file("Solo")).unwrap();
        assert!(
            copy(std::slice::from_ref(&item), &|_, _| {}, &Cancel::new())
                .unwrap()
                .others
                .is_empty()
        );
        // and once the player says to replace it, the copy does
        std::fs::write(out.join("solo.mncf"), file("Mine")).unwrap();
        item.keep_other = false;
        assert_eq!(
            copy(&[item], &|_, _| {}, &Cancel::new()).unwrap().written,
            1
        );
        assert_eq!(
            std::fs::read_to_string(out.join("solo.mncf")).unwrap(),
            file("Solo")
        );
    }

    #[test]
    fn one_run_of_a_kind_at_a_time_keeps_its_own_stop() {
        let runs = Runs::default();
        let first = runs.start("scan").unwrap();
        assert_eq!(runs.start("scan").err().map(|e| e.kind()), Some("value"));
        assert!(runs.cancel("scan"));
        assert!(
            first.cancel.is_cancelled(),
            "the stop reaches the run going on"
        );
        drop(first);
        assert!(!runs.cancel("scan"));
        let again = runs.start("scan").unwrap();
        assert!(!again.cancel.is_cancelled());
        assert!(runs.start("copy").is_ok(), "a copy runs beside a scan");
    }

    #[test]
    fn a_run_that_panics_still_ends() {
        let runs = Runs::default();
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _run = runs.start("scan").unwrap();
            panic!("a made-up failure in the middle of a scan");
        }));
        assert!(failed.is_err());
        assert!(
            runs.start("scan").is_ok(),
            "the next scan runs after one that panicked"
        );
    }

    #[test]
    fn a_pack_file_name_never_leaves_the_folder_or_names_a_device() {
        let item = |name: &str| CopyItem {
            from: "x.mncp".into(),
            in_pack: Some(name.into()),
            to: "out".into(),
            as_file: false,
            keep_other: false,
        };
        for bad in [
            "C:evil.dll",
            "x/C:evil.mncf",
            "one.mncf:stream",
            "CON",
            "con.mncf",
            "Nul.txt.mncf",
            "COM1.mncf",
            "lpt9.mncf",
            "COM\u{b9}.mncf",
            "one.mncf.",
            "one.mncf ",
            "evil.dll",
            "tab\there.mncf",
        ] {
            assert!(destination(&item(bad)).is_err(), "{bad:?} was let through");
        }
        for good in [
            "games/one.mncf",
            "CONSOLE.mncf",
            "com10.mncf",
            "Lumen Drift.mncf",
        ] {
            let name = good.rsplit('/').next().unwrap();
            assert_eq!(
                destination(&item(good)).unwrap(),
                Path::new("out").join(name)
            );
        }
    }

    #[test]
    fn a_copy_stages_under_a_name_of_its_own_and_leaves_none_behind() {
        let d = tmp("part");
        std::fs::write(d.join("solo.mncf"), file("Solo")).unwrap();
        let out = d.join("out");
        std::fs::create_dir_all(&out).unwrap();
        // the player's own files, which a staged copy must not touch
        std::fs::write(out.join("solo.part"), "mine").unwrap();
        std::fs::write(out.join("solo.mncf.part"), "mine too").unwrap();
        let item = CopyItem {
            from: d.join("solo.mncf"),
            in_pack: None,
            to: out.clone(),
            as_file: false,
            keep_other: false,
        };
        copy(std::slice::from_ref(&item), &|_, _| {}, &Cancel::new()).unwrap();
        assert_eq!(
            std::fs::read_to_string(out.join("solo.part")).unwrap(),
            "mine"
        );
        assert_eq!(
            std::fs::read_to_string(out.join("solo.mncf.part")).unwrap(),
            "mine too"
        );
        assert_eq!(
            std::fs::read_to_string(out.join("solo.mncf")).unwrap(),
            file("Solo")
        );
        // a rename that fails (a folder has the name) leaves no staged file behind
        let blocked = d.join("blocked");
        std::fs::create_dir_all(blocked.join("solo.mncf").join("inside")).unwrap();
        let item = CopyItem {
            to: blocked.clone(),
            ..item
        };
        assert!(copy(&[item], &|_, _| {}, &Cancel::new()).is_err());
        let left: Vec<_> = std::fs::read_dir(&blocked)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["solo.mncf"]);
    }

    #[test]
    fn destination_keeps_only_the_file_name() {
        let it = CopyItem {
            from: "x.mncp".into(),
            in_pack: Some("a/../../b.mncf".into()),
            to: "out".into(),
            as_file: false,
            keep_other: false,
        };
        assert_eq!(destination(&it).unwrap(), Path::new("out").join("b.mncf"));
        let it = CopyItem {
            from: "x.mncp".into(),
            in_pack: Some("a/..".into()),
            to: "out".into(),
            as_file: false,
            keep_other: false,
        };
        assert!(destination(&it).is_err());
    }
}
