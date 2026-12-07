//! The public keys of other authors the player trusts, kept as a trust list file of the spec (`mncf-keys/1`, section
//! 12) beside the app's other settings.
//!
//! A file or pack signed by a key on this list shows as verified, with the name given here. A file signed by a key that
//! is not on it still loads, without that mark, and an unsigned file is used like any other. A key named under
//! `[[revoked]]` makes every file it signed refused.

use std::path::{Path, PathBuf};

use mncf::signature::{key_id, read_trust_list};
use mncf::write::string;
use mncf::{TrustList, Value};
use serde::Serialize;

use crate::error::{io_error, write_atomic, Error, Result};
use crate::keystore::{key_name, Keys};

/// The largest key or trust list file the app reads: far above any real one.
pub const MAX_KEY_FILE: u64 = 256 * 1024;

/// One author's key on the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrustedKey {
    pub name: String,
    pub key_id: String,
    /// The public key in base64.
    pub public: String,
}

/// What the trust list holds: keys trusted, and key ids no longer trusted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Trusted {
    pub keys: Vec<TrustedKey>,
    pub revoked: Vec<String>,
}

/// The trust list file `<folder>/trusted.toml`.
pub struct TrustFile {
    file: PathBuf,
}

impl TrustFile {
    pub fn new(folder: &Path) -> TrustFile {
        TrustFile { file: folder.join("trusted.toml") }
    }

    pub fn read(&self) -> Result<Trusted> {
        let text = match std::fs::read_to_string(&self.file) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Trusted::default()),
            Err(e) => return Err(io_error(&self.file, &e)),
        };
        let bad = |why: String| Error::Key(format!("{}: {}", self.file.display(), why));
        // the spec's own reader checks it first, so that the app never keeps what a runtime would refuse
        read_trust_list(&text).map_err(|e| bad(e.message))?;
        let doc = mncf::toml::parse(&text).map_err(|e| bad(e.0))?;
        Ok(entries(&doc))
    }

    fn save(&self, t: &Trusted) -> Result<()> {
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| io_error(dir, &e))?;
        }
        write_atomic(&self.file, text(t).as_bytes())
    }

    /// Adds keys; a key on the list already keeps its name. Returns the keys that were new.
    pub fn add(&self, keys: &[TrustedKey]) -> Result<Vec<TrustedKey>> {
        let mut t = self.read()?;
        let mut added = Vec::new();
        for k in keys {
            if !t.keys.iter().any(|x| x.key_id == k.key_id) {
                t.keys.push(k.clone());
                added.push(k.clone());
            }
        }
        self.save(&t)?;
        Ok(added)
    }

    /// Takes a key off the list: files it signed load again without the verified mark. A revoked id is taken off the
    /// revoked list the same way.
    pub fn remove(&self, kid: &str) -> Result<()> {
        let mut t = self.read()?;
        let before = t.keys.len() + t.revoked.len();
        t.keys.retain(|k| k.key_id != kid);
        t.revoked.retain(|r| r != kid);
        if t.keys.len() + t.revoked.len() == before {
            return Err(Error::Key(format!("there is no key {} on the trust list", kid)));
        }
        self.save(&t)
    }

    /// Names key ids as no longer trusted, as a trust list file of others says them.
    pub fn add_revoked(&self, kids: &[String]) -> Result<()> {
        let mut t = self.read()?;
        for k in kids {
            if !t.revoked.contains(k) {
                t.revoked.push(k.clone());
            }
        }
        self.save(&t)
    }

    pub fn trust_list(&self) -> Result<TrustList> {
        let t = self.read()?;
        let mut list = TrustList::new();
        for k in &t.keys {
            list.trust(&k.name, public_of(&k.public)?);
        }
        for r in &t.revoked {
            list.revoke(r);
        }
        Ok(list)
    }
}

fn entries(doc: &mncf::Table) -> Trusted {
    let tables = |k: &str| doc.get(k).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let keys = tables("key")
        .iter()
        .filter_map(Value::as_table)
        .filter_map(|t| {
            let name = t.get("name").and_then(Value::as_str)?.to_string();
            let public = t.get("public").and_then(Value::as_str)?.to_string();
            let key = public_of(&public).ok()?;
            Some(TrustedKey { name, key_id: key_id(&key), public })
        })
        .collect();
    let revoked =
        tables("revoked").iter().filter_map(|r| r.as_table()?.get("id")?.as_str().map(str::to_string)).collect();
    Trusted { keys, revoked }
}

/// The text of a trust list file.
pub fn text(t: &Trusted) -> String {
    let mut s = String::from(
        "format = \"mncf-keys/1\"\n\n# Authors whose signed cheat files and packs Mistel shows as verified.\n",
    );
    for k in &t.keys {
        s += &format!(
            "\n[[key]]\nname = {}\nid = {}\npublic = {}\n",
            string(&k.name),
            string(&k.key_id),
            string(&k.public)
        );
    }
    for r in &t.revoked {
        s += &format!("\n[[revoked]]\nid = {}\n", string(r));
    }
    s
}

fn public_of(b64: &str) -> Result<[u8; 32]> {
    mncf::base64::decode_canonical(b64)
        .and_then(|v| <[u8; 32]>::try_from(v).ok())
        .ok_or_else(|| Error::Key("a public key is 32 bytes in base64".into()))
}

/// What a text the player pasted or a file they picked gives: keys to trust and key ids no longer to trust.
///
/// It takes a public key file (`algorithm`, `name`, `public`, an optional `key_id`), a trust list file
/// (`format = "mncf-keys/1"`) or a public key alone in base64, which needs `name`. A secret key file is refused and
/// never read further.
pub fn parse_keys(text: &str, name: Option<&str>) -> Result<Trusted> {
    let text = text.trim_start_matches('\u{feff}');
    let bare = text.trim();
    if !bare.is_empty() && !bare.contains(['=', '\n', '[']) || bare.ends_with('=') && !bare.contains('\n') {
        // a public key alone: one line of base64 (which may end in "=")
        if let Ok(key) = public_of(bare) {
            let name = key_name(name.unwrap_or_default())
                .map_err(|_| Error::Key("a public key alone needs the name of its author".into()))?;
            return Ok(Trusted {
                keys: vec![TrustedKey { name, key_id: key_id(&key), public: bare.to_string() }],
                revoked: vec![],
            });
        }
    }
    let doc = mncf::toml::parse(text)
        .map_err(|_| Error::Key("not a public key: give a .pub file, a trust list or a key in base64".into()))?;
    if doc.get("secret").is_some() {
        return Err(Error::Key(
            "this is a secret key file: it must never leave its owner. Ask for the .pub file instead".into(),
        ));
    }
    if doc.get("format").and_then(Value::as_str) == Some("mncf-keys/1") {
        read_trust_list(text).map_err(|e| Error::Key(format!("not a usable trust list: {}", e.message)))?;
        let t = entries(&doc);
        if t.keys.is_empty() && t.revoked.is_empty() {
            return Err(Error::Key("the trust list names no key".into()));
        }
        return Ok(t);
    }
    if doc.get("algorithm").and_then(Value::as_str) != Some("ed25519") {
        return Err(Error::Key("not an ed25519 public key file".into()));
    }
    let public = doc
        .get("public")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Key("the key file has no `public` key".into()))?;
    let key = public_of(public)?;
    let kid = key_id(&key);
    if let Some(given) = doc.get("key_id").or_else(|| doc.get("id")) {
        if given.as_str() != Some(kid.as_str()) {
            return Err(Error::Key(format!("the key id in the file is not the key's id, {}", kid)));
        }
    }
    let file_name = doc.get("name").and_then(Value::as_str);
    let name = key_name(name.filter(|n| !n.trim().is_empty()).or(file_name).unwrap_or_default())?;
    Ok(Trusted { keys: vec![TrustedKey { name, key_id: kid, public: public.to_string() }], revoked: vec![] })
}

/// Reads a key file the player picked, at most [`MAX_KEY_FILE`] bytes. The text is wiped from memory when dropped: the
/// file may be a secret key file.
pub fn read_key_file(path: &Path) -> Result<zeroize::Zeroizing<String>> {
    let meta = std::fs::metadata(path).map_err(|e| io_error(path, &e))?;
    if meta.len() > MAX_KEY_FILE {
        return Err(Error::Key(format!("{} is too large for a key file", path.display())));
    }
    let data = zeroize::Zeroizing::new(std::fs::read(path).map_err(|e| io_error(path, &e))?);
    match std::str::from_utf8(&data) {
        Ok(t) => Ok(zeroize::Zeroizing::new(t.to_string())),
        Err(_) => Err(Error::Key(format!("{} is not a text file", path.display()))),
    }
}

/// The player's own keys and the authors they trust, as one trust list: what a check of a file or pack uses.
pub fn everyone(keys: &Keys, trusted: &TrustFile) -> Result<TrustList> {
    let mut list = keys.trust_list()?;
    let t = trusted.read()?;
    for k in &t.keys {
        list.trust(&k.name, public_of(&k.public)?);
    }
    for r in &t.revoked {
        list.revoke(r);
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keystore::MemoryStore;

    fn folder(name: &str) -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "mistel-core-trust-{}-{}-{}",
            name,
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    const PUBLIC: &str = "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=";

    #[test]
    fn keys_from_files_and_text() {
        let kid = key_id(&public_of(PUBLIC).unwrap());
        let file =
            format!("algorithm = \"ed25519\"\nname = \"riverbank\"\nkey_id = \"{kid}\"\npublic = \"{PUBLIC}\"\n");
        let t = parse_keys(&file, None).unwrap();
        assert_eq!(t.keys, [TrustedKey { name: "riverbank".into(), key_id: kid.clone(), public: PUBLIC.into() }]);
        assert_eq!(parse_keys(&file, Some("River")).unwrap().keys[0].name, "River");
        assert_eq!(parse_keys(&format!("\u{feff}{file}"), None).unwrap().keys[0].key_id, kid);
        assert_eq!(parse_keys(&format!("  {PUBLIC}\n"), Some("tessel")).unwrap().keys[0].name, "tessel");
        assert!(parse_keys(PUBLIC, None).is_err(), "a bare key needs a name");
        let list = format!("format = \"mncf-keys/1\"\n\n[[key]]\nname = \"oakum\"\npublic = \"{PUBLIC}\"\n\n[[revoked]]\nid = \"0123456789abcdef\"\n");
        let t = parse_keys(&list, None).unwrap();
        assert_eq!((t.keys[0].name.as_str(), t.revoked.as_slice()), ("oakum", &["0123456789abcdef".to_string()][..]));
    }

    #[test]
    fn hostile_key_texts() {
        for bad in [
            String::new(),
            "not a key".into(),
            "AAAA".into(),
            format!("algorithm = \"ed25519\"\nname = \"x\"\nsecret = \"{PUBLIC}\"\n"),
            format!("algorithm = \"rsa\"\nname = \"x\"\npublic = \"{PUBLIC}\"\n"),
            format!("algorithm = \"ed25519\"\nname = \"x\"\nkey_id = \"0000000000000000\"\npublic = \"{PUBLIC}\"\n"),
            format!("algorithm = \"ed25519\"\nname = \"\"\npublic = \"{PUBLIC}\"\n"),
            "algorithm = \"ed25519\"\nname = \"x\"\npublic = \"AAAA\"\n".into(),
            "format = \"mncf-keys/1\"\n".into(),
            format!(
                "format = \"mncf-keys/1\"\n[[key]]\nname = \"x\"\nid = \"{}\"\npublic = \"{PUBLIC}\"\n",
                "f".repeat(16)
            ),
            "[[[".into(),
        ] {
            assert!(parse_keys(&bad, None).is_err(), "{bad:?} was taken");
        }
        let secret = format!("algorithm = \"ed25519\"\nsecret = \"{PUBLIC}\"\n");
        assert!(parse_keys(&secret, None).unwrap_err().to_string().contains("secret key file"));
    }

    #[test]
    fn the_list_is_a_trust_list_of_the_spec() {
        let d = folder("file");
        let f = TrustFile::new(&d);
        assert_eq!(f.read().unwrap(), Trusted::default());
        let k = parse_keys(PUBLIC, Some("tessel \"the\" author")).unwrap().keys;
        assert_eq!(f.add(&k).unwrap().len(), 1);
        assert!(f.add(&k).unwrap().is_empty(), "a key is on the list once");
        f.add_revoked(&["0123456789abcdef".into()]).unwrap();
        let text = std::fs::read_to_string(d.join("trusted.toml")).unwrap();
        let spec = read_trust_list(&text).unwrap();
        assert_eq!(spec.keys(&k[0].key_id)[0].0, "tessel \"the\" author");
        assert!(spec.revoked.contains("0123456789abcdef"));
        let store = Keys::new(&d, Box::new(MemoryStore::default()));
        let mine = store.create("Mine").unwrap();
        let all = everyone(&store, &f).unwrap();
        assert_eq!(all.keys(&mine.key_id).len(), 1);
        assert_eq!(all.keys(&k[0].key_id).len(), 1);
        f.remove(&k[0].key_id).unwrap();
        f.remove("0123456789abcdef").unwrap();
        assert!(f.remove(&k[0].key_id).is_err());
        assert_eq!(f.read().unwrap(), Trusted::default());
        std::fs::write(d.join("trusted.toml"), "format = \"other\"\n").unwrap();
        assert!(f.read().is_err(), "a broken list is said, never taken as empty");
        assert!(everyone(&store, &f).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
}
