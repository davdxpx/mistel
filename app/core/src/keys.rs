//! Key files, signatures and trust lists: what `mistel keygen`, `sign` and `verify` do (spec, sections 12 and 13).
//!
//! A secret key file is TOML with the 32-byte Ed25519 secret key in base64; it stays on the author's own machine and
//! never goes into a repository. A public key file holds the public key, its key id and the name a trust list shows.
//! The app keeps secret keys in the OS keychain instead ([`crate::keystore`]); these files are for the command line
//! and for moving a key into the app.

use std::path::{Path, PathBuf};

use mncf::pack::read_pack;
use mncf::signature::{self, key_id, public_key};
use mncf::write::string;
use mncf::{update, SignatureResult, TrustList, Value};
use zeroize::Zeroizing;

use crate::error::{io_error, read, write, Error, Result};
use crate::text::{string_list, Text};
use crate::Seed;

/// The git work tree a path lies in, or None.
pub fn repository_of(path: &Path) -> Option<PathBuf> {
    let p = std::path::absolute(path).ok()?;
    p.ancestors().find(|a| a.join(".git").exists()).map(Path::to_path_buf)
}

/// The folder this crate's sources are in: the Mistel repository a key must never go into.
fn tools() -> PathBuf {
    std::path::absolute(env!("CARGO_MANIFEST_DIR")).unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}

/// Why a secret key must not be written at path, or None: never in the Mistel repository, and in another git work
/// tree only where git ignores the file.
pub fn unsafe_place(path: &Path) -> Option<String> {
    let root = repository_of(path)?;
    if tools().ancestors().any(|a| a == root) {
        return Some(format!("{} is inside the Mistel repository", path.display()));
    }
    let ignored = std::process::Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["check-ignore", "-q"])
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    (!ignored)
        .then(|| format!("{} is inside the git work tree {} and not ignored there", path.display(), root.display()))
}

/// A new secret key from the OS's random source.
pub fn new_seed() -> Result<Seed> {
    let mut seed = Zeroizing::new([0u8; 32]);
    getrandom::fill(seed.as_mut()).map_err(|e| Error::Key(format!("no random bytes from the system: {}", e)))?;
    Ok(seed)
}

/// The text of a public key file.
pub fn public_text(name: &str, public: &[u8; 32]) -> String {
    format!(
        "algorithm = \"ed25519\"\nname = {}\nkey_id = \"{}\"\npublic = \"{}\"\n",
        string(name),
        key_id(public),
        mncf::base64::encode(public)
    )
}

/// The file name stem of a key's name.
pub fn stem(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let s = s.trim_matches('-');
    if s.is_empty() {
        "key".into()
    } else {
        s.to_string()
    }
}

/// Writes `<folder>/<name>.key` (secret) and `<folder>/<name>.pub`, and returns their paths.
pub fn keygen(name: &str, folder: &Path, seed: Option<&Seed>) -> Result<(PathBuf, PathBuf)> {
    let s = stem(name);
    let (secret_path, public_path) = (folder.join(format!("{}.key", s)), folder.join(format!("{}.pub", s)));
    if let Some(why) = unsafe_place(&secret_path) {
        return Err(Error::Key(why + ": keep secret keys outside repositories"));
    }
    for p in [&secret_path, &public_path] {
        if p.exists() {
            return Err(Error::Key(format!("{} exists already", p.display())));
        }
    }
    let seed = match seed {
        Some(s) => s.clone(),
        None => new_seed()?,
    };
    let public = public_key(&seed);
    let secret = Zeroizing::new(format!(
        "# An mncf signing key. Keep it offline and never commit it.\nalgorithm = \"ed25519\"\nname = {}\nkey_id = \"{}\"\n\
         secret = \"{}\"\n",
        string(name),
        key_id(&public),
        Zeroizing::new(mncf::base64::encode(seed.as_ref())).as_str()
    ));
    std::fs::create_dir_all(folder).map_err(|e| io_error(folder, &e))?;
    write_new_private(&secret_path, secret.as_bytes())?;
    write(&public_path, public_text(name, &public).as_bytes())?;
    Ok((secret_path, public_path))
}

/// Creates a file only its owner may read, and fails where it exists.
fn write_new_private(path: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f = o.open(path).map_err(|e| io_error(path, &e))?;
    f.write_all(data).map_err(|e| io_error(path, &e))
}

/// The largest key file read: a real one is a few hundred bytes.
pub const MAX_KEY_FILE: u64 = 64 * 1024;

/// The name and the 32 key bytes of a key file's `field` (`secret` or `public`). The file's bytes and the key's text
/// are wiped from memory once read.
fn key_file(path: &Path, field: &str) -> Result<(String, Zeroizing<[u8; 32]>)> {
    let bad = |why: String| Error::Key(format!("{}: not a key file with `{}` ({})", path.display(), field, why));
    let size = std::fs::metadata(path).map_err(|e| bad(io_error(path, &e).to_string()))?.len();
    if size > MAX_KEY_FILE {
        return Err(bad(format!("{} bytes, more than a key file has", size)));
    }
    let data = Zeroizing::new(std::fs::read(path).map_err(|e| bad(io_error(path, &e).to_string()))?);
    let text = std::str::from_utf8(&data).map_err(|e| bad(e.to_string()))?;
    let mut doc = mncf::toml::parse(text).map_err(|e| bad(e.0))?;
    // taken out of the document, so that the key's text is wiped with this value
    let b64 = match doc.remove(field) {
        Some(Value::Str(s)) => Zeroizing::new(s),
        _ => return Err(bad(format!("'{}'", field))),
    };
    let raw = Zeroizing::new(mncf::base64::decode_canonical(&b64).ok_or_else(|| bad("Invalid base64".into()))?);
    if doc.get("algorithm").and_then(Value::as_str) != Some("ed25519") || raw.len() != 32 {
        return Err(Error::Key(format!("{}: not an ed25519 key", path.display())));
    }
    let mut key = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(&raw);
    let name = match doc.get("name").and_then(Value::as_str) {
        Some(n) => n.to_string(),
        None => path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
    };
    Ok((name, key))
}

pub fn read_secret(path: &Path) -> Result<(String, Seed)> {
    key_file(path, "secret")
}

pub fn read_public(path: &Path) -> Result<(String, [u8; 32])> {
    key_file(path, "public").map(|(n, k)| (n, *k))
}

/// A trust list of public key files, without the revoked key ids.
pub fn trust_list(public_paths: &[PathBuf], revoked: &[String]) -> Result<TrustList> {
    let mut trust = TrustList::new();
    for p in public_paths {
        let (name, public) = read_public(p)?;
        trust.trust(&name, public);
    }
    for kid in revoked {
        trust.revoke(kid);
    }
    Ok(trust)
}

/// The bytes of a file with one more signature line. The file must end with a line end, and whatever follows its
/// first signature line must be signature lines.
pub fn sign_bytes(data: &[u8], seed: &Seed) -> Result<Vec<u8>> {
    let (signed, _, clean) = signature::split(data);
    if !clean {
        return Err(Error::Key("the file has other lines after its first signature line".into()));
    }
    if !signed.ends_with(b"\n") {
        return Err(Error::Key("the file must end with a line end before it is signed".into()));
    }
    let mut out = data.to_vec();
    out.extend(signature::sign_line(seed, signed));
    Ok(out)
}

/// The public keys of the `signers` key of a file or a manifest.
pub fn signers_of(data: &[u8]) -> Result<Vec<[u8; 32]>> {
    let doc = mncf::parse_toml(&mncf::decode(data)?)?;
    Ok(update::read_signers(&doc, &mut Vec::new()))
}

/// The bytes with the seed's public key in `signers`, where they have no signature line yet, so that the key is
/// covered by the signature (spec, section 12). A file signed already keeps its bytes, as changing them would break
/// its signatures. Returns (bytes, whether the key is in signers).
pub fn with_signer(data: &[u8], seed: &Seed) -> Result<(Vec<u8>, bool)> {
    let public = public_key(seed);
    let have = signers_of(data)?;
    if have.contains(&public) {
        return Ok((data.to_vec(), true));
    }
    let (signed, lines, _) = signature::split(data);
    if !lines.is_empty() {
        return Ok((data.to_vec(), false));
    }
    let mut keys = have.clone();
    keys.push(public);
    let texts: Vec<String> = keys.iter().map(|k| mncf::base64::encode(k)).collect();
    let mut t = Text::new(&String::from_utf8_lossy(signed));
    t.set_top("signers", &string_list(&texts), &["file_version", "id", "name"]);
    let out = t.text().into_bytes();
    if signers_of(&out)? != keys {
        return Err(Error::Key("the signers line could not be written".into()));
    }
    Ok((out, true))
}

/// Signs a file, or a pack's manifest, in place or into `out`. Returns whether the key is in `signers`.
pub fn sign_file(path: &Path, seed: &Seed, out: Option<&Path>) -> Result<bool> {
    let data = read(path)?;
    let (result, listed) = if path.to_string_lossy().ends_with(".mncp") {
        crate::pack::sign_pack(&data, seed)?
    } else {
        mncf::load(&data, None)?;
        let (data, listed) = with_signer(&data, seed)?;
        (sign_bytes(&data, seed)?, listed)
    };
    write(out.unwrap_or(path), &result)?;
    Ok(listed)
}

/// The signature result of a file, checked with the keys of its signers where it loads.
fn file_signature(data: &[u8], trust: Option<&TrustList>) -> SignatureResult {
    match mncf::load(data, trust) {
        Ok(f) => f.signature,
        Err(_) => signature::check(data, trust, &[]),
    }
}

fn line(label: &str, r: &SignatureResult) -> String {
    let mut text = format!("{}: {}", label, r.result);
    if !r.signers.is_empty() {
        text += &format!(" by {}", r.signers.join(", "));
    }
    if !r.key_ids.is_empty() {
        text += &format!(" (key ids {})", r.key_ids.join(", "));
    }
    if r.result == "unknown-key" && !r.verified.is_empty() {
        let kids: Vec<&str> = r.verified.iter().map(|(k, _)| k.as_str()).collect();
        text += &format!("; checked with the keys in its signers: {}", kids.join(", "));
    }
    text
}

/// Lines that say what a file's or a pack's signatures are, and whether it may be applied.
pub fn verify(path: &Path, trust: Option<&TrustList>) -> Result<(bool, Vec<String>)> {
    let data = read(path)?;
    let mut out = Vec::new();
    if path.to_string_lossy().ends_with(".mncp") {
        let pack = read_pack(&data, trust)?;
        out.push(line("pack.toml", &pack.signature));
        for f in &pack.files {
            match (&f.data, f.status.as_str()) {
                (Some(d), "ok") => out.push(line(&f.path, &file_signature(d, trust))),
                _ => out.push(format!("{}: {}", f.path, f.status)),
            }
        }
        return Ok((pack.usable() && pack.files.iter().all(|f| f.status == "ok"), out));
    }
    let r = file_signature(&data, trust);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    out.push(line(&name, &r));
    Ok((r.result != "invalid" && r.result != "revoked", out))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: [u8; 32] = [
        0x9d, 0x61, 0xb1, 0x9d, 0xef, 0xfd, 0x5a, 0x60, 0xba, 0x84, 0x4a, 0xf4, 0x92, 0xec, 0x2c, 0xc4, 0x44, 0x49,
        0xc5, 0x69, 0x7b, 0x32, 0x69, 0x19, 0x70, 0x3b, 0xac, 0x03, 0x1c, 0xae, 0x7f, 0x60,
    ];

    #[test]
    fn refuses() {
        assert!(sign_bytes(b"format = \"mncf/1\"", &Zeroizing::new(SEED)).is_err());
        // Only where the sources are a git work tree: in a copy without .git this would write a real key here.
        if repository_of(&tools()).is_some() {
            assert!(keygen("Test", &tools().join("never-here"), None).is_err());
        }
        assert_eq!(stem("Test key"), "Test-key");
        assert_eq!(stem("--"), "key");
    }

    #[test]
    fn review_a_key_file_is_read_only_up_to_its_size() {
        let d = std::env::temp_dir().join(format!("mistel-core-keyfile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("big.key");
        let mut text = String::from(
            "algorithm = \"ed25519\"\nname = \"x\"\nsecret = \"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\"\n",
        );
        text += &"# padding\n".repeat(8000);
        std::fs::write(&p, &text).unwrap();
        assert!(read_secret(&p).unwrap_err().to_string().contains("more than a key file has"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn keys_go_nowhere_near_a_repository() {
        let d = std::env::temp_dir().join(format!("mistel-core-keys-{}", std::process::id()));
        // a run that stopped half way under a process id used again left its keys here
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("repo").join(".git")).unwrap();
        assert!(keygen("Test", &d.join("repo").join("keys"), None).is_err());
        if repository_of(&d).is_none() {
            let (secret, public) = keygen("Test key", &d.join("keys"), Some(&Zeroizing::new(SEED))).unwrap();
            assert_eq!(*read_secret(&secret).unwrap().1, SEED);
            assert_eq!(read_public(&public).unwrap().1, public_key(&SEED));
            assert!(keygen("Test key", &d.join("keys"), None).is_err());
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
