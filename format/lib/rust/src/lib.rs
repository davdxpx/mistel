//! Reads, writes and converts files of the Mistel Native Cheat Format, version 1 (`mncf/1`).
//!
//! ```no_run
//! # fn main() -> Result<(), mncf::MncfError> {
//! # let data = Vec::new();
//! let f = mncf::load(&data, None)?;                      // the bytes of an .mncf file
//! let rt = mncf::Runtime::new("switch");                  // what the runtime has: modules, memory, capabilities
//! let ev = mncf::evaluate(&f, &rt, &mncf::Choices::default());
//! for c in &ev.cheats {
//!     println!("{}: {} {}", c.id, c.state, c.reason);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! [`Engine`] runs the cheats pass by pass, [`write`] writes `.mncf` text, [`convert`] converts Atmosphère cheat
//! files and IPS, IPS32 and IPSwitch patch files, [`pack`] reads packs, [`update`] checks new versions (section 17).
//!
//! Every reader in this crate takes untrusted bytes: nothing in it panics on a broken input, and the sizes of
//! section 13 and Appendix D bound what it reads. Only the C interface in [`ffi`] uses `unsafe`.

#![deny(unsafe_code)]
#![allow(clippy::type_complexity)]

pub mod arm64;
pub mod atmosphere;
pub mod base64;
pub mod convert;
pub mod encode;
pub mod engine;
pub mod evaluate;
#[allow(unsafe_code)]
pub mod ffi;
pub mod lz4;
pub mod model;
pub mod module;
pub mod pack;
pub mod patches;
pub mod pattern;
pub mod platforms;
pub mod scalar;
pub mod schema;
pub mod signature;
pub mod toml;
pub mod update;
pub mod value;
pub mod write;
pub mod zip;

pub use engine::{Change, CheatState, Engine, Pass, Shown};
pub use evaluate::{evaluate, find_all, identify, CheatResult, Choices, Evaluation, Module, ResolvedOp, Runtime};
pub use model::{MncfError, MncfFile, SignatureResult};
pub use schema::KNOWN_EXTENSIONS;
pub use signature::{key_id, read_trust_list, TrustList};
pub use value::{Num, Table, Value};

/// Bytes of one file, and of one entry of a pack.
pub const MAX_FILE: usize = 16 * 1024 * 1024;
/// Levels arrays and tables may nest (the file itself is level 0).
pub const MAX_DEPTH: usize = toml::MAX_NESTING;

/// The text of a file's bytes, checked against section 2: UTF-8 without a byte order mark, LF line ends.
pub fn decode(data: &[u8]) -> Result<String, MncfError> {
    if data.starts_with(b"\xEF\xBB\xBF") {
        return Err(MncfError::new("encoding", "the file starts with a byte order mark"));
    }
    let text = std::str::from_utf8(data)
        .map_err(|e| MncfError::new("encoding", format!("the file is not UTF-8 (at byte {})", e.valid_up_to())))?;
    if text.contains('\r') {
        return Err(MncfError::new("encoding", "the file has CR characters; line ends are LF only"));
    }
    Ok(text.to_string())
}

fn has_dates(v: &Value) -> bool {
    match v {
        Value::Datetime(_) => true,
        Value::Array(a) => a.iter().any(has_dates),
        Value::Table(t) => t.values().any(has_dates),
        _ => false,
    }
}

/// The TOML document of a text, without date or time values and nested at most MAX_DEPTH levels.
pub fn parse_toml(text: &str) -> Result<Table, MncfError> {
    let doc = toml::parse(text).map_err(|e| MncfError::new("toml", e.0))?;
    if doc.values().any(has_dates) {
        return Err(MncfError::new("toml", "the format has no date or time values"));
    }
    Ok(doc)
}

/// Reads and checks an `.mncf` file. Fails with MncfError when the file cannot be used at all.
pub fn load(data: &[u8], trust: Option<&TrustList>) -> Result<MncfFile, MncfError> {
    if data.len() > MAX_FILE {
        return Err(MncfError::new("size", format!("the file has more than {} bytes", MAX_FILE)));
    }
    let text = decode(data)?;
    let doc = parse_toml(&text)?;
    let p = schema::build_file(doc)?;
    let sig = signature::check(data, trust, &p.signers);
    let (signed, _, _) = signature::split(data);
    Ok(MncfFile {
        data: data.to_vec(),
        signed: signed.to_vec(),
        signature: sig,
        doc: p.doc,
        name: p.name,
        platform: p.platform,
        game_id: p.game_id,
        game_name: p.game_name,
        authors: p.authors,
        about: p.about,
        file_version: p.file_version,
        id: p.id,
        signers: p.signers,
        update: p.update,
        changes: p.changes,
        language: p.language.unwrap_or_else(|| "en".into()),
        origin: p.origin,
        required: p.required,
        optional: p.optional,
        builds: p.builds,
        choices: p.choices,
        cheats: p.cheats,
        presets: p.presets,
        i18n: p.i18n,
        warnings: p.warnings,
    })
}
