//! `.mncp` packs: made, signed and given new versions, as `mistel pack` and `mistel sign` do (spec, sections 13 and
//! 17).

use std::path::{Path, PathBuf};

use mncf::pack::{read_pack, valid_path, Pack};
use mncf::signature::{self, public_key, sha256_hex};
use mncf::update::{self, Release};
use mncf::write::string;
use mncf::zip::{crc32, Archive};
use serde::Serialize;

use crate::error::{read, write, Error, Result};
use crate::keys::{sign_bytes, with_signer};
use crate::release::{diff, entry_block, next_version, pairs, today, why};
use crate::text::string_list;
use crate::Seed;

/// A ZIP file of deflated entries, dated 1980-01-01 as Python's `zipfile` writes them for the tools.
pub fn zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let packed = miniz_oxide::deflate::compress_to_vec(data, 6);
        let mut head = Vec::new();
        head.extend_from_slice(&20u16.to_le_bytes()); // version needed
        head.extend_from_slice(&0u16.to_le_bytes()); // flags
        head.extend_from_slice(&8u16.to_le_bytes()); // deflate
        head.extend_from_slice(&[0, 0, 0x21, 0]); // 00:00, 1980-01-01
        head.extend_from_slice(&crc.to_le_bytes());
        head.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        head.extend_from_slice(&(data.len() as u32).to_le_bytes());
        head.extend_from_slice(&(name.len() as u16).to_le_bytes());
        head.extend_from_slice(&0u16.to_le_bytes()); // extra
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&head);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&packed);
        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&[20, 3]); // made by: version 2.0, Unix
        central.extend_from_slice(&head);
        central.extend_from_slice(&[0, 0, 0, 0, 0, 0]); // comment, disk, internal attributes
        central.extend_from_slice(&(0o644u32 << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

/// The entries of a ZIP file but its folders, each at most one file's size.
pub fn entries(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let a = Archive::open(data).map_err(|e| Error::Key(format!("not a ZIP file ({})", e.0)))?;
    a.entries
        .iter()
        .filter(|e| !e.name.ends_with('/'))
        .map(|e| {
            let d = a.read(e, mncf::MAX_FILE).map_err(|z| Error::Key(format!("{}: {}", e.name, z.0)))?;
            Ok((e.name.clone(), d))
        })
        .collect()
}

/// A pack with its manifest signed once more, with the key in its signers where it has no signature yet.
/// Returns (bytes, whether the key is in signers).
pub fn sign_pack(data: &[u8], seed: &Seed) -> Result<(Vec<u8>, bool)> {
    let mut items = entries(data)?;
    if !items.iter().any(|(n, _)| n == "pack.toml") {
        return Err(Error::Key("the pack has no pack.toml".into()));
    }
    let mut listed = false;
    for (n, d) in items.iter_mut() {
        if n == "pack.toml" {
            let (with, l) = with_signer(d, seed)?;
            listed = l;
            *d = sign_bytes(&with, seed)?;
        }
    }
    Ok((zip(&items), listed))
}

/// What goes into a pack's manifest besides its files.
#[derive(Debug, Clone, Default)]
pub struct Manifest {
    pub name: String,
    pub authors: Vec<String>,
    pub about: Option<String>,
    pub file_version: Option<String>,
    /// The pack's id across its versions (spec, section 17).
    pub id: Option<String>,
    pub url: Option<String>,
    /// Change entries, newest first.
    pub changes: Vec<Release>,
}

/// The bytes of a pack of these (path in the pack, bytes) files, each checked as an `.mncf` file first. The seeds
/// sign the manifest, with their public keys in its signers.
pub fn make_pack(files: &[(String, Vec<u8>)], m: &Manifest, seeds: &[Seed]) -> Result<Vec<u8>> {
    let mut lines = vec!["format = \"mncf-pack/1\"".to_string(), format!("name = {}", string(&m.name))];
    if let Some(id) = m.id.as_deref().filter(|s| !s.is_empty()) {
        lines.push(format!("id = {}", string(id)));
    }
    if !m.authors.is_empty() {
        lines.push(format!("authors = {}", string_list(&m.authors)));
    }
    if let Some(a) = m.about.as_deref().filter(|s| !s.is_empty()) {
        lines.push(format!("about = {}", string(a)));
    }
    if let Some(v) = m.file_version.as_deref().filter(|s| !s.is_empty()) {
        lines.push(format!("file_version = {}", string(v)));
    }
    if !seeds.is_empty() {
        let keys: Vec<String> = seeds.iter().map(|s| mncf::base64::encode(&public_key(s))).collect();
        lines.push(format!("signers = {}", string_list(&keys)));
    }
    if let Some(u) = m.url.as_deref().filter(|s| !s.is_empty()) {
        lines.extend(["".into(), "[update]".into(), format!("url = {}", string(u))]);
    }
    for r in &m.changes {
        lines.push(String::new());
        lines.extend(entry_block(r));
    }
    let mut seen: Vec<&str> = Vec::new();
    for (path, data) in files {
        if !valid_path(path) || path == "pack.toml" || seen.contains(&path.as_str()) {
            return Err(Error::Key(format!("{} cannot be a path in a pack", crate::text::repr(path))));
        }
        seen.push(path);
        mncf::load(data, None)?;
        lines.extend([
            "".into(),
            "[[file]]".into(),
            format!("path = {}", string(path)),
            format!("sha256 = \"{}\"", sha256_hex(data)),
        ]);
    }
    let signed = (lines.join("\n") + "\n").into_bytes();
    let mut text = signed.clone();
    for s in seeds {
        text.extend(signature::sign_line(s, &signed));
    }
    let mut all = vec![("pack.toml".to_string(), text)];
    all.extend(files.iter().cloned());
    let pack = zip(&all);
    read_pack(&pack, None)?;
    Ok(pack)
}

/// A pack run: what `mistel pack` takes.
#[derive(Default)]
pub struct Request {
    pub output: PathBuf,
    pub files: Vec<PathBuf>,
    pub name: String,
    pub authors: Vec<String>,
    pub about: Option<String>,
    pub file_version: Option<String>,
    /// The name of each key and its secret.
    pub keys: Vec<(String, Seed)>,
    pub id: Option<String>,
    pub url: Option<String>,
    pub previous: Option<PathBuf>,
    pub text: Option<String>,
    pub date: Option<String>,
    /// `old=new` texts.
    pub renamed: Vec<String>,
    pub fixed: Vec<String>,
    pub force: bool,
}

/// What a pack run wrote.
#[derive(Debug, Clone, Serialize)]
pub struct Packed {
    pub path: PathBuf,
    pub files: usize,
    pub version: Option<String>,
    pub signed: bool,
}

fn base_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// `mistel pack`: puts files into a pack, as a new version of `previous` where given.
pub fn pack(r: Request) -> Result<Packed> {
    let mut files = Vec::new();
    for p in &r.files {
        files.push((base_name(p), read(p)?));
    }
    let seeds: Vec<Seed> = r.keys.iter().map(|(_, s)| s.clone()).collect();
    let previous: Option<Pack> = match &r.previous {
        Some(p) => Some(read_pack(&read(p)?, None)?),
        None => None,
    };
    let (data, version) = pack_bytes(&files, previous.as_ref(), &r, &seeds)?;
    if let (Some(prev), Some(path)) = (&previous, &r.previous) {
        let check = update::check_pack(prev, &data, None);
        if !check.ok() && !r.force {
            return Err(Error::Value(format!(
                "runtimes would not take this pack as a new version of {}: {}{}; --force writes it anyway",
                path.display(),
                check.reason,
                why(&check.reason)
            )));
        }
    }
    write(&r.output, &data)?;
    Ok(Packed { path: r.output, files: files.len(), version, signed: !seeds.is_empty() })
}

/// The bytes of a pack of these (path in the pack, bytes) files, as a new version of `previous` where given, and its
/// version: what `mistel pack` makes, without reading or writing a file. `r.files`, `r.output`, `r.previous` and
/// `r.keys` are not read; the seeds sign the manifest.
pub fn pack_bytes(
    files: &[(String, Vec<u8>)],
    previous: Option<&Pack>,
    r: &Request,
    seeds: &[Seed],
) -> Result<(Vec<u8>, Option<String>)> {
    let (mut version, mut changes, mut pack_id, mut url) =
        (r.file_version.clone(), Vec::new(), r.id.clone(), r.url.clone());
    let date = || r.date.clone().unwrap_or_else(today);
    let is_version = |v: &Option<String>| v.as_deref().is_some_and(update::is_version);
    if let Some(prev) = previous {
        pack_id = pack_id.or_else(|| prev.id.clone());
        url = url.or_else(|| prev.update.as_ref().map(|u| u.url.clone()));
        let v = version.clone().unwrap_or_else(|| next_version(prev.file_version.as_deref()));
        if !update::above(Some(&v), prev.file_version.as_deref()) {
            return Err(Error::Value(format!(
                "version {} is not above the previous version {}",
                v,
                prev.file_version.as_deref().unwrap_or("None")
            )));
        }
        let old: Vec<String> = prev.files.iter().map(|f| f.path.clone()).collect();
        let new: Vec<String> = files.iter().map(|(n, _)| n.clone()).collect();
        let d = diff(&old, &new, &pairs(&r.renamed)?, &r.fixed)?;
        changes.push(Release {
            version: v.clone(),
            date: Some(date()),
            text: r.text.clone(),
            added: d.added,
            fixed: d.fixed,
            removed: d.removed,
            renamed: d.renamed,
        });
        changes.extend(prev.changes.iter().cloned());
        version = Some(v);
    } else if r.text.as_deref().is_some_and(|t| !t.is_empty()) {
        if !is_version(&version) {
            return Err(Error::Value("a change entry needs --file-version, numbers separated by dots".into()));
        }
        changes.push(Release {
            version: version.clone().unwrap_or_default(),
            date: Some(date()),
            text: r.text.clone(),
            ..Release::default()
        });
    }
    if (url.as_deref().is_some_and(|u| !u.is_empty()) || !changes.is_empty()) && !is_version(&version) {
        return Err(Error::Value(
            "a pack with --url or change entries needs --file-version, numbers separated by dots".into(),
        ));
    }
    if url.as_deref().is_some_and(|u| !u.is_empty()) && pack_id.as_deref().is_none_or(str::is_empty) {
        return Err(Error::Value("a pack with --url needs --id, so that runtimes can tell its versions apart".into()));
    }
    let manifest = Manifest {
        name: r.name.clone(),
        authors: r.authors.clone(),
        about: r.about.clone(),
        file_version: version.clone(),
        id: pack_id,
        url,
        changes,
    };
    Ok((make_pack(files, &manifest, seeds)?, version))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_reads_back() {
        let z = zip(&[("pack.toml".into(), b"format = 1\n".to_vec()), ("a.mncf".into(), vec![7; 3000])]);
        assert_eq!(
            entries(&z).unwrap(),
            vec![("pack.toml".into(), b"format = 1\n".to_vec()), ("a.mncf".into(), vec![7; 3000])]
        );
    }

    #[test]
    fn refuses_bad_paths() {
        assert!(make_pack(&[("../x.mncf".into(), vec![])], &Manifest { name: "x".into(), ..Default::default() }, &[])
            .is_err());
    }
}
