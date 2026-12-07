//! What the Settings screen keeps and does: the folders, the player's name as an author and the device question in
//! `settings.json`; the signing keys (public facts in `keys.toml`, secrets in the OS keychain through `mistel-core`'s
//! key store); and the authors the player trusts (`trusted.toml`, a trust list of the spec).
//!
//! Settings own the folders the Library used to keep in `library.json`: [`load`] takes an older `library.json` in once
//! and leaves the file as it was, so that no folder is lost and an older Mistel still finds its own.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use mistel_core::error::{io_error, write_atomic};
use mistel_core::keystore::{Brought, KeyInfo, Keychain, Keys, SecretStore};
use mistel_core::trust::{self, TrustFile, Trusted, TrustedKey};
use mistel_core::{Error, Result};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::library::{Config, Target};

/// Everything the player sets that the backend needs, in `settings.json` in the app's config folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Folders with `.mncf` files and `.mncp` packs.
    pub folders: Vec<PathBuf>,
    /// Folders with dumps of the player's own games.
    pub dump_folders: Vec<PathBuf>,
    /// Places the cheats run from.
    pub targets: Vec<Target>,
    /// Where Release puts new packs and copies of released versions first.
    pub output_folder: Option<PathBuf>,
    /// The player's name, for the authors of a new pack.
    pub author: String,
    /// Ask before cheats signed by a key that is neither the player's own nor trusted go to a device.
    pub ask_unknown_keys: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            folders: vec![],
            dump_folders: vec![],
            targets: vec![],
            output_folder: None,
            author: String::new(),
            ask_unknown_keys: true,
        }
    }
}

fn settings_file(dir: &Path) -> PathBuf {
    dir.join("settings.json")
}

/// The settings; the first time, the folders of an older `library.json`. A file that does not read is an error, never
/// taken as empty, so that a broken file is never written over with nothing.
pub fn load(dir: &Path) -> Result<Settings> {
    let _one = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    load_unlocked(dir)
}

/// One read-change-write of the settings file at a time, so that two windows of work never write over each other's
/// folders (and a first start takes `library.json` over once).
static LOCK: Mutex<()> = Mutex::new(());

fn load_unlocked(dir: &Path) -> Result<Settings> {
    let file = settings_file(dir);
    match std::fs::read(&file) {
        Ok(data) => {
            return serde_json::from_slice(&data)
                .map_err(|e| Error::Value(format!("{}: {}", file.display(), e)))
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(io_error(&file, &e)),
        Err(_) => {}
    }
    let old = dir.join("library.json");
    let config: Config = match std::fs::read(&old) {
        Ok(data) => serde_json::from_slice(&data)
            .map_err(|e| Error::Value(format!("{}: {}", old.display(), e)))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Settings::default()),
        Err(e) => return Err(io_error(&old, &e)),
    };
    let s = Settings {
        folders: config.folders,
        dump_folders: config.dump_folders,
        targets: config.targets,
        ..Settings::default()
    };
    save(dir, &s)?;
    Ok(s)
}

pub fn save(dir: &Path, s: &Settings) -> Result<()> {
    std::fs::create_dir_all(dir).map_err(|e| io_error(dir, &e))?;
    let data = serde_json::to_vec_pretty(s).map_err(|e| Error::Value(e.to_string()))?;
    write_atomic(&settings_file(dir), &data)
}

/// The folders the Library reads, out of the settings.
pub fn library_config(dir: &Path) -> Result<Config> {
    let s = load(dir)?;
    Ok(Config {
        folders: s.folders,
        dump_folders: s.dump_folders,
        targets: s.targets,
    })
}

/// The Library's folders put back into the settings, the rest of them kept.
pub fn set_library_config(dir: &Path, c: &Config) -> Result<()> {
    change(dir, |s| {
        s.folders = c.folders.clone();
        s.dump_folders = c.dump_folders.clone();
        s.targets = c.targets.clone();
    })
    .map(|_| ())
}

/// Changes the settings in one read and write that nothing else comes between; returns them as written.
pub fn change(dir: &Path, f: impl FnOnce(&mut Settings)) -> Result<Settings> {
    let _one = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let mut s = load_unlocked(dir)?;
    f(&mut s);
    save(dir, &s)?;
    Ok(s)
}

/// The settings the Settings screen changes; the folders change through the Library's commands.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Patch {
    #[serde(default, with = "maybe")]
    pub output_folder: Option<Option<PathBuf>>,
    pub author: Option<String>,
    pub ask_unknown_keys: Option<bool>,
}

/// A field that is left out (None) apart from one set to null (Some(None)).
mod maybe {
    use serde::{Deserialize, Deserializer};
    pub fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
        d: D,
    ) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(d).map(Some)
    }
}

pub fn patch(dir: &Path, p: &Patch) -> Result<Settings> {
    change(dir, |s| {
        if let Some(o) = &p.output_folder {
            s.output_folder = o.clone();
        }
        if let Some(a) = &p.author {
            s.author = a.trim().to_string();
        }
        if let Some(k) = p.ask_unknown_keys {
            s.ask_unknown_keys = k;
        }
    })
}

// ---- keys ----

/// Whether the OS keychain answers, and if not, what the player can do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeychainState {
    pub ok: bool,
    pub message: Option<String>,
}

/// Asks the keychain for an entry that is never there: an answer of "none" means it works.
pub fn keychain_state(store: &dyn SecretStore) -> KeychainState {
    match store.get("mistel-keychain-probe") {
        Ok(_) => KeychainState {
            ok: true,
            message: None,
        },
        Err(e) => KeychainState {
            ok: false,
            message: Some(if cfg!(target_os = "linux") {
                format!(
                    "No keychain answers ({e}). Mistel keeps secret keys in the Secret Service: start GNOME Keyring \
                     or KWallet (or install gnome-keyring), then open Settings again. Until then keys are listed but \
                     nothing can be signed."
                )
            } else {
                format!("The keychain does not answer ({e}). Until it does, keys are listed but nothing can be signed.")
            }),
        },
    }
}

/// A key as the Settings screen lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyRow {
    #[serde(flatten)]
    pub info: KeyInfo,
    /// Whether the keychain answers, so that the key can sign. No secret is read for the list: a missing one is said
    /// when it is used.
    pub keychain: bool,
}

pub fn app_keys(dir: &Path) -> Keys {
    Keys::new(dir, Box::new(Keychain::new()))
}

pub fn key_rows(keys: &Keys, keychain_ok: bool) -> Result<Vec<KeyRow>> {
    Ok(keys
        .list()?
        .into_iter()
        .map(|info| KeyRow {
            info,
            keychain: keychain_ok,
        })
        .collect())
}

/// Takes a secret key file of `mistel keygen` into the keychain. A public key file is refused with what to do with it.
/// The text read to tell them apart is wiped; a secret key file is parsed only by the key reader, which wipes it too.
pub fn import(keys: &Keys, path: &Path) -> Result<Brought> {
    let text = trust::read_key_file(path)?;
    let secret = text.lines().any(|l| l.trim_start().starts_with("secret"));
    if !secret && trust::parse_keys(&text, Some("x")).is_ok() {
        return Err(Error::Key(
            "this is a public key: signing needs the secret key file (.key) of mistel keygen. To trust its author, \
             add it under Authors you trust"
                .into(),
        ));
    }
    drop(text);
    keys.import_file(path)
}

/// The largest backup file a restore reads.
const MAX_BACKUP: u64 = 64 * 1024;

/// Writes an encrypted backup of a key where the player asked for it. The passphrase is wiped when it is dropped.
pub fn backup(keys: &Keys, kid: &str, passphrase: Zeroizing<String>, path: &Path) -> Result<()> {
    let text = keys.backup(kid, &passphrase)?;
    write_atomic(path, text.as_bytes())
}

pub fn restore(keys: &Keys, path: &Path, passphrase: Zeroizing<String>) -> Result<Brought> {
    let meta = std::fs::metadata(path).map_err(|e| io_error(path, &e))?;
    if meta.len() > MAX_BACKUP {
        return Err(Error::Key(format!(
            "{} is too large for a key backup",
            path.display()
        )));
    }
    let data = std::fs::read(path).map_err(|e| io_error(path, &e))?;
    let text = String::from_utf8(data)
        .map_err(|_| Error::Key("not a key backup: the file is no text".into()))?;
    keys.restore(&text, &passphrase)
}

/// Writes a key's public key file.
pub fn save_public(keys: &Keys, kid: &str, path: &Path) -> Result<()> {
    write_atomic(path, keys.export_public(kid)?.as_bytes())
}

// ---- the authors the player trusts ----

/// Keys from a text or a file, never one of the player's own (those count as trusted already).
pub fn read_keys(keys: &Keys, text: &str, name: Option<&str>) -> Result<Trusted> {
    let t = trust::parse_keys(text, name)?;
    let own = keys.list()?;
    if let Some(k) = t
        .keys
        .iter()
        .find_map(|k| own.iter().find(|o| o.key_id == k.key_id))
    {
        return Err(Error::Key(format!(
            "{} is your own key; your own keys count as trusted already",
            k.name
        )));
    }
    // a list from elsewhere never revokes a key of the player's: that is the player's own step
    let mine: Vec<&str> = own
        .iter()
        .filter(|o| o.state != "revoked" && t.revoked.contains(&o.key_id))
        .map(|o| o.name.as_str())
        .collect();
    if !mine.is_empty() {
        return Err(Error::Key(format!(
            "this list says your own key {} is no longer trusted. Mistel takes that from no list: if the key was \
             exposed, revoke it yourself under Signing keys",
            mine.join(" and ")
        )));
    }
    Ok(t)
}

/// Adds the keys of a text or file; returns the keys that were new.
pub fn trust_add(
    keys: &Keys,
    file: &TrustFile,
    text: &str,
    name: Option<&str>,
) -> Result<Vec<TrustedKey>> {
    let t = read_keys(keys, text, name)?;
    let added = file.add(&t.keys)?;
    if !t.revoked.is_empty() {
        file.add_revoked(&t.revoked)?;
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mistel_core::keystore::MemoryStore;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "mistel-app-settings-{}-{}",
            name,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn an_older_library_json_moves_in_and_stays() {
        let d = tmp("migrate");
        // made-up folders with a drive, odd characters and a separator of each kind
        let old = r#"{"folders":["X:\\Cheats","cheats (2) #x"],"dumpFolders":["Dumps/ünïcode"],
            "targets":[{"name":"SD card","path":"Y:\\atmosphere"}]}"#;
        std::fs::write(d.join("library.json"), old).unwrap();
        let s = load(&d).unwrap();
        assert_eq!(
            s.folders,
            [PathBuf::from("X:\\Cheats"), PathBuf::from("cheats (2) #x")]
        );
        assert_eq!(s.dump_folders, [PathBuf::from("Dumps/ünïcode")]);
        assert_eq!(s.targets[0].name, "SD card");
        assert!(s.ask_unknown_keys);
        assert!(d.join("settings.json").exists());
        assert_eq!(
            std::fs::read_to_string(d.join("library.json")).unwrap(),
            old,
            "the old file stays for an older Mistel"
        );
        // from now on the settings are read, and the Library writes into them
        let mut c = library_config(&d).unwrap();
        c.folders.push(PathBuf::from("F:\\more"));
        set_library_config(&d, &c).unwrap();
        let again = load(&d).unwrap();
        assert_eq!(again.folders.len(), 3);
        assert_eq!(again.dump_folders, s.dump_folders);
    }

    #[test]
    fn a_broken_file_is_said_and_never_written_over() {
        let d = tmp("broken");
        std::fs::write(d.join("library.json"), "{ not json").unwrap();
        assert_eq!(load(&d).unwrap_err().kind(), "value");
        assert!(
            !d.join("settings.json").exists(),
            "nothing replaces the folders it could not read"
        );
        std::fs::write(d.join("settings.json"), "[1, 2").unwrap();
        assert_eq!(load(&d).unwrap_err().kind(), "value");
        assert!(set_library_config(&d, &Config::default()).is_err());
        assert_eq!(
            std::fs::read_to_string(d.join("settings.json")).unwrap(),
            "[1, 2"
        );
        let e = tmp("empty");
        assert_eq!(load(&e).unwrap(), Settings::default());
        let s = Settings {
            output_folder: Some(e.join("released")),
            author: "Mine".into(),
            ask_unknown_keys: false,
            ..Settings::default()
        };
        save(&e, &s).unwrap();
        assert_eq!(load(&e).unwrap(), s);
    }

    #[test]
    fn a_patch_changes_only_what_it_names() {
        let d = tmp("patch");
        save(
            &d,
            &Settings {
                folders: vec![PathBuf::from("cheats")],
                output_folder: Some(PathBuf::from("released")),
                ..Settings::default()
            },
        )
        .unwrap();
        let p: Patch = serde_json::from_str(r#"{"author":"  Mine "}"#).unwrap();
        let s = patch(&d, &p).unwrap();
        assert_eq!(s.author, "Mine");
        assert_eq!(s.output_folder, Some(PathBuf::from("released")));
        assert_eq!(s.folders, [PathBuf::from("cheats")]);
        let p: Patch =
            serde_json::from_str(r#"{"outputFolder":null,"askUnknownKeys":false}"#).unwrap();
        let s = patch(&d, &p).unwrap();
        assert_eq!((s.output_folder, s.ask_unknown_keys), (None, false));
        assert_eq!(load(&d).unwrap().author, "Mine");
    }

    /// A keychain that counts what is read from it.
    struct Counted(MemoryStore, std::sync::atomic::AtomicUsize);
    impl SecretStore for Counted {
        fn put(&self, k: &str, s: &mistel_core::Seed) -> Result<()> {
            self.0.put(k, s)
        }
        fn get(&self, k: &str) -> Result<Option<mistel_core::Seed>> {
            self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.0.get(k)
        }
        fn delete(&self, k: &str) -> Result<()> {
            self.0.delete(k)
        }
    }

    #[test]
    fn review_the_key_list_reads_no_secret() {
        let d = tmp("noreads");
        let store = std::sync::Arc::new(Counted(MemoryStore::default(), 0.into()));
        struct Shared(std::sync::Arc<Counted>);
        impl SecretStore for Shared {
            fn put(&self, k: &str, s: &mistel_core::Seed) -> Result<()> {
                self.0.put(k, s)
            }
            fn get(&self, k: &str) -> Result<Option<mistel_core::Seed>> {
                self.0.get(k)
            }
            fn delete(&self, k: &str) -> Result<()> {
                self.0.delete(k)
            }
        }
        let keys = Keys::new(&d, Box::new(Shared(store.clone())));
        keys.create("Mine").unwrap();
        keys.create("Mine 2027").unwrap();
        let rows = key_rows(&keys, true).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.keychain));
        assert_eq!(
            store.1.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "listing keys reads no private seed"
        );
        assert!(key_rows(&keys, false).unwrap().iter().all(|r| !r.keychain));
    }

    #[test]
    fn review_a_list_from_elsewhere_never_revokes_ones_own_key() {
        let d = tmp("revokeown");
        let keys = Keys::new(&d, Box::new(MemoryStore::default()));
        let mine = keys.create("Mine").unwrap();
        let file = TrustFile::new(&d);
        let list = format!(
            "format = \"mncf-keys/1\"\n\n[[revoked]]\nid = \"{}\"\n",
            mine.key_id
        );
        let e = trust_add(&keys, &file, &list, None)
            .unwrap_err()
            .to_string();
        assert!(e.contains("your own key Mine"), "{e}");
        assert!(file.read().unwrap().revoked.is_empty());
        assert!(
            read_keys(&keys, &list, None).is_err(),
            "the preview says so too"
        );
        // a key the player revoked already may be named
        keys.revoke(&mine.key_id).unwrap();
        assert!(trust_add(&keys, &file, &list, None).is_ok());
    }

    struct Broken;
    impl SecretStore for Broken {
        fn put(&self, _: &str, _: &mistel_core::Seed) -> Result<()> {
            Err(Error::Keychain("no Secret Service".into()))
        }
        fn get(&self, _: &str) -> Result<Option<mistel_core::Seed>> {
            Err(Error::Keychain("no Secret Service".into()))
        }
        fn delete(&self, _: &str) -> Result<()> {
            Err(Error::Keychain("no Secret Service".into()))
        }
    }

    #[test]
    fn a_missing_keychain_is_said_not_a_crash() {
        let d = tmp("nokeychain");
        assert!(keychain_state(&MemoryStore::default()).ok);
        let st = keychain_state(&Broken);
        assert!(!st.ok && st.message.unwrap().contains("no Secret Service"));
        let keys = Keys::new(&d, Box::new(Broken));
        assert_eq!(keys.create("Mine").unwrap_err().kind(), "keychain");
        assert!(
            keys.list().unwrap().is_empty(),
            "a key the keychain refused is not listed"
        );
        assert!(key_rows(&keys, false).unwrap().is_empty());
    }

    #[test]
    fn keys_backups_and_public_files() {
        let d = tmp("keys");
        let keys = Keys::new(&d, Box::new(MemoryStore::default()));
        let a = keys.create("Mine").unwrap();
        let rows = key_rows(&keys, true).unwrap();
        assert!(rows[0].keychain);
        let json = serde_json::to_value(&rows[0]).unwrap();
        assert_eq!(
            json["keyId"],
            serde_json::Value::Null,
            "flattened as core names it"
        );
        assert_eq!(json["key_id"], a.key_id.as_str());
        assert_eq!(json["keychain"], true);
        // a backup in a folder with odd characters, then restored into another store
        let odd = d.join("Back ups (ü) #1");
        std::fs::create_dir_all(&odd).unwrap();
        let file = odd.join("Mine.mistel-key");
        let pass = |p: &str| Zeroizing::new(p.to_string());
        backup(&keys, &a.key_id, pass("correct horse"), &file).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("secret = \"\"") && text.contains("mistel-key-backup/1"));
        let other = Keys::new(&d.join("other"), Box::new(MemoryStore::default()));
        assert!(restore(&other, &file, pass("wrong passphrase")).is_err());
        assert!(other.list().unwrap().is_empty());
        assert_eq!(
            restore(&other, &file, pass("correct horse"))
                .unwrap()
                .info
                .key_id,
            a.key_id
        );
        std::fs::write(d.join("big"), vec![b'#'; 70_000]).unwrap();
        assert!(restore(&other, &d.join("big"), pass("correct horse")).is_err());
        std::fs::write(d.join("bin"), [0xff, 0xfe, 0]).unwrap();
        assert!(restore(&other, &d.join("bin"), pass("correct horse")).is_err());
        let public = odd.join("Mine.pub");
        save_public(&keys, &a.key_id, &public).unwrap();
        let pubtext = std::fs::read_to_string(&public).unwrap();
        assert!(pubtext.contains(&a.public) && !pubtext.contains("secret"));
        // a public key file is no key to sign with, and says where it belongs
        let e = import(&other, &public).unwrap_err().to_string();
        assert!(e.contains("Authors you trust"), "{e}");
        assert!(!e.contains("  "), "one space between words: {e:?}");
        assert!(import(&other, &d.join("bin")).is_err());
        // a key file larger than any is refused, never read whole
        std::fs::write(d.join("huge.key"), vec![b'#'; 300 * 1024]).unwrap();
        assert!(import(&other, &d.join("huge.key"))
            .unwrap_err()
            .to_string()
            .contains("too large"));
    }

    #[test]
    fn trust_takes_others_keys_but_never_ones_own() {
        let d = tmp("trust");
        let keys = Keys::new(&d, Box::new(MemoryStore::default()));
        let mine = keys.create("Mine").unwrap();
        let file = TrustFile::new(&d);
        let own_text = keys.export_public(&mine.key_id).unwrap();
        assert!(trust_add(&keys, &file, &own_text, None)
            .unwrap_err()
            .to_string()
            .contains("your own key"));
        let theirs = Keys::new(&d.join("theirs"), Box::new(MemoryStore::default()));
        let r = theirs.create("riverbank").unwrap();
        let text = theirs.export_public(&r.key_id).unwrap();
        assert_eq!(trust_add(&keys, &file, &text, None).unwrap().len(), 1);
        assert!(trust_add(&keys, &file, &text, None).unwrap().is_empty());
        assert_eq!(file.read().unwrap().keys[0].name, "riverbank");
        let all = trust::everyone(&keys, &file).unwrap();
        assert_eq!(all.keys(&r.key_id).len(), 1);
    }
}
