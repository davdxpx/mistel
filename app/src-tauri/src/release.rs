//! The Release screen's commands: a new version of a cheat file or a pack, made with `mistel-core`'s release and pack
//! code, checked as a runtime checks a new version, signed with the keys the player picks from the keychain, written
//! whole and read back.
//!
//! A release writes the new version over the file it was made from (the file keeps its change entries that way), and
//! where the player asks, a copy into a folder; a new pack goes only into a folder. Each released version is also kept
//! in the app's data folder, so that the next release knows the version players have now.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use mistel_core::error::{io_error, write_atomic};
use mistel_core::keys::stem;
use mistel_core::keystore::{KeyInfo, Keys};
use mistel_core::library::{self, Dump, FitState, Modules, VersionFit};
use mistel_core::pack::{pack_bytes, Request as PackRequest};
use mistel_core::release::{self as rel, Made, Options};
use mistel_core::{Error, Result, Seed};
use mncf::pack::{read_pack, valid_path, Pack};
use mncf::signature::sha256_hex;
use mncf::{update, MncfFile, SignatureResult, TrustList};
use serde::{Deserialize, Serialize};

/// Where the bytes of a cheat file are: a file, or one file in a pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub path: PathBuf,
    #[serde(default)]
    pub in_pack: Option<String>,
}

fn read_limited(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let meta = std::fs::metadata(path).map_err(|e| io_error(path, &e))?;
    if meta.len() > limit as u64 {
        return Err(Error::Io(format!(
            "{}: more than {} bytes",
            path.display(),
            limit
        )));
    }
    std::fs::read(path).map_err(|e| io_error(path, &e))
}

/// The packs one call reads, each read once.
#[derive(Default)]
struct Packs(HashMap<PathBuf, Pack>);

impl Packs {
    fn get(&mut self, path: &Path) -> Result<&Pack> {
        if !self.0.contains_key(path) {
            let data = read_limited(path, mncf::pack::MAX_TOTAL)?;
            self.0.insert(path.to_path_buf(), read_pack(&data, None)?);
        }
        Ok(&self.0[path])
    }

    fn bytes(&mut self, src: &Source) -> Result<Vec<u8>> {
        let Some(entry) = &src.in_pack else {
            return read_limited(&src.path, mncf::MAX_FILE);
        };
        let pack = self.get(&src.path)?;
        let f = pack
            .files
            .iter()
            .find(|f| &f.path == entry)
            .ok_or_else(|| Error::Value(format!("{} has no file {}", src.path.display(), entry)))?;
        match (&f.data, f.status.as_str()) {
            (Some(d), "ok") => Ok(d.clone()),
            _ => Err(Error::Value(format!(
                "{} in {}: {}",
                entry,
                src.path.display(),
                f.status
            ))),
        }
    }
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Whether a signature checks out against keys the file itself names or the trust list: the bytes are the ones signed.
fn unchanged(s: &SignatureResult) -> bool {
    s.result == "verified" || (s.result == "unknown-key" && !s.verified.is_empty())
}

// ---- what the screen opens ----

/// A cheat of a file, or a file of a pack: its id (a pack's path) and the name a person reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
    pub id: String,
    pub name: String,
}

/// One file in a pack.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackFileInfo {
    pub path: String,
    pub source: Source,
    pub name: String,
    pub id: Option<String>,
    pub version: Option<String>,
    pub game_id: Option<String>,
    /// ok, or why it is not usable: hash, missing, or the file's error.
    pub status: String,
}

/// An earlier version of the same id that can stand for the version players have.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub source: Source,
    pub version: Option<String>,
    pub date: Option<String>,
    /// The key ids it is signed with.
    pub key_ids: Vec<String>,
}

/// A cheat file or pack as the Release screen opens it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub pack: bool,
    pub path: PathBuf,
    pub file_name: String,
    pub name: String,
    pub version: Option<String>,
    pub id: Option<String>,
    pub url: Option<String>,
    /// verified, unsigned, unknown-key, invalid or revoked, against the player's keys and the authors they trust.
    pub signature: String,
    pub key_ids: Vec<String>,
    /// The names of the trusted keys that signed it.
    pub signers: Vec<String>,
    pub game_id: Option<String>,
    pub game_name: Option<String>,
    pub authors: Vec<String>,
    pub about: Option<String>,
    pub cheats: Vec<Item>,
    pub files: Vec<PackFileInfo>,
    /// Versions of the same id that Mistel released before, newest first.
    pub history: Vec<Candidate>,
    /// The file as it is can stand for the version players have: it was not changed since it was signed.
    pub unchanged: bool,
}

/// Where the released versions of an id are kept.
pub fn history_folder(history: &Path, id: &str) -> PathBuf {
    history.join(format!("{}-{}", stem(id), &sha256_hex(id.as_bytes())[..8]))
}

/// The released versions of an id in the history, newest first.
fn history_of(history: &Path, id: &str, pack: bool) -> Vec<Candidate> {
    let Ok(dir) = std::fs::read_dir(history_folder(history, id)) else {
        return vec![];
    };
    let mut out: Vec<Candidate> = dir
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| !file_name(p).starts_with('.'))
        .filter_map(|p| {
            let (version, date, their_id, key_ids) = if pack {
                let p = read_pack(&read_limited(&p, mncf::pack::MAX_TOTAL).ok()?, None).ok()?;
                let date = p.changes.first().and_then(|c| c.date.clone());
                (p.file_version, date, p.id, p.signature.key_ids)
            } else {
                let f = mncf::load(&read_limited(&p, mncf::MAX_FILE).ok()?, None).ok()?;
                let date = f.changes.first().and_then(|c| c.date.clone());
                (f.file_version, date, f.id, f.signature.key_ids)
            };
            (their_id.as_deref() == Some(id)).then_some(Candidate {
                source: Source {
                    path: p,
                    in_pack: None,
                },
                version,
                date,
                key_ids,
            })
        })
        .collect();
    // newest first; a file whose version is no version (put there by hand) goes last
    out.sort_by_key(|c| std::cmp::Reverse(version_key(c.version.as_deref())));
    out
}

/// A version as numbers to order by: a total order, also for words that are no version (they come first).
fn version_key(v: Option<&str>) -> (bool, Vec<u128>) {
    match v.filter(|v| update::is_version(v)) {
        Some(v) => (
            true,
            v.split('.')
                .map(|p| p.parse().unwrap_or(u128::MAX))
                .collect(),
        ),
        None => (false, vec![]),
    }
}

fn cheat_items(f: &MncfFile) -> Vec<Item> {
    f.cheats
        .iter()
        .map(|c| Item {
            id: c.id.clone(),
            name: c.name.clone().unwrap_or_else(|| c.id.clone()),
        })
        .collect()
}

fn pack_files(p: &Pack, path: &Path) -> Vec<PackFileInfo> {
    p.files
        .iter()
        .map(|f| {
            let loaded = f.data.as_deref().map(|d| mncf::load(d, None));
            let status = match (&loaded, f.status.as_str()) {
                (Some(Ok(_)), "ok") => "ok".to_string(),
                (Some(Err(e)), "ok") => e.code.clone(),
                (_, s) => s.to_string(),
            };
            let ok = loaded.and_then(|l| l.ok());
            PackFileInfo {
                path: f.path.clone(),
                source: Source {
                    path: path.to_path_buf(),
                    in_pack: Some(f.path.clone()),
                },
                name: ok
                    .as_ref()
                    .map(|m| m.name.clone())
                    .unwrap_or_else(|| f.path.clone()),
                id: ok.as_ref().and_then(|m| m.id.clone()),
                version: ok.as_ref().and_then(|m| m.file_version.clone()),
                game_id: ok.as_ref().map(|m| m.game_id.to_uppercase()),
                status,
            }
        })
        .collect()
}

/// Opens a cheat file or a pack for a new version.
pub fn open(path: &Path, trust: Option<&TrustList>, history: &Path) -> Result<Opened> {
    let pack = path
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("mncp"));
    if pack {
        let p = read_pack(&read_limited(path, mncf::pack::MAX_TOTAL)?, trust)?;
        let history =
            p.id.as_deref()
                .map_or(vec![], |id| history_of(history, id, true));
        return Ok(Opened {
            pack: true,
            path: path.to_path_buf(),
            file_name: file_name(path),
            name: p.name.clone(),
            version: p.file_version.clone(),
            id: p.id.clone(),
            url: p.update.as_ref().map(|u| u.url.clone()),
            signature: p.signature.result.clone(),
            key_ids: p.signature.key_ids.clone(),
            signers: p.signature.signers.clone(),
            game_id: None,
            game_name: None,
            authors: p.authors.clone(),
            about: p.about.clone(),
            cheats: vec![],
            files: pack_files(&p, path),
            history,
            unchanged: unchanged(&p.signature),
        });
    }
    let f = mncf::load(&read_limited(path, mncf::MAX_FILE)?, trust)?;
    let history =
        f.id.as_deref()
            .map_or(vec![], |id| history_of(history, id, false));
    Ok(Opened {
        pack: false,
        path: path.to_path_buf(),
        file_name: file_name(path),
        name: f.name.clone(),
        version: f.file_version.clone(),
        id: f.id.clone(),
        url: f.update.as_ref().map(|u| u.url.clone()),
        signature: f.signature.result.clone(),
        key_ids: f.signature.key_ids.clone(),
        signers: f.signature.signers.clone(),
        game_id: Some(f.game_id.to_uppercase()),
        game_name: f.game_name.clone(),
        authors: f.authors.clone(),
        about: f.about.clone(),
        cheats: cheat_items(&f),
        files: vec![],
        history,
        unchanged: unchanged(&f.signature),
    })
}

/// The signature of a file or a pack, the weakest one where a pack holds files signed by others: unknown-key when the
/// pack or one of its files is signed by a key that is neither the player's nor trusted.
pub fn signature(path: &Path, trust: Option<&TrustList>) -> Result<String> {
    if !path
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("mncp"))
    {
        return Ok(mncf::load(&read_limited(path, mncf::MAX_FILE)?, trust)?
            .signature
            .result);
    }
    let p = read_pack(&read_limited(path, mncf::pack::MAX_TOTAL)?, trust)?;
    let mut all = vec![p.signature.result];
    all.extend(
        p.files
            .iter()
            .filter_map(|f| Some(mncf::load(f.data.as_deref()?, trust).ok()?.signature.result)),
    );
    let worst = ["revoked", "invalid", "unknown-key", "verified"]
        .into_iter()
        .find(|w| all.iter().any(|r| r == w));
    Ok(worst.unwrap_or("unsigned").to_string())
}

// ---- the release the player is making ----

/// One file of a pack: its path in the pack and where its bytes come from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackItem {
    pub path: String,
    pub from: Source,
}

/// Everything the screen lets the player choose.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Draft {
    /// The cheat file or pack the new version is made of; None for a new pack.
    pub path: Option<PathBuf>,
    pub pack: bool,
    /// The version players have now.
    pub previous: Option<Source>,
    /// What changed, in the words players read.
    pub text: String,
    /// (old id, new id) of cheats, or (old path, new path) of a pack's files.
    pub renamed: Vec<(String, String)>,
    pub fixed: Vec<String>,
    /// The id, only where the file or pack has none yet.
    pub id: Option<String>,
    pub url: Option<String>,
    /// The key ids to sign with.
    pub keys: Vec<String>,
    /// A pack's name, authors and about line.
    pub name: String,
    pub authors: Vec<String>,
    pub about: String,
    /// A pack's files.
    pub files: Vec<PackItem>,
    /// Packs that get the new version of the file too.
    pub packs: Vec<PathBuf>,
}

/// One line of "Since v4".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    /// added, fixed, renamed or removed.
    pub kind: &'static str,
    /// The cheat's id, a pack's path, or "build 1.1.0" for a game version.
    pub id: String,
    pub name: String,
    /// The name before, for a rename.
    pub was: Option<String>,
}

/// A removed and an added cheat (or file) that are probably one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hint {
    pub removed: String,
    pub added: String,
    pub name: String,
}

/// One of the checks before a release: ok, warn (shown, not in the way) or bad (blocks the release).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckRow {
    pub label: String,
    pub state: &'static str,
    pub detail: Vec<String>,
}

fn row(label: impl Into<String>, state: &'static str, detail: Vec<String>) -> CheckRow {
    CheckRow {
        label: label.into(),
        state,
        detail,
    }
}

/// What the keys picked mean for runtimes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeyNote {
    pub text: String,
    pub state: &'static str,
}

/// What the release will be, before anything is written.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub version: String,
    pub previous_version: Option<String>,
    /// Key ids the previous version is signed with; empty where it is not signed.
    pub previous_key_ids: Vec<String>,
    /// verified, unsigned, unknown-key, invalid or revoked: the version players have, against the player's keys and
    /// the authors they trust.
    pub previous_signature: Option<String>,
    pub changes: Vec<Change>,
    pub hints: Vec<Hint>,
    /// Cheats (or files) in both versions, which can be marked fixed.
    pub kept: Vec<Item>,
    pub checks: Vec<CheckRow>,
    /// How many checks block the release.
    pub problems: usize,
    pub notes: Vec<String>,
    pub key_note: KeyNote,
    pub id: Option<String>,
    pub url: Option<String>,
    /// The name of the file it writes.
    pub file_name: String,
}

/// The dump folders looked into, when, and the dumps found; and the fit of a file's bytes on a dump, which does not
/// change while the file does not.
#[derive(Default)]
pub struct ReleaseState {
    dumps: Mutex<Option<FoundDumps>>,
    fits: Mutex<HashMap<(String, PathBuf), VersionFit>>,
}

/// The dump folders looked into, when, and the dumps found in them.
type FoundDumps = (Vec<PathBuf>, Instant, Vec<Dump>);

const DUMPS_FRESH: Duration = Duration::from_secs(30);

impl ReleaseState {
    pub fn dumps(&self, folders: &[PathBuf]) -> Vec<Dump> {
        let mut cache = self.dumps.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((f, at, d)) = cache.as_ref() {
            if f == folders && at.elapsed() < DUMPS_FRESH {
                return d.clone();
            }
        }
        let found = library::find_dumps(folders, &mut Vec::new());
        *cache = Some((folders.to_vec(), Instant::now(), found.clone()));
        found
    }

    fn fit(&self, f: &MncfFile, dump: &Dump) -> VersionFit {
        let key = (sha256_hex(&f.data), dump.path.clone());
        if let Some(v) = self
            .fits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
        {
            return v.clone();
        }
        let (modules, _): (Modules, _) = library::read_dump(dump);
        let v = library::fit(f, &dump.build_id, Some(&modules));
        self.fits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, v.clone());
        v
    }
}

/// What a release looks at besides the draft.
pub struct Context<'a> {
    /// The player's keys, public facts only.
    pub keys: &'a [KeyInfo],
    /// The player's keys and the authors they trust.
    pub trust: Option<&'a TrustList>,
    pub dump_folders: &'a [PathBuf],
    pub state: &'a ReleaseState,
}

/// The keys picked, in the order of the key list (an old key before the key it hands over to).
fn chosen<'a>(cx: &Context<'a>, ids: &[String]) -> Result<Vec<&'a KeyInfo>> {
    for id in ids {
        let Some(k) = cx.keys.iter().find(|k| &k.key_id == id) else {
            return Err(Error::Key(format!("there is no key {}", id)));
        };
        if k.state != "active" && k.state != "handing-over" {
            return Err(Error::Key(format!(
                "the key {} is {} and signs nothing",
                k.name, k.state
            )));
        }
    }
    Ok(cx.keys.iter().filter(|k| ids.contains(&k.key_id)).collect())
}

fn public(k: &KeyInfo) -> Result<[u8; 32]> {
    mncf::base64::decode_canonical(&k.public)
        .and_then(|v| <[u8; 32]>::try_from(v).ok())
        .ok_or_else(|| Error::Key(format!("the key {} has no usable public key", k.name)))
}

fn names(keys: &[&KeyInfo]) -> String {
    let n: Vec<&str> = keys.iter().map(|k| k.name.as_str()).collect();
    match n.as_slice() {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {}", rest.join(", "), last),
    }
}

fn v(version: Option<&str>) -> String {
    match version {
        Some(x) => format!("v{}", x),
        None => "the version before".into(),
    }
}

/// What the keys picked mean, against the key ids of the version players have (None: no previous version).
fn key_note(prev: Option<(&[String], Option<&str>)>, keys: &[&KeyInfo], version: &str) -> KeyNote {
    let note = |text: String, state| KeyNote { text, state };
    let next = rel::next_version(Some(version));
    match prev {
        Some((kids, pv)) if !kids.is_empty() => {
            let (old, fresh): (Vec<&KeyInfo>, Vec<&KeyInfo>) =
                keys.iter().partition(|k| kids.contains(&k.key_id));
            if old.is_empty() {
                note(
                    if keys.is_empty() {
                        format!(
                            "Runtimes will refuse v{version} unsigned: {} is signed. Sign with a key of {}.",
                            v(pv),
                            v(pv)
                        )
                    } else {
                        format!(
                            "Runtimes will refuse v{version}: it must carry one key of {}. Sign with both once to change keys.",
                            v(pv)
                        )
                    },
                    "bad",
                )
            } else if !fresh.is_empty() {
                note(
                    format!(
                        "Signed with {}, v{version} hands over to the new key: v{next} may carry {} alone.",
                        if keys.len() == 2 {
                            "both".to_string()
                        } else {
                            names(keys)
                        },
                        names(&fresh)
                    ),
                    "ok",
                )
            } else {
                note(
                    format!("Signed with the key of {}, as before.", v(pv)),
                    "ok",
                )
            }
        }
        _ if keys.is_empty() => note(
            "Not signed: runtimes take it as it is, without the mark of a known author.".into(),
            "ok",
        ),
        _ => note(
            format!(
                "Signed with {}. From v{version} on, every version must carry {}.",
                names(keys),
                if keys.len() == 1 {
                    "this key"
                } else {
                    "one of these keys"
                }
            ),
            "ok",
        ),
    }
}

/// What a runtime's update check said, as the checks of the screen. `prev` is the signature of the version players have,
/// `keys` the keys picked, `revoked` what [`own_revoked`] found for it.
fn version_checks(
    reason: &str,
    version: &str,
    prev_version: Option<&str>,
    prev_id: Option<&str>,
    prev: &SignatureResult,
    keys: &[&KeyInfo],
    revoked: &OwnRevoked,
) -> Vec<CheckRow> {
    let pv = v(prev_version);
    let prev_signed = prev.result != "unsigned";
    let live = live_kids(&prev.key_ids, &revoked.keys);
    let signed_ok = keys.iter().any(|k| live.contains(&k.key_id));
    let mut out = vec![if reason == "update:version" {
        row(
            format!("Runtimes take v{version} as newer than {pv}"),
            "bad",
            vec![format!(
                "v{version} is not above {pv}: runtimes never take it"
            )],
        )
    } else {
        row(
            format!("Runtimes take v{version} as newer than {pv}"),
            "ok",
            vec![],
        )
    }];
    out.push(if !prev_signed {
        row(
            format!("{pv} is not signed: any key, or none, is taken"),
            "ok",
            vec![],
        )
    } else if signed_ok {
        row(format!("Signed by a key of {pv}"), "ok", vec![])
    } else if !revoked.keys.is_empty() && !keys.is_empty() {
        // a revoked key signs nothing: runtimes that hold the version before take this one only when added by hand,
        // unless a current key of the player's signed it too and signs this one
        let mut detail = vec![format!(
            "{pv} is signed by your revoked {}: runtimes that hold it take v{version} only when players add it by hand",
            key_words(&revoked.keys)
        )];
        if !revoked.current.is_empty() {
            detail.push(format!(
                "Sign with {} too, so players keep getting it automatically",
                names(&revoked.current)
            ));
        }
        row(format!("Signed by a key of {pv}"), "warn", detail)
    } else if !revoked.keys.is_empty() {
        row(
            "Signed with a current key",
            "bad",
            vec![if revoked.current.is_empty() {
                format!(
                    "{pv} is signed by your revoked {}: sign v{version} with a current key",
                    key_words(&revoked.keys)
                )
            } else {
                format!(
                    "{pv} is signed by your revoked {}: sign v{version} with {}, so players keep getting it automatically",
                    key_words(&revoked.keys),
                    names(&revoked.current)
                )
            }],
        )
    } else {
        row(
            format!("Signed by a key of {pv}"),
            "bad",
            vec![format!(
                "{pv} is signed, and no key that signed it signs this one"
            )],
        )
    });
    out.push(match (reason, prev_id) {
        ("update:game", _) => row(
            format!("For the same game as {pv}"),
            "bad",
            vec!["It is for another game: runtimes never take it as a new version".into()],
        ),
        (_, None) => row(
            format!("{pv} has no id"),
            "warn",
            vec![
                "Runtimes take this version as a new file; from it on, new versions reach players"
                    .into(),
            ],
        ),
        ("update:id", Some(id)) => row(
            format!("Same id as before: {id}"),
            "bad",
            vec!["The id differs from the version players have".into()],
        ),
        (_, Some(id)) => row(format!("Same id as before: {id}"), "ok", vec![]),
    });
    out
}

/// The id and address the draft gives, each with a check where it does not fit; None where it is not used.
fn id_and_url(
    d: &Draft,
    has_id: bool,
    checks: &mut Vec<CheckRow>,
) -> (Option<String>, Option<String>) {
    let id =
        d.id.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !has_id);
    let id = match id {
        Some(i) if !update::is_file_id(i) => {
            checks.push(row(
                "The id is one a runtime takes",
                "bad",
                vec![format!(
                    "{:?} is not an id: lower-case letters, digits, \".\", \"-\" and \"_\" in parts separated by \"/\"",
                    i
                )],
            ));
            None
        }
        i => i.map(str::to_string),
    };
    let url = d.url.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let url = match url {
        Some(u) if update::url_host(u).is_none() => {
            checks.push(row(
                "The address is one a runtime may use",
                "bad",
                vec![format!(
                    "{:?}: https, a host name, no user name and no \"#\"",
                    u
                )],
            ));
            None
        }
        u => u.map(str::to_string),
    };
    (id, url)
}

fn reason_words(r: &str) -> &str {
    match r {
        "pattern-not-found" => "its pattern is not found",
        "pattern-ambiguous" => "its pattern is found more than once",
        "expect-mismatch" => "other bytes are there than its expect",
        "outside" => "a place lies past the end of the module",
        other => other,
    }
}

/// The checks of every pattern and `expect` against the dumps of the file's game versions.
fn code_checks(f: &MncfFile, cx: &Context, notes: &mut Vec<String>) -> Vec<CheckRow> {
    let (mut pattern, mut expect, mut unchecked) = (vec![], vec![], vec![]);
    let dumps = if cx.dump_folders.is_empty() {
        vec![]
    } else {
        cx.state.dumps(cx.dump_folders)
    };
    for b in &f.builds {
        let dump = b.module("main").and_then(|main| {
            dumps
                .iter()
                .find(|d| f.platform.module_id_matches(main, &d.build_id))
        });
        let fit = match (dump, b.module("main")) {
            (Some(dump), _) => cx.state.fit(f, dump),
            (None, main) => {
                unchecked.push(b.version.clone());
                // without the code, only what the file says: which cheats have no place in this version
                let Some(main) = main else { continue };
                let fit = library::fit(f, main, None);
                for (c, r) in f.cheats.iter().zip(&fit.cheats) {
                    if r.state == FitState::NeedsPort {
                        notes.push(format!(
                            "{} has no place in {} yet: a port can give it one",
                            c.name.as_deref().unwrap_or(&c.id),
                            b.version
                        ));
                    }
                }
                continue;
            }
        };
        for (c, r) in f.cheats.iter().zip(&fit.cheats) {
            let name = c.name.as_deref().unwrap_or(&c.id);
            let line = format!("{} in {}: {}", name, b.version, reason_words(&r.reason));
            match (r.state, r.reason.as_str()) {
                (FitState::Fits | FitState::NotThere, _) => {}
                (_, "pattern-not-found" | "pattern-ambiguous") => pattern.push(line),
                (_, "expect-mismatch" | "outside") => expect.push(line),
                (FitState::NeedsPort, _) => notes.push(format!(
                    "{} has no place in {} yet: a port can give it one",
                    name, b.version
                )),
                (_, reason) => {
                    notes.push(format!("{} stays off in {}: {}", name, b.version, reason))
                }
            }
        }
    }
    let skipped = match (
        f.builds.is_empty(),
        cx.dump_folders.is_empty(),
        unchecked.as_slice(),
    ) {
        (true, _, _) => {
            Some("The file names no game versions, so there is no code to check".to_string())
        }
        (_, true, _) => {
            Some("No dump folder is set (Settings, Folders), so no code was checked".to_string())
        }
        (_, _, []) => None,
        (_, _, u) => Some(format!(
            "Not checked in {}: no dump of {} in your dump folders",
            u.join(", "),
            if u.len() == 1 { "it" } else { "them" }
        )),
    };
    let rowof = |label: &str, bad: Vec<String>| {
        let state = if !bad.is_empty() {
            "bad"
        } else if skipped.is_some() {
            "warn"
        } else {
            "ok"
        };
        let mut detail = bad;
        detail.extend(skipped.clone());
        row(label, state, detail)
    };
    vec![
        rowof("Every pattern found once in each version", pattern),
        rowof("Expect matches in each version", expect),
    ]
}

/// A plan for a cheat file: everything but the signatures.
struct FilePlan {
    preview: Preview,
    made: Made,
    previous: Option<MncfFile>,
    version: String,
    /// The version players have is signed by the player's own revoked key: runtimes take this one only by hand.
    by_hand: bool,
}

fn plan_file(d: &Draft, cx: &Context) -> Result<FilePlan> {
    let path = d
        .path
        .as_deref()
        .ok_or_else(|| Error::Value("pick a cheat file to release".into()))?;
    let text = String::from_utf8(read_limited(path, mncf::MAX_FILE)?)
        .map_err(|_| Error::Value(format!("{} is not UTF-8 text", path.display())))?;
    let current = mncf::load(text.as_bytes(), cx.trust)?;
    let mut packs = Packs::default();
    let prev_bytes = d.previous.as_ref().map(|s| packs.bytes(s)).transpose()?;
    let previous = match &prev_bytes {
        Some(b) => Some(mncf::load(b, cx.trust)?),
        None => None,
    };
    let revoked = match (&previous, &prev_bytes) {
        (Some(p), Some(b)) => file_revoked(cx, p, b),
        _ => OwnRevoked::default(),
    };
    let keys = chosen(cx, &d.keys)?;
    let mut checks = Vec::new();
    let mut notes = Vec::new();
    if let Some(p) = &previous {
        checks.extend(whole_check(
            "The version players have checks out",
            v(p.file_version.as_deref()),
            &p.signature.result,
            &revoked.keys,
        ));
    }
    let (id, url) = id_and_url(d, current.id.is_some(), &mut checks);

    let ids = rel::cheat_ids(&current);
    let prev_ids = previous.as_ref().map(rel::cheat_ids);
    // marks the player made for another previous version are dropped, never an error
    let renamed: Vec<(String, String)> = d
        .renamed
        .iter()
        .filter(|(a, b)| {
            prev_ids
                .as_ref()
                .is_some_and(|p| p.contains(a) && !ids.contains(a))
                && ids.contains(b)
                && !prev_ids.as_ref().is_some_and(|p| p.contains(b))
        })
        .cloned()
        .collect();
    let fixed: Vec<String> = d
        .fixed
        .iter()
        .filter(|x| {
            ids.contains(x)
                && prev_ids.as_ref().is_none_or(|p| p.contains(x))
                && !renamed.iter().any(|(_, b)| b == *x)
        })
        .cloned()
        .collect();
    let options = Options {
        version: None,
        text: Some(d.text.trim().to_string()).filter(|t| !t.is_empty()),
        date: None,
        renamed: renamed.iter().map(|(a, b)| format!("{a}={b}")).collect(),
        fixed: fixed.clone(),
        id: id.clone(),
        url: url.clone(),
        signers: keys.iter().map(|k| public(k)).collect::<Result<_>>()?,
    };
    let made = rel::make(&text, &current, previous.as_ref(), &options)?;
    let version = made.version.clone();
    let new = mncf::load(made.text.as_bytes(), cx.trust)?;

    // the file itself
    let errors: Vec<String> = new
        .cheats
        .iter()
        .filter_map(|c| {
            c.problem
                .as_ref()
                .map(|p| format!("{}: {}", c.name.as_deref().unwrap_or(&c.id), p))
        })
        .collect();
    let label = format!(
        "mncf/1 valid, {} error{}",
        errors.len(),
        if errors.len() == 1 { "" } else { "s" }
    );
    let mut detail = errors.clone();
    detail.extend(new.warnings.iter().map(|w| format!("warning {}", w)));
    checks.insert(
        0,
        row(label, if errors.is_empty() { "ok" } else { "bad" }, detail),
    );
    checks.extend(code_checks(&current, cx, &mut notes));

    let prev_kids = previous
        .as_ref()
        .map(|p| p.signature.key_ids.clone())
        .unwrap_or_default();
    match &previous {
        Some(p) => {
            let reason = update::check(p, made.text.as_bytes(), cx.trust).reason;
            checks.extend(version_checks(
                &reason,
                &version,
                p.file_version.as_deref(),
                p.id.as_deref(),
                &p.signature,
                &keys,
                &revoked,
            ));
        }
        None => {
            checks.push(row(
                format!("A first version, v{version}: nothing it must be newer than"),
                "ok",
                vec![],
            ));
            match new.id.as_deref() {
                Some(i) => checks.push(row(format!("Id: {i}"), "ok", vec![])),
                None => checks.push(row(
                    "No id",
                    "warn",
                    vec!["Give it an id, so that runtimes can tell its versions apart".into()],
                )),
            }
        }
    }
    // the command line's wording ("--renamed", "give --text") is said by the screen in its own words
    notes.extend(
        made.notes
            .iter()
            .filter(|n| !n.contains("--") && !n.starts_with("warning "))
            .cloned(),
    );

    // what changed
    let name_in = |f: &MncfFile, id: &str| {
        f.cheat(id)
            .and_then(|c| c.name.clone())
            .unwrap_or_else(|| id.to_string())
    };
    let e = &made.entry;
    let mut changes: Vec<Change> = Vec::new();
    if let Some(p) = &previous {
        for b in new.builds.iter().filter(|b| p.build(&b.key).is_none()) {
            changes.push(Change {
                kind: "added",
                id: format!("build {}", b.version),
                name: format!("Game version {}", b.version),
                was: None,
            });
        }
    }
    let ch = |kind, id: &str, name: String, was| Change {
        kind,
        id: id.to_string(),
        name,
        was,
    };
    changes.extend(
        e.added
            .iter()
            .map(|x| ch("added", x, name_in(&new, x), None)),
    );
    changes.extend(
        e.fixed
            .iter()
            .map(|x| ch("fixed", x, name_in(&new, x), None)),
    );
    if let Some(p) = &previous {
        changes.extend(e.renamed.iter().map(|(a, b)| {
            // the old name, or the old id where the name stayed
            let was = Some(name_in(p, a)).filter(|w| *w != name_in(&new, b));
            ch(
                "renamed",
                b,
                name_in(&new, b),
                was.or_else(|| Some(a.clone())),
            )
        }));
        changes.extend(
            e.removed
                .iter()
                .map(|x| ch("removed", x, name_in(p, x), None)),
        );
        for b in p.builds.iter().filter(|b| new.build(&b.key).is_none()) {
            changes.push(Change {
                kind: "removed",
                id: format!("build {}", b.version),
                name: format!("Game version {}", b.version),
                was: None,
            });
        }
    }
    let hints = match &previous {
        Some(p) => e
            .removed
            .iter()
            .filter_map(|r| {
                let n = p.cheat(r)?.name.clone()?;
                let a = e
                    .added
                    .iter()
                    .find(|a| new.cheat(a).and_then(|c| c.name.as_deref()) == Some(&n))?;
                Some(Hint {
                    removed: r.clone(),
                    added: a.clone(),
                    name: n,
                })
            })
            .collect(),
        None => vec![],
    };
    let kept = cheat_items(&new)
        .into_iter()
        .filter(|c| !e.added.contains(&c.id) && !e.renamed.iter().any(|(_, b)| *b == c.id))
        .filter(|c| prev_ids.as_ref().is_none_or(|p| p.contains(&c.id)))
        .collect();
    let live = live_kids(&prev_kids, &revoked.keys);
    let key_note = key_note(
        previous
            .as_ref()
            .map(|p| (live.as_slice(), p.file_version.as_deref())),
        &keys,
        &version,
    );
    let problems = checks.iter().filter(|c| c.state == "bad").count();
    Ok(FilePlan {
        preview: Preview {
            version: version.clone(),
            previous_version: previous.as_ref().and_then(|p| p.file_version.clone()),
            previous_key_ids: prev_kids,
            previous_signature: previous.as_ref().map(|p| p.signature.result.clone()),
            changes,
            hints,
            kept,
            checks,
            problems,
            notes,
            key_note,
            id: new.id.clone(),
            url: new.update.as_ref().map(|u| u.url.clone()),
            file_name: file_name(path),
        },
        made,
        previous,
        version,
        by_hand: !revoked.keys.is_empty(),
    })
}

/// A plan for a pack: its files' bytes and the request `pack_bytes` takes.
struct PackPlan {
    preview: Preview,
    files: Vec<(String, Vec<u8>)>,
    previous: Option<Pack>,
    request: PackRequest,
    /// As [`FilePlan::by_hand`].
    by_hand: bool,
}

/// Whether a pack's file path ends in a name every system can write when the file is copied out.
fn path_ok(p: &str) -> bool {
    let last = p.rsplit('/').next().unwrap_or_default();
    valid_path(p)
        && p != "pack.toml"
        && crate::library::plain_name(last)
        && last.to_ascii_lowercase().ends_with(".mncf")
}

/// The bytes of a pack read for a release.
fn read_pack_bytes(path: &Path) -> Result<Vec<u8>> {
    if !path
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("mncp"))
    {
        return Err(Error::Value(format!("{} is not a pack", path.display())));
    }
    read_limited(path, mncf::pack::MAX_TOTAL)
}

/// A pack read for a release, its signature checked against the player's keys and the authors they trust.
fn read_trusted_pack(path: &Path, trust: Option<&TrustList>) -> Result<Pack> {
    Ok(read_pack(&read_pack_bytes(path)?, trust)?)
}

/// A new version of a pack never replaces a newer or the same version on disk, nor one with another id.
fn on_disk_checks(
    on_disk: Option<&Pack>,
    path: Option<&Path>,
    version: &str,
    id: Option<&str>,
) -> Vec<CheckRow> {
    let (Some(p), Some(path)) = (on_disk, path) else {
        return vec![];
    };
    let mut out = Vec::new();
    if p.file_version.is_some() && !update::above(Some(version), p.file_version.as_deref()) {
        out.push(row(
            format!("Newer than the pack it replaces, {}", v(p.file_version.as_deref())),
            "bad",
            vec![format!(
                "v{version} is not above {}, the version in {} now: pick that version as the one players have",
                v(p.file_version.as_deref()),
                file_name(path)
            )],
        ));
    }
    if p.id.is_some() && id != p.id.as_deref() {
        out.push(row(
            "The same id as the pack it replaces",
            "bad",
            vec![format!(
                "{} has the id {}: a version without it, or with another, would be a new pack",
                file_name(path),
                p.id.as_deref().unwrap_or_default()
            )],
        ));
    }
    out
}

/// Why the version players have cannot stand for one: changed after it was signed, or signed by a revoked key.
fn broken_signature(result: &str) -> Option<&'static str> {
    match result {
        "invalid" => Some("it was changed after it was signed: its signature does not verify"),
        "revoked" => Some("it is signed by a key that is revoked"),
        _ => None,
    }
}

/// The key ids of a version that a new one can carry on from: all but the player's own revoked keys.
fn live_kids(kids: &[String], revoked: &[&KeyInfo]) -> Vec<String> {
    kids.iter()
        .filter(|k| !revoked.iter().any(|r| &r.key_id == *k))
        .cloned()
        .collect()
}

/// "key Mine", or "keys Mine and Old".
fn key_words(keys: &[&KeyInfo]) -> String {
    format!(
        "key{} {}",
        if keys.len() == 1 { "" } else { "s" },
        names(keys)
    )
}

/// What [`own_revoked`] found: the player's own revoked keys that alone make a version `revoked`, and the player's
/// current keys that signed it too. Empty `keys`: not the case.
#[derive(Default)]
struct OwnRevoked<'a> {
    keys: Vec<&'a KeyInfo>,
    current: Vec<&'a KeyInfo>,
}

/// The player's own revoked keys that alone make a version `revoked`: with them trusted again it verifies with their
/// public keys of `keys.toml`. The player revoked them, so the player may still make a new version of it, signed with a
/// current key, after checking what it holds. Empty where a key of someone else is revoked, or the version does not
/// verify. `check` gives the version's signature against a trust list, from the bytes already read.
fn own_revoked<'a>(
    cx: &Context<'a>,
    sig: &SignatureResult,
    check: impl FnOnce(&TrustList) -> Option<SignatureResult>,
) -> OwnRevoked<'a> {
    let mine: Vec<&KeyInfo> = cx
        .keys
        .iter()
        .filter(|k| k.state == "revoked" && sig.key_ids.contains(&k.key_id))
        .collect();
    if sig.result != "revoked" || mine.is_empty() {
        return OwnRevoked::default();
    }
    let mut lifted = cx.trust.cloned().unwrap_or_default();
    let mut publics = Vec::new();
    for k in &mine {
        let Ok(key) = public(k) else {
            return OwnRevoked::default();
        };
        lifted.revoked.remove(&k.key_id);
        lifted.trust(&k.name, key);
        publics.push((k.key_id.clone(), key));
    }
    // each line verified with the player's own key, never with another trusted key that shares its 64-bit id
    let ok = check(&lifted)
        .is_some_and(|s| s.result == "verified" && publics.iter().all(|p| s.verified.contains(p)));
    if !ok {
        return OwnRevoked::default();
    }
    let current = cx
        .keys
        .iter()
        .filter(|k| {
            (k.state == "active" || k.state == "handing-over") && sig.key_ids.contains(&k.key_id)
        })
        .collect();
    OwnRevoked {
        keys: mine,
        current,
    }
}

/// The check that a version the new one is made from is whole. Changed after it was signed, or signed by a key someone
/// else revoked, blocks; signed by the player's own revoked key is said, for the player to look at it first.
fn whole_check(label: &str, what: String, result: &str, revoked: &[&KeyInfo]) -> Option<CheckRow> {
    let why = broken_signature(result)?;
    Some(if revoked.is_empty() {
        row(label, "bad", vec![format!("{what}: {why}")])
    } else {
        row(
            label,
            "warn",
            vec![format!(
                "{what} is signed by your revoked {}: check what it holds before you sign it again",
                key_words(revoked)
            )],
        )
    })
}

/// [`own_revoked`] for a pack, from the bytes it was read from.
fn pack_revoked<'a>(cx: &Context<'a>, p: &Pack, bytes: &[u8]) -> OwnRevoked<'a> {
    own_revoked(cx, &p.signature, |t| {
        read_pack(bytes, Some(t)).ok().map(|x| x.signature)
    })
}

/// [`own_revoked`] for a cheat file, from its bytes.
fn file_revoked<'a>(cx: &Context<'a>, f: &MncfFile, bytes: &[u8]) -> OwnRevoked<'a> {
    own_revoked(cx, &f.signature, |t| {
        mncf::load(bytes, Some(t)).ok().map(|x| x.signature)
    })
}

fn plan_pack(d: &Draft, cx: &Context) -> Result<PackPlan> {
    let mut packs = Packs::default();
    // the pack a new version replaces: its version, id and address are where the new one starts
    let disk_bytes = d.path.as_deref().map(read_pack_bytes).transpose()?;
    let on_disk: Option<Pack> = match &disk_bytes {
        Some(b) => Some(read_pack(b, cx.trust)?),
        None => None,
    };
    let prev_bytes = match &d.previous {
        Some(s) if s.in_pack.is_some() => {
            return Err(Error::Value(
                "the version players have of a pack is a pack".into(),
            ))
        }
        Some(s) if Some(&s.path) != d.path.as_ref() => Some(read_pack_bytes(&s.path)?),
        _ => disk_bytes.clone(),
    };
    let previous: Option<Pack> = match &prev_bytes {
        Some(b) if d.previous.is_some() => Some(read_pack(b, cx.trust)?),
        _ => on_disk.clone(),
    };
    // what is checked here is what the files come from: never a second read of the file
    for (path, p) in [
        (d.path.as_ref(), &on_disk),
        (d.previous.as_ref().map(|s| &s.path), &previous),
    ] {
        if let (Some(path), Some(p)) = (path, p) {
            packs.0.insert(path.clone(), p.clone());
        }
    }
    let keys = chosen(cx, &d.keys)?;
    let mut checks = Vec::new();
    let mut notes = Vec::new();
    let had_id = previous.as_ref().is_some_and(|p| p.id.is_some());
    let (id, url) = id_and_url(d, had_id, &mut checks);
    let revoked = match (&previous, &prev_bytes) {
        (Some(p), Some(b)) => pack_revoked(cx, p, b),
        _ => OwnRevoked::default(),
    };
    if let Some(p) = &previous {
        checks.extend(whole_check(
            "The version players have checks out",
            v(p.file_version.as_deref()),
            &p.signature.result,
            &revoked.keys,
        ));
    }
    // the pack on disk gives the bytes of the files it keeps: it must check out too where an older copy is picked
    if let (Some(p), Some(b), Some(path)) = (&on_disk, &disk_bytes, d.path.as_deref()) {
        if d.previous.as_ref().is_some_and(|s| s.path != path) {
            checks.extend(whole_check(
                "The pack it replaces checks out",
                file_name(path),
                &p.signature.result,
                &pack_revoked(cx, p, b).keys,
            ));
        }
    }
    let name = d.name.trim().to_string();
    if name.is_empty() {
        checks.push(row(
            "The pack has a name",
            "bad",
            vec!["A pack needs a name players read".into()],
        ));
    }

    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut loaded: Vec<(String, MncfFile)> = Vec::new();
    let mut errors = Vec::new();
    // each file's own signature, as for the version players have: signing it into the pack vouches for it
    let (mut sig_bad, mut sig_warn) = (Vec::new(), Vec::new());
    for it in &d.files {
        if !path_ok(&it.path) {
            errors.push(format!("{:?} cannot be a file's path in a pack", it.path));
            continue;
        }
        // Windows and macOS file systems take A.mncf and a.mncf as one file: a pack never holds both
        if let Some((p, _)) = files
            .iter()
            .find(|(p, _)| p.to_lowercase() == it.path.to_lowercase())
        {
            errors.push(if *p == it.path {
                format!("Two files are named {}", it.path)
            } else {
                format!("{} and {} differ only in capitals", p, it.path)
            });
            continue;
        }
        match packs.bytes(&it.from).and_then(|b| {
            mncf::load(&b, cx.trust)
                .map(|f| (b, f))
                .map_err(Error::from)
        }) {
            Ok((b, f)) => {
                errors.extend(f.cheats.iter().filter_map(|c| {
                    c.problem
                        .as_ref()
                        .map(|p| format!("{}: {}: {}", it.path, c.id, p))
                }));
                let own = file_revoked(cx, &f, &b);
                if let Some(r) = whole_check("", it.path.clone(), &f.signature.result, &own.keys) {
                    if r.state == "bad" {
                        sig_bad.extend(r.detail);
                    } else {
                        sig_warn.extend(r.detail);
                    }
                }
                // runtimes tell a file's versions apart by its id: a pack holds each id once
                if let Some((other, _)) =
                    loaded.iter().find(|(_, x)| x.id.is_some() && x.id == f.id)
                {
                    errors.push(format!(
                        "{} and {} are both {}: keep one",
                        other,
                        it.path,
                        f.id.as_deref().unwrap_or_default()
                    ));
                }
                files.push((it.path.clone(), b));
                loaded.push((it.path.clone(), f));
            }
            Err(e) => errors.push(format!("{}: {}", it.path, e)),
        }
    }
    if !sig_bad.is_empty() || !sig_warn.is_empty() {
        let state = if sig_bad.is_empty() { "warn" } else { "bad" };
        sig_bad.extend(sig_warn);
        checks.push(row("Every file's signature checks out", state, sig_bad));
    }
    if d.files.is_empty() {
        checks.push(row(
            "The pack holds at least one file",
            "bad",
            vec!["Add the cheat files it holds".into()],
        ));
    }
    let label = format!(
        "Every file mncf/1 valid, {} error{}",
        errors.len(),
        if errors.len() == 1 { "" } else { "s" }
    );
    // no files yet is said by its own check below, not by a valid one here
    if !d.files.is_empty() {
        checks.insert(
            0,
            row(label, if errors.is_empty() { "ok" } else { "bad" }, errors),
        );
    }

    let renamed: Vec<(String, String)> = match &previous {
        Some(p) => d
            .renamed
            .iter()
            .filter(|(a, b)| {
                p.files.iter().any(|f| &f.path == a)
                    && !files.iter().any(|(x, _)| x == a)
                    && files.iter().any(|(x, _)| x == b)
                    && !p.files.iter().any(|f| &f.path == b)
            })
            .cloned()
            .collect(),
        None => vec![],
    };
    let fixed: Vec<String> = d
        .fixed
        .iter()
        .filter(|x| {
            files.iter().any(|(p, _)| p == *x)
                && previous
                    .as_ref()
                    .is_none_or(|p| p.files.iter().any(|f| &f.path == *x))
        })
        .cloned()
        .collect();
    let request = PackRequest {
        name: name.clone(),
        authors: d
            .authors
            .iter()
            .map(|a| a.trim().to_string())
            .filter(|a| !a.is_empty())
            .collect(),
        about: Some(d.about.trim().to_string()).filter(|a| !a.is_empty()),
        file_version: previous.is_none().then(|| "1".to_string()),
        id: id.clone(),
        url: url.clone(),
        text: Some(d.text.trim().to_string()).filter(|t| !t.is_empty()),
        renamed: renamed.iter().map(|(a, b)| format!("{a}={b}")).collect(),
        fixed: fixed.clone(),
        ..PackRequest::default()
    };
    // a new pack without a name has no file name yet
    let target_name = match &d.path {
        Some(p) => file_name(p),
        None if name.is_empty() => String::new(),
        None => format!("{}.mncp", stem(&name)),
    };
    let next = match &previous {
        Some(p) => rel::next_version(p.file_version.as_deref()),
        None => "1".into(),
    };
    let preview_of = |checks: Vec<CheckRow>, notes: Vec<String>| {
        let problems = checks.iter().filter(|c| c.state == "bad").count();
        Preview {
            version: next.clone(),
            previous_version: previous.as_ref().and_then(|p| p.file_version.clone()),
            previous_key_ids: previous
                .as_ref()
                .map(|p| p.signature.key_ids.clone())
                .unwrap_or_default(),
            previous_signature: previous.as_ref().map(|p| p.signature.result.clone()),
            changes: vec![],
            hints: vec![],
            kept: vec![],
            checks,
            problems,
            notes,
            key_note: key_note(None, &keys, "1"),
            id: id.clone(),
            url: url.clone(),
            file_name: target_name.clone(),
        }
    };
    if name.is_empty() || files.is_empty() || files.len() != d.files.len() {
        checks.extend(on_disk_checks(
            on_disk.as_ref(),
            d.path.as_deref(),
            &next,
            previous.as_ref().and_then(|p| p.id.as_deref()),
        ));
        // nothing to make a pack of yet: say what is missing
        return Ok(PackPlan {
            preview: preview_of(checks, notes),
            files,
            previous,
            request,
            by_hand: !revoked.keys.is_empty(),
        });
    }
    let (data, version) = pack_bytes(&files, previous.as_ref(), &request, &[])?;
    let version = version.unwrap_or_else(|| "1".into());
    let new = read_pack(&data, None)?;
    checks.extend(on_disk_checks(
        on_disk.as_ref(),
        d.path.as_deref(),
        &version,
        new.id.as_deref(),
    ));
    let prev_kids = previous
        .as_ref()
        .map(|p| p.signature.key_ids.clone())
        .unwrap_or_default();
    match &previous {
        Some(p) => {
            let reason = update::check_pack(p, &data, None).reason;
            checks.extend(version_checks(
                &reason,
                &version,
                p.file_version.as_deref(),
                p.id.as_deref(),
                &p.signature,
                &keys,
                &revoked,
            ));
        }
        None => {
            checks.push(row(
                format!("A first version, v{version}: nothing it must be newer than"),
                "ok",
                vec![],
            ));
            if new.id.is_none() {
                checks.push(row(
                    "No id",
                    "warn",
                    vec!["Give it an id, so that runtimes can tell its versions apart".into()],
                ));
            }
        }
    }
    if url.is_some() && new.id.is_none() {
        checks.push(row(
            "An address needs an id",
            "bad",
            vec!["Give the pack an id, so that runtimes can tell its versions apart".into()],
        ));
    }
    notes.extend(new.warnings.iter().map(|w| format!("warning {}", w)));

    let name_of = |path: &str, list: &[(String, MncfFile)]| {
        list.iter()
            .find(|(p, _)| p == path)
            .map(|(_, f)| f.name.clone())
            .unwrap_or_else(|| path.to_string())
    };
    let prev_loaded: Vec<(String, MncfFile)> = previous.as_ref().map_or(vec![], |p| {
        p.files
            .iter()
            .filter_map(|f| Some((f.path.clone(), mncf::load(f.data.as_deref()?, None).ok()?)))
            .collect()
    });
    let mut changes = Vec::new();
    let mut hints = Vec::new();
    if let (Some(e), Some(_)) = (new.changes.first(), &previous) {
        let ch = |kind, id: &str, name: String, was| Change {
            kind,
            id: id.to_string(),
            name,
            was,
        };
        changes.extend(
            e.added
                .iter()
                .map(|x| ch("added", x, name_of(x, &loaded), None)),
        );
        changes.extend(
            e.fixed
                .iter()
                .map(|x| ch("fixed", x, name_of(x, &loaded), None)),
        );
        changes.extend(
            e.renamed
                .iter()
                .map(|(a, b)| ch("renamed", b, name_of(b, &loaded), Some(a.clone()))),
        );
        changes.extend(
            e.removed
                .iter()
                .map(|x| ch("removed", x, name_of(x, &prev_loaded), None)),
        );
        // a file that changed in place: the same path with other bytes
        for (p, b) in &files {
            let before = previous
                .as_ref()
                .and_then(|pk| pk.files.iter().find(|f| &f.path == p));
            if let Some(f) = before.filter(|f| f.data.as_deref() != Some(b.as_slice())) {
                let was = f
                    .data
                    .as_deref()
                    .and_then(|d| mncf::load(d, None).ok())
                    .and_then(|m| m.file_version);
                let now = loaded
                    .iter()
                    .find(|(x, _)| x == p)
                    .and_then(|(_, m)| m.file_version.clone());
                if !e.fixed.contains(p) {
                    changes.push(Change {
                        kind: "changed",
                        id: p.clone(),
                        name: name_of(p, &loaded),
                        was: match (was, now) {
                            (Some(a), Some(b)) if a != b => Some(format!("v{a} to v{b}")),
                            _ => None,
                        },
                    });
                }
            }
        }
        let id_of = |path: &str, list: &[(String, MncfFile)]| {
            list.iter()
                .find(|(p, _)| p == path)
                .and_then(|(_, f)| f.id.clone())
        };
        for r in &e.removed {
            if let Some(rid) = id_of(r, &prev_loaded) {
                if let Some(a) = e
                    .added
                    .iter()
                    .find(|a| id_of(a, &loaded).as_deref() == Some(rid.as_str()))
                {
                    hints.push(Hint {
                        removed: r.clone(),
                        added: a.clone(),
                        name: name_of(a, &loaded),
                    });
                }
            }
        }
    }
    let kept = files
        .iter()
        .filter(|(p, _)| {
            previous
                .as_ref()
                .is_some_and(|pk| pk.files.iter().any(|f| &f.path == p))
        })
        .map(|(p, _)| Item {
            id: p.clone(),
            name: name_of(p, &loaded),
        })
        .collect();
    let mut preview = preview_of(checks, notes);
    preview.version = version.clone();
    preview.changes = changes;
    preview.hints = hints;
    preview.kept = kept;
    preview.id = new.id.clone();
    preview.url = new.update.as_ref().map(|u| u.url.clone());
    let live = live_kids(&prev_kids, &revoked.keys);
    preview.key_note = key_note(
        previous
            .as_ref()
            .map(|p| (live.as_slice(), p.file_version.as_deref())),
        &keys,
        &version,
    );
    Ok(PackPlan {
        preview,
        files,
        previous,
        request,
        by_hand: !revoked.keys.is_empty(),
    })
}

pub fn preview(d: &Draft, cx: &Context) -> Result<Preview> {
    if d.pack {
        plan_pack(d, cx).map(|p| p.preview)
    } else {
        plan_file(d, cx).map(|p| p.preview)
    }
}

// ---- writing ----

/// What a release wrote.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Written {
    /// Where the new version is: the file it was made from, or for a new pack the file in the folder.
    pub path: PathBuf,
    /// The copy in the folder the player picked, where there is one beside `path`.
    pub copy: Option<PathBuf>,
    pub version: String,
    pub signed_by: Vec<String>,
    /// What the read back found: the signature and the version.
    pub lines: Vec<String>,
    /// Packs that got the new version too: (path, version).
    pub packs: Vec<(PathBuf, String)>,
    /// Packs that could not take it, with why. The file's release stands.
    pub pack_errors: Vec<String>,
    /// Why the copy into the folder was not written, where it was not. The release over the file stands.
    pub copy_error: Option<String>,
}

/// What a write did: it wrote, or it found a file where the copy would go and asks first.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum Outcome {
    Written(Written),
    #[serde(rename_all = "camelCase")]
    Exists {
        path: PathBuf,
        version: Option<String>,
    },
}

/// Reads back what was written and checks it as a runtime would: the same bytes, the version, every key's signature.
fn verify(
    path: &Path,
    data: &[u8],
    version: &str,
    kids: &[String],
    trust: Option<&TrustList>,
    pack: bool,
) -> Result<Vec<String>> {
    let back = std::fs::read(path).map_err(|e| io_error(path, &e))?;
    if back != data {
        return Err(Error::Io(format!(
            "{}: the file on disk is not what was written",
            path.display()
        )));
    }
    let (sig, found) = if pack {
        let p = read_pack(&back, trust)?;
        if !p.usable() || p.files.iter().any(|f| f.status != "ok") {
            return Err(Error::Io(format!(
                "{}: the pack does not read back whole",
                path.display()
            )));
        }
        (p.signature, p.file_version)
    } else {
        let f = mncf::load(&back, trust)?;
        (f.signature, f.file_version)
    };
    if found.as_deref() != Some(version) {
        return Err(Error::Io(format!(
            "{}: reads back as version {}, not {}",
            path.display(),
            found.as_deref().unwrap_or("none"),
            version
        )));
    }
    if let Some(k) = kids.iter().find(|k| sig.verified_key(k).is_none()) {
        return Err(Error::Key(format!(
            "{}: the signature of key {} does not verify",
            path.display(),
            k
        )));
    }
    let mut lines = vec![format!("{}: version {}", file_name(path), version)];
    lines.push(if kids.is_empty() {
        "not signed".to_string()
    } else {
        format!(
            "signature {}{}",
            sig.result,
            if sig.signers.is_empty() {
                String::new()
            } else {
                format!(" by {}", sig.signers.join(", "))
            }
        )
    });
    Ok(lines)
}

/// Writes data where the old bytes were (or none), reads it back, and puts the old bytes back when the read back fails.
fn write_checked(
    path: &Path,
    data: &[u8],
    check: impl Fn() -> Result<Vec<String>>,
) -> Result<Vec<String>> {
    let before = match std::fs::read(path) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(io_error(path, &e)),
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| io_error(dir, &e))?;
    }
    write_atomic(path, data)?;
    check().map_err(|e| {
        let back = match &before {
            Some(b) => write_atomic(path, b),
            None => std::fs::remove_file(path).map_err(|e| io_error(path, &e)),
        };
        match back {
            Ok(()) => e,
            Err(b) => Error::Io(format!(
                "{e}; and the old bytes could not be put back ({b}): check {} by hand",
                path.display()
            )),
        }
    })
}

fn version_there(path: &Path, pack: bool) -> Option<String> {
    if pack {
        read_pack(&read_limited(path, mncf::pack::MAX_TOTAL).ok()?, None)
            .ok()?
            .file_version
    } else {
        mncf::load(&read_limited(path, mncf::MAX_FILE).ok()?, None)
            .ok()?
            .file_version
    }
}

/// The secrets of the keys picked, in the order of the key list.
fn seeds(
    cx: &Context,
    keys: &Keys,
    ids: &[String],
) -> Result<(Vec<String>, Vec<String>, Vec<Seed>)> {
    let mut kids = Vec::new();
    let mut names = Vec::new();
    let mut seeds = Vec::new();
    for k in chosen(cx, ids)? {
        let (name, seed) = keys.signing_secret(&k.key_id)?;
        kids.push(k.key_id.clone());
        names.push(name);
        seeds.push(seed);
    }
    Ok((kids, names, seeds))
}

/// Whether the player may make the next version of a pack beside a file's release: unsigned, or verified by one of the
/// player's own keys, and every file whole. Anything else is refused, so that a pack someone changed or made to look
/// like the player's is never signed with the player's key.
pub fn pack_usable(pack: &Pack, own: &[String]) -> Result<()> {
    let sig = &pack.signature;
    let mine = sig.result == "verified" && sig.verified.iter().any(|(k, _)| own.contains(k));
    if sig.result != "unsigned" && !mine {
        return Err(Error::Value(match sig.result.as_str() {
            "invalid" => "it was changed after it was signed".into(),
            "revoked" => "it is signed by a revoked key".into(),
            _ => "it is not signed by one of your keys".into(),
        }));
    }
    if let Some(f) = pack
        .files
        .iter()
        .find(|f| f.status != "ok" || f.data.is_none())
    {
        return Err(Error::Value(format!("{} in it is {}", f.path, f.status)));
    }
    Ok(())
}

/// Whether each pack can take the new version of a file: what "Also update a pack" may tick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PackUse {
    pub path: PathBuf,
    /// None where it can; else why not.
    pub why: Option<String>,
}

pub fn packs_usable(paths: &[PathBuf], trust: Option<&TrustList>, own: &[String]) -> Vec<PackUse> {
    paths
        .iter()
        .map(|p| PackUse {
            path: p.clone(),
            why: read_trusted_pack(p, trust)
                .and_then(|pk| pack_usable(&pk, own))
                .err()
                .map(|e| e.to_string()),
        })
        .collect()
}

/// What signs a pack beside a file's release: the secrets and key ids picked, and the ids of all the player's keys.
struct Signing<'a> {
    seeds: &'a [Seed],
    kids: &'a [String],
    own: &'a [String],
}

/// Puts the new version of a file into a pack that holds an older one, as a new version of the pack.
fn update_pack(
    pack_path: &Path,
    file: &MncfFile,
    data: &[u8],
    text: &str,
    signing: &Signing,
    trust: Option<&TrustList>,
) -> Result<String> {
    let Signing { seeds, kids, own } = *signing;
    let id = file
        .id
        .as_deref()
        .ok_or_else(|| Error::Value("a file without an id cannot be found in a pack".into()))?;
    let pack = read_trusted_pack(pack_path, trust)?;
    pack_usable(&pack, own)?;
    let mut found = false;
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for f in &pack.files {
        let bytes = f.data.clone().ok_or_else(|| {
            Error::Value(format!(
                "{} in {} cannot be read",
                f.path,
                file_name(pack_path)
            ))
        })?;
        let there = mncf::load(&bytes, None)
            .ok()
            .filter(|m| m.id.as_deref() == Some(id));
        if let Some(m) = &there {
            // never back to an older version of the file than the pack holds
            if !update::above(file.file_version.as_deref(), m.file_version.as_deref()) {
                return Err(Error::Value(format!(
                    "{} holds {} of {} already, not older than this one",
                    pack_path.display(),
                    v(m.file_version.as_deref()),
                    id
                )));
            }
            found = true;
        }
        files.push((
            f.path.clone(),
            if there.is_some() {
                data.to_vec()
            } else {
                bytes
            },
        ));
    }
    if !found {
        return Err(Error::Value(format!(
            "{} holds no version of {}",
            pack_path.display(),
            id
        )));
    }
    let words = format!(
        "{} v{}",
        file.name,
        file.file_version.as_deref().unwrap_or("?")
    );
    let request = PackRequest {
        name: pack.name.clone(),
        authors: pack.authors.clone(),
        about: pack.about.clone(),
        text: Some(if text.trim().is_empty() {
            format!("{words}.")
        } else {
            format!("{words}: {}", text.trim())
        }),
        ..PackRequest::default()
    };
    let (new, version) = pack_bytes(&files, Some(&pack), &request, seeds)?;
    let version = version.unwrap_or_default();
    let check = update::check_pack(&pack, &new, trust);
    if !check.ok() {
        return Err(Error::Value(format!(
            "runtimes would not take it as a new version of the pack: {}{}",
            check.reason,
            rel::why(&check.reason)
        )));
    }
    write_checked(pack_path, &new, || {
        verify(pack_path, &new, &version, kids, trust, true)
    })?;
    Ok(version)
}

/// Whether a runtime's update check lets the release stand: it passes, the version before had no id (runtimes take the
/// new one as a new file), or only the signer differs where the player's own revoked key signed the version before
/// (the screen said players add it by hand).
fn taken(reason: &str, no_id: bool, by_hand: bool) -> bool {
    reason.is_empty() || no_id || (by_hand && reason == "update:signer")
}

/// Makes, signs and writes the release: over the file it was made from and, with `folder`, a copy there (a new pack
/// only goes into the folder). A file in the folder is replaced only with `replace`; without it the write stops before
/// anything is written or any secret is read, and says what is there.
pub fn write(
    d: &Draft,
    cx: &Context,
    keys: &Keys,
    history: &Path,
    folder: Option<&Path>,
    replace: bool,
) -> Result<Outcome> {
    enum Plan {
        File(Box<FilePlan>),
        Pack(Box<PackPlan>),
    }
    let plan = if d.pack {
        Plan::Pack(Box::new(plan_pack(d, cx)?))
    } else {
        Plan::File(Box::new(plan_file(d, cx)?))
    };
    let preview = match &plan {
        Plan::File(p) => &p.preview,
        Plan::Pack(p) => &p.preview,
    };
    stop_on_problems(preview)?;
    let in_place = if d.pack && d.path.is_none() {
        None
    } else {
        d.path.clone()
    };
    let copy = folder
        .map(|f| f.join(&preview.file_name))
        .filter(|c| in_place.as_deref() != Some(c.as_path()));
    let main = match (&in_place, &copy) {
        (Some(p), _) | (None, Some(p)) => p.clone(),
        (None, None) => return Err(Error::Value("pick a folder for the new pack".into())),
    };
    for there in [in_place.is_none().then_some(&main), copy.as_ref()]
        .into_iter()
        .flatten()
    {
        if there.exists() && !replace {
            return Ok(Outcome::Exists {
                path: there.clone(),
                version: version_there(there, d.pack),
            });
        }
    }
    let id = preview.id.clone();
    let (kids, names, s) = seeds(cx, keys, &d.keys)?;
    let (data, version, previous_ok) = match &plan {
        Plan::File(p) => {
            let data = rel::sign(&p.made.text, &s);
            let ok = p.previous.as_ref().map(|pv| {
                let c = update::check(pv, &data, cx.trust);
                (taken(&c.reason, pv.id.is_none(), p.by_hand), c.reason)
            });
            (data, p.version.clone(), ok)
        }
        Plan::Pack(p) => {
            let (data, version) = pack_bytes(&p.files, p.previous.as_ref(), &p.request, &s)?;
            let ok = p.previous.as_ref().map(|pv| {
                let c = update::check_pack(pv, &data, cx.trust);
                (taken(&c.reason, pv.id.is_none(), p.by_hand), c.reason)
            });
            (data, version.unwrap_or_else(|| "1".into()), ok)
        }
    };
    if let Some((false, reason)) = previous_ok {
        return Err(Error::Release(format!(
            "runtimes would not take it as a new version: {}{}",
            reason,
            rel::why(&reason)
        )));
    }
    let check = |p: &Path| verify(p, &data, &version, &kids, cx.trust, d.pack);
    let mut lines = write_checked(&main, &data, || check(&main))?;
    // the release over the file stands once it is written: a copy that fails is said, and the rest goes on
    let mut copy_error = None;
    let copy = match copy.filter(|c| *c != main) {
        Some(c) => match write_checked(&c, &data, || check(&c)) {
            Ok(l) => {
                // the copy reads back as the file did: its lines only where they differ
                for x in l {
                    if !lines.contains(&x) {
                        lines.push(x);
                    }
                }
                Some(c)
            }
            Err(e) => {
                copy_error = Some(format!("{}: {}", c.display(), e));
                None
            }
        },
        None => None,
    };
    // the history: what the next release takes as the version players have
    if let Some(id) = &id {
        let dir = history_folder(history, id);
        let name = format!(
            "{}-v{}.{}",
            stem(
                &main
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ),
            stem(&version),
            if d.pack { "mncp" } else { "mncf" }
        );
        let kept = std::fs::create_dir_all(&dir)
            .map_err(|e| io_error(&dir, &e))
            .and_then(|()| write_atomic(&dir.join(&name), &data));
        if let Err(e) = kept {
            lines.push(format!("not kept in the release history: {}", e));
        }
    }
    let mut packs = Vec::new();
    let mut pack_errors = Vec::new();
    if !d.pack && !d.packs.is_empty() {
        let file = mncf::load(&data, cx.trust)?;
        let own: Vec<String> = cx.keys.iter().map(|k| k.key_id.clone()).collect();
        let signing = Signing {
            seeds: &s,
            kids: &kids,
            own: &own,
        };
        for p in &d.packs {
            match update_pack(p, &file, &data, &d.text, &signing, cx.trust) {
                Ok(v) => packs.push((p.clone(), v)),
                Err(e) => pack_errors.push(format!("{}: {}", file_name(p), e)),
            }
        }
    }
    Ok(Outcome::Written(Written {
        path: main,
        copy,
        version,
        signed_by: names,
        lines,
        packs,
        pack_errors,
        copy_error,
    }))
}

fn stop_on_problems(p: &Preview) -> Result<()> {
    if p.problems == 0 {
        return Ok(());
    }
    let what: Vec<&str> = p
        .checks
        .iter()
        .filter(|c| c.state == "bad")
        .map(|c| c.label.as_str())
        .collect();
    Err(Error::Release(format!(
        "the release has problems: {}",
        what.join("; ")
    )))
}

/// The state the commands share.
pub type Shared = Arc<ReleaseState>;

#[cfg(test)]
#[path = "release_tests.rs"]
mod tests;
