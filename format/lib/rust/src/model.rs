//! The parts of an `.mncf` file after it was read and checked.

use std::fmt;

use crate::platforms::Platform;
use crate::update::{Release, Update};
use crate::value::{Num, Table};

/// The file cannot be used at all. `code` is one of Appendix D's codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MncfError {
    pub code: String,
    pub message: String,
}

impl MncfError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> MncfError {
        MncfError { code: code.into(), message: message.into() }
    }
}

impl fmt::Display for MncfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for MncfError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocKind {
    Module,
    ModuleBuilds,
    Pattern,
    Region,
    RegionBuilds,
    Address,
}

/// A place (section 6.2).
#[derive(Debug, Clone, PartialEq)]
pub struct Location {
    pub kind: LocKind,
    pub module: Option<String>,
    pub region: Option<String>,
    pub address: i128,
    pub offset: i128,
    /// Build key and offset, in file order.
    pub offsets: Vec<(String, i128)>,
    pub find: Vec<Option<u8>>,
    pub section: Option<String>,
    pub path: Vec<i128>,
}

impl Location {
    pub fn new(kind: LocKind) -> Location {
        Location {
            kind,
            module: None,
            region: None,
            address: 0,
            offset: 0,
            offsets: Vec::new(),
            find: Vec::new(),
            section: None,
            path: Vec::new(),
        }
    }
    pub fn offset_for(&self, build: &str) -> Option<i128> {
        self.offsets.iter().find(|(k, _)| k == build).map(|(_, v)| *v)
    }
}

/// A number of the file or a player value (`"$count"`).
#[derive(Debug, Clone, PartialEq)]
pub enum Amount {
    Num(Num),
    Ref(String),
}

impl PartialEq for Num {
    fn eq(&self, other: &Num) -> bool {
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => a == b,
            (Num::Float(a), Num::Float(b)) => a.to_bits() == b.to_bits(),
            (Num::Bool(a), Num::Bool(b)) => a == b,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Encode {
    pub insn: String,
    pub width: u32,
    pub rd: u32,
    pub value: Amount,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Patch {
    pub at: Location,
    pub expect: Vec<u8>,
    pub bytes: Option<Vec<u8>>,
    pub encode: Option<Encode>,
    pub asm: Option<Table>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WriteValue {
    Bytes(Vec<u8>),
    Num(Num),
    Ref(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum WriteExpect {
    Bytes(Vec<u8>),
    Num(Num),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Write {
    pub at: Location,
    pub typ: String,
    pub value: WriteValue,
    pub expect: Option<WriteExpect>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Override {
    pub function: Location,
    pub action: String,
    pub value: Option<Amount>,
    pub expect: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Read {
    pub at: Location,
    pub typ: String,
    pub label: Option<String>,
}

/// What a condition compares with.
#[derive(Debug, Clone, PartialEq)]
pub enum CondValue {
    /// `changed` compares with nothing.
    None,
    Num(Num),
    Ref(String),
    Range(Num, Num),
    /// Another place and its type.
    Place(Location, String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Condition {
    pub at: Location,
    pub typ: String,
    pub op: String,
    pub value: CondValue,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Patch(Patch),
    Write(Write),
    Override(Override),
    Read(Read),
    Condition(Condition),
}

impl Op {
    /// The location the operation acts on.
    pub fn at(&self) -> &Location {
        match self {
            Op::Patch(p) => &p.at,
            Op::Write(w) => &w.at,
            Op::Override(o) => &o.function,
            Op::Read(r) => &r.at,
            Op::Condition(c) => &c.at,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Raw {
    pub syntax: String,
    pub build: String,
    pub code: String,
}

/// A list of named whole numbers, in file order (`choices`, `flags`).
pub type ChoiceList = Vec<(i128, String)>;

#[derive(Debug, Clone, PartialEq)]
pub struct ValueSpec {
    pub id: String,
    pub typ: String,
    pub default: Num,
    pub min: Option<Num>,
    pub max: Option<Num>,
    pub step: Option<Num>,
    pub unit: Option<String>,
    pub display: String,
    pub choices: Option<ChoiceList>,
    pub flags: Option<ChoiceList>,
}

impl ValueSpec {
    pub fn has_choice(&self, n: Num) -> bool {
        match &self.choices {
            None => true,
            Some(list) => list.iter().any(|(k, _)| Num::Int(*k).same(n)),
        }
    }
}

/// One cheat. `problem` is the reason it is refused whatever the runtime, or None.
#[derive(Debug, Clone)]
pub struct Cheat {
    pub index: usize,
    pub id: String,
    pub table: Table,
    pub problem: Option<String>,
    pub name: Option<String>,
    pub about: Option<String>,
    pub group: Option<String>,
    pub tags: Vec<String>,
    pub default: bool,
    pub master: bool,
    pub run: String,
    pub duration: Option<f64>,
    pub hold: Option<String>,
    pub toggle: Option<String>,
    pub press: Option<String>,
    pub requires: Vec<String>,
    pub excludes: Vec<String>,
    pub radio: Option<String>,
    pub match_: String,
    pub trigger: String,
    pub interval: i128,
    /// Value specs in file order.
    pub values: Vec<ValueSpec>,
    /// Patches, writes, overrides, reads and conditions, in file order.
    pub ops: Vec<Op>,
    pub raw: Vec<Raw>,
}

impl Cheat {
    pub fn new(index: usize, id: &str, table: Table) -> Cheat {
        Cheat {
            index,
            id: id.to_string(),
            table,
            problem: None,
            name: None,
            about: None,
            group: None,
            tags: Vec::new(),
            default: false,
            master: false,
            run: "on".into(),
            duration: None,
            hold: None,
            toggle: None,
            press: None,
            requires: Vec::new(),
            excludes: Vec::new(),
            radio: None,
            match_: "all".into(),
            trigger: "while".into(),
            interval: 1,
            values: Vec::new(),
            ops: Vec::new(),
            raw: Vec::new(),
        }
    }
    pub fn value(&self, id: &str) -> Option<&ValueSpec> {
        self.values.iter().find(|v| v.id == id)
    }
    pub fn core_ops(&self) -> impl Iterator<Item = &Op> {
        self.ops.iter().filter(|op| !matches!(op, Op::Condition(_)))
    }
    pub fn has_core_ops(&self) -> bool {
        self.core_ops().next().is_some()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Build {
    pub key: String,
    pub version: String,
    /// Module name and identity, in file order.
    pub modules: Vec<(String, String)>,
}

impl Build {
    pub fn module(&self, name: &str) -> Option<&str> {
        self.modules.iter().find(|(n, _)| n == name).map(|(_, id)| id.as_str())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub cheats: Vec<String>,
    pub values: Vec<(String, Num)>,
}

/// The result of section 12 for a file or a pack manifest.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SignatureResult {
    /// verified, unsigned, unknown-key, invalid or revoked.
    pub result: String,
    /// Names of the trusted keys that signed it.
    pub signers: Vec<String>,
    /// Key ids of every signature line, in order.
    pub key_ids: Vec<String>,
    /// Key id and public key of each line that verified (section 17.2), in the order first seen.
    pub verified: Vec<(String, [u8; 32])>,
}

impl SignatureResult {
    pub fn plain(result: &str) -> SignatureResult {
        SignatureResult { result: result.to_string(), ..Default::default() }
    }
    pub fn verified_key(&self, kid: &str) -> Option<&[u8; 32]> {
        self.verified.iter().find(|(k, _)| k == kid).map(|(_, v)| v)
    }
}

/// A loaded `.mncf` file.
#[derive(Debug, Clone)]
pub struct MncfFile {
    pub data: Vec<u8>,
    /// The bytes a signature covers.
    pub signed: Vec<u8>,
    pub signature: SignatureResult,
    /// The document as read.
    pub doc: Table,
    pub name: String,
    pub platform: &'static Platform,
    pub game_id: String,
    pub game_name: Option<String>,
    pub authors: Vec<String>,
    pub about: Option<String>,
    pub file_version: Option<String>,
    /// The file's identity across its versions (section 17).
    pub id: Option<String>,
    /// Public keys of `signers` (section 12).
    pub signers: Vec<[u8; 32]>,
    pub update: Option<Update>,
    /// Change entries, newest first.
    pub changes: Vec<Release>,
    pub language: String,
    /// Format, name and site of the source a converter read.
    pub origin: Option<Table>,
    pub required: Vec<String>,
    pub optional: Vec<String>,
    /// Builds in file order.
    pub builds: Vec<Build>,
    pub choices: Vec<(String, ChoiceList)>,
    pub cheats: Vec<Cheat>,
    pub presets: Vec<Preset>,
    pub i18n: Table,
    pub warnings: Vec<String>,
}

impl MncfFile {
    pub fn cheat(&self, id: &str) -> Option<&Cheat> {
        self.cheats.iter().find(|c| c.id == id)
    }
    pub fn cheat_index(&self, id: &str) -> Option<usize> {
        self.cheats.iter().position(|c| c.id == id)
    }
    pub fn build(&self, key: &str) -> Option<&Build> {
        self.builds.iter().find(|b| b.key == key)
    }
}
