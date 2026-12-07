//! The app's signing keys: made, listed, handed over to a new key, backed up, revoked.
//!
//! Secret keys live only in a [`SecretStore`]: the OS keychain ([`Keychain`]: Windows Credential Manager, the Secret
//! Service on Linux, the Keychain on macOS) in the app, [`MemoryStore`] in tests. What may be seen by anyone, the name,
//! key id, public key and state of each key, is kept in a small TOML file beside the app's other settings. A secret
//! key leaves the store only as an encrypted backup (Argon2id and XChaCha20-Poly1305) or as a signature.
//!
//! A key change works as the spec asks (section 17.2): [`Keys::rotate`] makes the new key and puts the old one in the
//! `handing-over` state, and while it is in it every release is signed with both, so that runtimes that know only the
//! old key take the version and learn the new one. [`Keys::finish_handover`] retires the old key after that version is
//! out.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use mncf::signature::{key_id, public_key};
use mncf::write::string;
use mncf::{TrustList, Value};
use serde::Serialize;
use zeroize::Zeroizing;

use crate::error::{io_error, Error, Result};
use crate::keys::{new_seed, public_text, read_secret};
use crate::release::today;
use crate::Seed;

/// Where secret keys are kept, by key id.
pub trait SecretStore: Send + Sync {
    fn put(&self, kid: &str, seed: &Seed) -> Result<()>;
    fn get(&self, kid: &str) -> Result<Option<Seed>>;
    fn delete(&self, kid: &str) -> Result<()>;
}

/// The OS keychain, under the service name `mistel`.
pub struct Keychain {
    service: String,
}

impl Keychain {
    pub fn new() -> Keychain {
        Keychain { service: "mistel".into() }
    }

    /// A keychain under another service name, for tests that must not touch the app's keys.
    pub fn with_service(service: &str) -> Keychain {
        Keychain { service: service.into() }
    }

    fn entry(&self, kid: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(&self.service, kid).map_err(|e| Error::Keychain(format!("the keychain: {}", e)))
    }
}

impl Default for Keychain {
    fn default() -> Keychain {
        Keychain::new()
    }
}

impl SecretStore for Keychain {
    fn put(&self, kid: &str, seed: &Seed) -> Result<()> {
        self.entry(kid)?
            .set_secret(seed.as_ref())
            .map_err(|e| Error::Keychain(format!("the keychain did not take the key {}: {}", kid, e)))
    }

    fn get(&self, kid: &str) -> Result<Option<Seed>> {
        match self.entry(kid)?.get_secret() {
            Ok(v) => {
                let v = Zeroizing::new(v);
                let mut seed = Zeroizing::new([0u8; 32]);
                if v.len() != 32 {
                    return Err(Error::Keychain(format!("the keychain holds no ed25519 key for {}", kid)));
                }
                seed.copy_from_slice(&v);
                Ok(Some(seed))
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(Error::Keychain(format!("the keychain did not give the key {}: {}", kid, e))),
        }
    }

    fn delete(&self, kid: &str) -> Result<()> {
        match self.entry(kid)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(Error::Keychain(format!("the keychain did not remove the key {}: {}", kid, e))),
        }
    }
}

/// Secret keys in memory only, for tests.
#[derive(Default)]
pub struct MemoryStore {
    keys: Mutex<HashMap<String, Seed>>,
}

impl SecretStore for MemoryStore {
    fn put(&self, kid: &str, seed: &Seed) -> Result<()> {
        self.keys.lock().map_err(|_| Error::Keychain("poisoned".into()))?.insert(kid.into(), seed.clone());
        Ok(())
    }
    fn get(&self, kid: &str) -> Result<Option<Seed>> {
        Ok(self.keys.lock().map_err(|_| Error::Keychain("poisoned".into()))?.get(kid).cloned())
    }
    fn delete(&self, kid: &str) -> Result<()> {
        self.keys.lock().map_err(|_| Error::Keychain("poisoned".into()))?.remove(kid);
        Ok(())
    }
}

/// What anyone may know of a key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeyInfo {
    pub name: String,
    pub key_id: String,
    /// The public key in base64.
    pub public: String,
    /// YYYY-MM-DD.
    pub created: String,
    /// active, handing-over, retired or revoked.
    pub state: String,
    /// The key it hands over to, while handing over and after.
    pub next: Option<String>,
}

/// The app's keys: public facts in `<folder>/keys.toml`, secrets in a store.
pub struct Keys {
    file: PathBuf,
    store: Box<dyn SecretStore>,
}

const STATES: [&str; 4] = ["active", "handing-over", "retired", "revoked"];

impl Keys {
    pub fn new(folder: &Path, store: Box<dyn SecretStore>) -> Keys {
        Keys { file: folder.join("keys.toml"), store }
    }

    /// Every key, oldest first.
    pub fn list(&self) -> Result<Vec<KeyInfo>> {
        let text = match std::fs::read_to_string(&self.file) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io_error(&self.file, &e)),
        };
        let bad = |why: &str| Error::Key(format!("{}: {}", self.file.display(), why));
        let doc = mncf::toml::parse(&text).map_err(|e| bad(&e.0))?;
        let mut out = Vec::new();
        for k in doc.get("key").and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
            let t = k.as_table().ok_or_else(|| bad("a [[key]] that is no table"))?;
            let s = |f: &str| t.get(f).and_then(Value::as_str).map(str::to_string);
            let need = |f: &str| s(f).ok_or_else(|| bad(&format!("a key without `{}`", f)));
            let info = KeyInfo {
                name: need("name")?,
                key_id: need("key_id")?,
                public: need("public")?,
                created: need("created")?,
                state: need("state")?,
                next: s("next"),
            };
            if !STATES.contains(&info.state.as_str()) {
                return Err(bad(&format!("the state {} is not one of {}", info.state, STATES.join(", "))));
            }
            out.push(info);
        }
        Ok(out)
    }

    fn save(&self, keys: &[KeyInfo]) -> Result<()> {
        let mut text =
            String::from("# Mistel's signing keys: public facts only. The secret keys are in the keychain.\n");
        for k in keys {
            text += &format!(
                "\n[[key]]\nname = {}\nkey_id = {}\npublic = {}\ncreated = {}\nstate = {}\n",
                string(&k.name),
                string(&k.key_id),
                string(&k.public),
                string(&k.created),
                string(&k.state)
            );
            if let Some(n) = &k.next {
                text += &format!("next = {}\n", string(n));
            }
        }
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| io_error(dir, &e))?;
        }
        crate::error::write_atomic(&self.file, text.as_bytes())
    }

    fn find(keys: &[KeyInfo], kid: &str) -> Result<usize> {
        keys.iter().position(|k| k.key_id == kid).ok_or_else(|| Error::Key(format!("there is no key {}", kid)))
    }

    /// Puts a secret key into the store and its facts into the list. Where the list cannot be written, the secret
    /// is taken out of the store again, so that no key is left that the app does not list.
    fn add(&self, name: &str, seed: &Seed) -> Result<KeyInfo> {
        let name = key_name(name)?;
        let mut keys = self.list()?;
        let public = public_key(seed);
        let kid = key_id(&public);
        if keys.iter().any(|k| k.key_id == kid) {
            let had = keys.iter().find(|k| k.key_id == kid).map_or("", |k| k.name.as_str());
            return Err(Error::Key(format!("the key {} ({}) is there already", had, kid)));
        }
        self.store.put(&kid, seed)?;
        let info = KeyInfo {
            name,
            key_id: kid,
            public: mncf::base64::encode(&public),
            created: today(),
            state: "active".into(),
            next: None,
        };
        keys.push(info.clone());
        if let Err(e) = self.save(&keys) {
            let _ = self.store.delete(&info.key_id);
            return Err(e);
        }
        Ok(info)
    }

    /// Adds a key made elsewhere (a key file, a backup) under its own name, made fit for the list where it is not: one
    /// line of at most 80 characters. Returns the name it had where that was changed.
    fn add_brought(&self, name: &str, seed: &Seed) -> Result<Brought> {
        let (fit, changed) = imported_name(name);
        let info = self.add(&fit, seed)?;
        Ok(Brought { info, was: changed.then(|| name.to_string()) })
    }

    /// A new key.
    pub fn create(&self, name: &str) -> Result<KeyInfo> {
        self.add(name, &new_seed()?)
    }

    /// A key from a secret key file of `mistel keygen`. The file stays where it is.
    pub fn import_file(&self, path: &Path) -> Result<Brought> {
        let (name, seed) = read_secret(path)?;
        self.add_brought(&name, &seed)
    }

    /// Hands a key over to a new one: makes the new key and signs with both until [`Keys::finish_handover`].
    pub fn rotate(&self, kid: &str, new_name: &str) -> Result<KeyInfo> {
        let keys = self.list()?;
        let i = Keys::find(&keys, kid)?;
        if keys[i].state != "active" {
            return Err(Error::Key(format!("the key {} is {}, only an active key hands over", kid, keys[i].state)));
        }
        key_name(new_name)?;
        let new = self.create(new_name)?;
        let mut keys = self.list()?;
        keys[i].state = "handing-over".into();
        keys[i].next = Some(new.key_id.clone());
        self.save(&keys)?;
        Ok(new)
    }

    /// Ends a hand-over: the old key signs nothing more.
    pub fn finish_handover(&self, kid: &str) -> Result<KeyInfo> {
        let mut keys = self.list()?;
        let i = Keys::find(&keys, kid)?;
        if keys[i].state != "handing-over" {
            return Err(Error::Key(format!("the key {} is not handing over", kid)));
        }
        keys[i].state = "retired".into();
        self.save(&keys)?;
        Ok(keys[i].clone())
    }

    /// Marks a key revoked: it signs nothing more, and [`Keys::trust_list`] names it as revoked. Trust lists of
    /// runtimes learn it from the key id this returns.
    ///
    /// A key that was handing over to the revoked one is active again and signs alone: a hand-over to a key that is
    /// no longer trusted must not go on.
    pub fn revoke(&self, kid: &str) -> Result<KeyInfo> {
        let mut keys = self.list()?;
        let i = Keys::find(&keys, kid)?;
        keys[i].state = "revoked".into();
        for k in keys.iter_mut().filter(|k| k.state == "handing-over" && k.next.as_deref() == Some(kid)) {
            k.state = "active".into();
            k.next = None;
        }
        self.save(&keys)?;
        Ok(keys[i].clone())
    }

    /// Whether the store holds the secret of a key, so that it can sign on this computer.
    pub fn has_secret(&self, kid: &str) -> Result<bool> {
        Ok(self.store.get(kid)?.is_some())
    }

    /// The secret of one key that may sign (active or handing over), for a release that picks its keys itself.
    pub fn signing_secret(&self, kid: &str) -> Result<(String, Seed)> {
        let keys = self.list()?;
        let k = &keys[Keys::find(&keys, kid)?];
        if k.state != "active" && k.state != "handing-over" {
            return Err(Error::Key(format!("the key {} is {} and signs nothing", k.name, k.state)));
        }
        let seed = self
            .store
            .get(kid)?
            .ok_or_else(|| Error::Keychain(format!("the keychain has no secret for the key {}", k.name)))?;
        Ok((k.name.clone(), seed))
    }

    /// The text of a key's public key file.
    pub fn export_public(&self, kid: &str) -> Result<String> {
        let keys = self.list()?;
        let k = &keys[Keys::find(&keys, kid)?];
        let public = public_of(k)?;
        Ok(public_text(&k.name, &public))
    }

    /// The keys a release signed with this key is signed with, in order: the key and, while it hands over, the key it
    /// hands over to; for a new key, the key handing over to it first. Public facts only.
    pub fn signing_chain(&self, kid: &str) -> Result<Vec<KeyInfo>> {
        let keys = self.list()?;
        let k = &keys[Keys::find(&keys, kid)?];
        let mut chain: Vec<KeyInfo> = Vec::new();
        match k.state.as_str() {
            "active" => {
                chain.extend(
                    keys.iter().filter(|o| o.state == "handing-over" && o.next.as_deref() == Some(kid)).cloned(),
                );
                chain.push(k.clone());
            }
            "handing-over" => {
                chain.push(k.clone());
                let next = k.next.as_deref().unwrap_or_default();
                chain.push(keys[Keys::find(&keys, next)?].clone());
            }
            other => return Err(Error::Key(format!("the key {} is {} and signs nothing", kid, other))),
        }
        Ok(chain)
    }

    /// The secrets of [`Keys::signing_chain`], each with its key's name.
    pub fn signing_keys(&self, kid: &str) -> Result<Vec<(String, Seed)>> {
        self.signing_chain(kid)?
            .into_iter()
            .map(|k| {
                let seed = self
                    .store
                    .get(&k.key_id)?
                    .ok_or_else(|| Error::Keychain(format!("the keychain has no secret for the key {}", k.key_id)))?;
                Ok((k.name, seed))
            })
            .collect()
    }

    /// A trust list of the app's own keys: every key but the revoked ones, which it names as revoked.
    pub fn trust_list(&self) -> Result<TrustList> {
        let mut trust = TrustList::new();
        for k in self.list()? {
            if k.state == "revoked" {
                trust.revoke(&k.key_id);
            } else {
                trust.trust(&k.name, public_of(&k)?);
            }
        }
        Ok(trust)
    }

    /// An encrypted backup of a key, a TOML text that is safe to keep anywhere as long as the passphrase is safe.
    pub fn backup(&self, kid: &str, passphrase: &str) -> Result<String> {
        let keys = self.list()?;
        let k = &keys[Keys::find(&keys, kid)?];
        let seed =
            self.store.get(kid)?.ok_or_else(|| Error::Keychain(format!("the keychain has no secret for {}", kid)))?;
        backup_text(&k.name, &seed, passphrase)
    }

    /// Puts a key from a backup back into the store and the list.
    pub fn restore(&self, text: &str, passphrase: &str) -> Result<Brought> {
        let (name, seed) = open_backup(text, passphrase)?;
        self.add_brought(&name, &seed)
    }
}

/// A key brought in from a key file or a backup, and the name it had where that had to be cut for the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Brought {
    #[serde(flatten)]
    pub info: KeyInfo,
    pub was: Option<String>,
}

/// A name from a key file or a backup made before names were checked: control characters become spaces, it is cut
/// to 80 characters, and an empty one becomes "Imported key". Returns whether it changed.
pub fn imported_name(name: &str) -> (String, bool) {
    let one: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let cut: String = one.trim().chars().take(80).collect();
    let fit = match cut.trim_end() {
        "" => "Imported key".to_string(),
        n => n.to_string(),
    };
    let changed = fit != name.trim();
    (fit, changed)
}

/// A key's name as a person typed it: trimmed, not empty, one line of at most 80 characters.
pub fn key_name(name: &str) -> Result<String> {
    let n = name.trim();
    if n.is_empty() {
        return Err(Error::Key("a key needs a name".into()));
    }
    if n.chars().count() > 80 || n.chars().any(char::is_control) {
        return Err(Error::Key("a key's name is one line of at most 80 characters".into()));
    }
    Ok(n.to_string())
}

fn public_of(k: &KeyInfo) -> Result<[u8; 32]> {
    mncf::base64::decode_canonical(&k.public)
        .and_then(|v| <[u8; 32]>::try_from(v).ok())
        .ok_or_else(|| Error::Key(format!("the key {} has no usable public key", k.key_id)))
}

const BACKUP_FORMAT: &str = "mistel-key-backup/1";
// Argon2id with 64 MiB and 3 passes: costly to guess, a second to open.
const M_COST: u32 = 64 * 1024;
const T_COST: u32 = 3;

fn derive(passphrase: &str, salt: &[u8], m: u32, t: u32) -> Result<Zeroizing<[u8; 32]>> {
    let params = argon2::Params::new(m, t, 1, Some(32)).map_err(|e| Error::Key(format!("argon2: {}", e)))?;
    let a = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut out = Zeroizing::new([0u8; 32]);
    a.hash_password_into(passphrase.as_bytes(), salt, out.as_mut())
        .map_err(|e| Error::Key(format!("argon2: {}", e)))?;
    Ok(out)
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| Error::Key(format!("no random bytes from the system: {}", e)))?;
    Ok(b)
}

/// The encrypted backup of a secret key.
pub fn backup_text(name: &str, seed: &Seed, passphrase: &str) -> Result<String> {
    if passphrase.chars().count() < 8 {
        return Err(Error::Key("a backup passphrase has at least 8 characters".into()));
    }
    let public = public_key(seed);
    let kid = key_id(&public);
    let (salt, nonce) = (random::<16>()?, random::<24>()?);
    let key = derive(passphrase, &salt, M_COST, T_COST)?;
    let sealed = XChaCha20Poly1305::new(key.as_ref().into())
        .encrypt(XNonce::from_slice(&nonce), Payload { msg: seed.as_ref(), aad: kid.as_bytes() })
        .map_err(|_| Error::Key("the key could not be encrypted".into()))?;
    let b = mncf::base64::encode;
    Ok(format!(
        "# An encrypted backup of an mncf signing key. It opens only with its passphrase.\nformat = \"{}\"\n\
         algorithm = \"ed25519\"\nname = {}\nkey_id = \"{}\"\npublic = \"{}\"\nkdf = \"argon2id\"\nm_cost = {}\n\
         t_cost = {}\nsalt = \"{}\"\ncipher = \"xchacha20-poly1305\"\nnonce = \"{}\"\nsecret = \"{}\"\n",
        BACKUP_FORMAT,
        string(name),
        kid,
        b(&public),
        M_COST,
        T_COST,
        b(&salt),
        b(&nonce),
        b(&sealed)
    ))
}

/// The name and the secret key of a backup.
pub fn open_backup(text: &str, passphrase: &str) -> Result<(String, Seed)> {
    let bad = |why: &str| Error::Key(format!("not a key backup: {}", why));
    let doc = mncf::toml::parse(text).map_err(|e| bad(&e.0))?;
    let s = |f: &str| doc.get(f).and_then(Value::as_str).ok_or_else(|| bad(&format!("no `{}`", f)));
    let b = |f: &str| {
        s(f).and_then(|v| mncf::base64::decode_canonical(v).ok_or_else(|| bad(&format!("`{}` is no base64", f))))
    };
    let n = |f: &str| {
        doc.get(f)
            .and_then(Value::as_int)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| bad(&format!("no `{}`", f)))
    };
    if s("format")? != BACKUP_FORMAT || s("kdf")? != "argon2id" || s("cipher")? != "xchacha20-poly1305" {
        return Err(bad("an unknown format"));
    }
    let (m, t) = (n("m_cost")?, n("t_cost")?);
    // a backup from anywhere is opened only within costs this computer can pay: 256 MiB and 10 passes at most, far
    // above the 64 MiB and 3 passes of the app's own backups
    if !(8..=256 * 1024).contains(&m) || !(1..=10).contains(&t) {
        return Err(bad("costs out of range"));
    }
    let nonce = b("nonce")?;
    if nonce.len() != 24 {
        return Err(bad("a nonce that is not 24 bytes"));
    }
    let kid = s("key_id")?;
    let key = derive(passphrase, &b("salt")?, m, t)?;
    let plain = Zeroizing::new(
        XChaCha20Poly1305::new(key.as_ref().into())
            .decrypt(XNonce::from_slice(&nonce), Payload { msg: &b("secret")?, aad: kid.as_bytes() })
            .map_err(|_| Error::Key("the passphrase does not open this backup".into()))?,
    );
    let mut seed = Zeroizing::new([0u8; 32]);
    if plain.len() != 32 {
        return Err(bad("the secret is not 32 bytes"));
    }
    seed.copy_from_slice(&plain);
    if key_id(&public_key(&seed)) != kid {
        return Err(bad("the secret is not the key it names"));
    }
    Ok((s("name")?.to_string(), seed))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key store in a new, empty folder of its own: tests running side by side must never share one.
    fn keys() -> (Keys, PathBuf) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "mistel-core-store-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&d);
        (Keys::new(&d, Box::new(MemoryStore::default())), d)
    }

    #[test]
    fn create_list_export() {
        let (k, d) = keys();
        let a = k.create("Author").unwrap();
        assert_eq!(k.list().unwrap(), vec![a.clone()]);
        let text = k.export_public(&a.key_id).unwrap();
        assert!(text.contains(&a.key_id) && !text.contains("secret"));
        let on_disk = std::fs::read_to_string(d.join("keys.toml")).unwrap();
        assert!(!on_disk.contains("secret ="));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn rotation_signs_with_both() {
        let (k, d) = keys();
        let old = k.create("Old").unwrap();
        let new = k.rotate(&old.key_id, "New").unwrap();
        let names = |v: Vec<(String, Seed)>| v.into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        assert_eq!(names(k.signing_keys(&old.key_id).unwrap()), ["Old", "New"]);
        assert_eq!(names(k.signing_keys(&new.key_id).unwrap()), ["Old", "New"]);
        k.finish_handover(&old.key_id).unwrap();
        assert_eq!(names(k.signing_keys(&new.key_id).unwrap()), ["New"]);
        assert!(k.signing_keys(&old.key_id).is_err());
        k.revoke(&new.key_id).unwrap();
        assert!(k.signing_keys(&new.key_id).is_err());
        assert!(k.trust_list().unwrap().revoked.contains(&new.key_id));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn backup_round_trip() {
        let (k, d) = keys();
        let a = k.create("Author").unwrap();
        let text = k.backup(&a.key_id, "correct horse").unwrap();
        assert!(k.restore(&text, "correct horse").is_err()); // there already
        let (other, d2) = keys();
        assert!(other.restore(&text, "wrong passphrase").is_err());
        assert_eq!(other.restore(&text, "correct horse").unwrap().info.key_id, a.key_id);
        assert!(backup_text("x", &Zeroizing::new([1; 32]), "short").is_err());
        let _ = std::fs::remove_dir_all(d);
        let _ = std::fs::remove_dir_all(d2);
    }

    #[test]
    fn revoking_the_new_key_ends_the_handover() {
        let (k, d) = keys();
        let old = k.create("Old").unwrap();
        let new = k.rotate(&old.key_id, "New").unwrap();
        let ids = |v: Vec<KeyInfo>| v.into_iter().map(|k| k.key_id).collect::<Vec<_>>();
        assert_eq!(ids(k.signing_chain(&old.key_id).unwrap()), [old.key_id.clone(), new.key_id.clone()]);
        k.revoke(&new.key_id).unwrap();
        let old_now = k.list().unwrap().into_iter().find(|x| x.key_id == old.key_id).unwrap();
        assert_eq!((old_now.state.as_str(), old_now.next), ("active", None));
        assert_eq!(ids(k.signing_chain(&old.key_id).unwrap()), std::slice::from_ref(&old.key_id));
        assert!(k.signing_secret(&new.key_id).is_err(), "a revoked key signs nothing");
        assert!(k.signing_secret(&old.key_id).is_ok());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn secrets_and_names() {
        let (k, d) = keys();
        assert!(k.create("  ").is_err());
        assert!(k.create("two\nlines").is_err());
        assert!(k.create(&"x".repeat(81)).is_err());
        let a = k.create("  Author ").unwrap();
        assert_eq!(a.name, "Author");
        assert!(k.has_secret(&a.key_id).unwrap());
        assert!(k.rotate(&a.key_id, "").is_err(), "no new key without a name");
        assert_eq!(k.list().unwrap().len(), 1, "a refused hand-over makes no key");
        k.store.delete(&a.key_id).unwrap();
        assert!(!k.has_secret(&a.key_id).unwrap());
        assert_eq!(k.signing_secret(&a.key_id).unwrap_err().kind(), "keychain");
        assert!(k.has_secret("0000000000000000").is_ok_and(|h| !h));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn hostile_backups_and_key_files() {
        let (k, d) = keys();
        let a = k.create("Author").unwrap();
        let text = k.backup(&a.key_id, "correct horse").unwrap();
        let (other, d2) = keys();
        // a corrupt secret, a changed key id, costs out of range, no TOML at all
        let secret = text.lines().find(|l| l.starts_with("secret = ")).unwrap();
        let mut flipped = secret.to_string();
        flipped.replace_range(12..13, if &secret[12..13] == "A" { "B" } else { "A" });
        for bad in [
            text.replace(secret, &flipped),
            text.replace(&a.key_id, "0123456789abcdef"),
            text.replace("m_cost = 65536", "m_cost = 999999999"),
            text.replace("m_cost = 65536", "m_cost = 4194304"),
            text.replace("t_cost = 3", "t_cost = 64"),
            text.replace("format = \"mistel-key-backup/1\"", "format = \"other/1\""),
            "not toml [".to_string(),
            String::new(),
        ] {
            assert!(other.restore(&bad, "correct horse").is_err(), "{bad:?} was taken");
        }
        assert!(other.list().unwrap().is_empty(), "no refused backup left a key");
        // a key file of another algorithm, a public key file, a short secret
        std::fs::create_dir_all(&d2).unwrap();
        for (i, bad) in [
            "algorithm = \"rsa\"\nname = \"x\"\nsecret = \"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\"\n",
            "algorithm = \"ed25519\"\nname = \"x\"\npublic = \"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\"\n",
            "algorithm = \"ed25519\"\nname = \"x\"\nsecret = \"AAAA\"\n",
            "\u{feff}\u{0}\u{1}",
        ]
        .iter()
        .enumerate()
        {
            let p = d2.join(format!("bad-{i}.key"));
            std::fs::write(&p, bad).unwrap();
            assert!(other.import_file(&p).is_err(), "{bad:?} was taken");
        }
        let _ = std::fs::remove_dir_all(d);
        let _ = std::fs::remove_dir_all(d2);
    }

    /// A store that, as it takes a secret, puts a folder where keys.toml goes, so that the list cannot be written.
    struct Blocks(MemoryStore, PathBuf);
    impl SecretStore for Blocks {
        fn put(&self, kid: &str, seed: &Seed) -> Result<()> {
            std::fs::create_dir_all(self.1.join("keys.toml").join("in the way")).unwrap();
            self.0.put(kid, seed)
        }
        fn get(&self, kid: &str) -> Result<Option<Seed>> {
            self.0.get(kid)
        }
        fn delete(&self, kid: &str) -> Result<()> {
            self.0.delete(kid)
        }
    }

    #[test]
    fn review_a_key_the_list_cannot_take_leaves_no_secret_behind() {
        let (_, d) = keys();
        let store = std::sync::Arc::new(Blocks(MemoryStore::default(), d.clone()));
        struct Shared(std::sync::Arc<Blocks>);
        impl SecretStore for Shared {
            fn put(&self, kid: &str, seed: &Seed) -> Result<()> {
                self.0.put(kid, seed)
            }
            fn get(&self, kid: &str) -> Result<Option<Seed>> {
                self.0.get(kid)
            }
            fn delete(&self, kid: &str) -> Result<()> {
                self.0.delete(kid)
            }
        }
        let k = Keys::new(&d, Box::new(Shared(store.clone())));
        assert!(k.create("Mine").is_err());
        assert!(store.0.keys.lock().unwrap().is_empty(), "the keychain entry is taken out again");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn review_long_names_of_older_keys_are_cut_not_refused() {
        let (k, d) = keys();
        let long = "A name from before names were checked, much longer than eighty characters, and on two\nlines";
        let text = backup_text(long, &Zeroizing::new([7; 32]), "correct horse").unwrap();
        let b = k.restore(&text, "correct horse").unwrap();
        assert_eq!(b.info.name.chars().count(), 80);
        assert!(!b.info.name.contains('\n'));
        assert_eq!(b.was.as_deref(), Some(long));
        assert_eq!(imported_name("  "), ("Imported key".to_string(), true));
        assert_eq!(imported_name(" Mine "), ("Mine".to_string(), false));
        let _ = std::fs::remove_dir_all(d);
    }

    /// The real keychain, under a service name of its own: `cargo test -- --ignored keychain`.
    #[test]
    #[ignore = "uses the OS keychain"]
    fn keychain_round_trip() {
        let store = Keychain::with_service("mistel-core-test");
        let seed = Zeroizing::new(random::<32>().unwrap());
        store.put("test-key", &seed).unwrap();
        assert_eq!(*store.get("test-key").unwrap().unwrap(), *seed);
        store.delete("test-key").unwrap();
        assert!(store.get("test-key").unwrap().is_none());
    }
}
