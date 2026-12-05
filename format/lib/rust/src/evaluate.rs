//! Identifies the build and gives every cheat its state and reason (sections 5, 6, 11 and Appendix B).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::encode;
use crate::model::*;
use crate::platforms::Platform;
use crate::scalar::{self, fits, hex_bytes, is_float_type, type_size};
use crate::value::{Num, Table, Value};

pub const CAPABILITIES: [&str; 6] = ["guest-read", "guest-write", "code-bytes", "code-hook", "buttons", "display"];
/// Parts of the core a runtime may not have yet (spec, section 11.1), in the order they are checked.
pub const FEATURES: [&str; 13] = [
    "run.once",
    "run.action",
    "run.timed",
    "run.monitor",
    "hold",
    "toggle",
    "press",
    "when",
    "when.many",
    "match.any",
    "trigger.enter",
    "interval",
    "override",
];

/// A code module that runs: its identity, where it is loaded, and its bytes as the module file gave them.
///
/// `sections` maps "code", "rodata" and "data" to (start, end) offsets. Without them, the whole module is code.
#[derive(Debug, Clone)]
pub struct Module {
    pub id: Option<String>,
    pub base: u64,
    pub data: Option<Arc<Vec<u8>>>,
    pub size: Option<usize>,
    pub sections: Vec<(String, (usize, usize))>,
}

impl Module {
    pub fn new(
        id: Option<&str>,
        base: u64,
        data: Option<Arc<Vec<u8>>>,
        size: Option<usize>,
        sections: Option<Vec<(String, (usize, usize))>>,
    ) -> Module {
        let size = size.or_else(|| data.as_ref().map(|d| d.len()));
        let sections = match sections.filter(|s| !s.is_empty()) {
            Some(s) => s,
            None => size.map(|n| vec![("code".to_string(), (0, n))]).unwrap_or_default(),
        };
        Module { id: id.map(str::to_string), base, data, size, sections }
    }

    pub fn section(&self, name: &str) -> Option<(usize, usize)> {
        self.sections.iter().find(|(n, _)| n == name).map(|(_, r)| *r)
    }

    pub fn search_ranges(&self, section: Option<&str>) -> Vec<(usize, usize)> {
        let names: &[&str] = match section {
            Some(s) => &[s][..],
            None => &["code", "rodata"],
        };
        let mut out = Vec::new();
        for n in names {
            if let Some(r) = self.section(n) {
                out.push(r);
            }
        }
        out
    }
}

/// Guest memory as a runtime reads it: the bytes at an address, or None where there is no guest memory.
pub type MemoryFn = dyn Fn(u64, usize) -> Option<Vec<u8>>;

/// What the runtime that applies the file has and knows. A reader's caller fills it in.
pub struct Runtime {
    pub platform: String,
    pub game_id: Option<String>,
    pub arch: Option<String>,
    /// Modules by name, in order.
    pub modules: Vec<(String, Module)>,
    /// Regions by name: base and size.
    pub regions: Vec<(String, (u64, u64))>,
    /// Guest memory. Without it, the reader reads module bytes (at their base) and nothing else.
    pub memory: Option<Box<MemoryFn>>,
    pub capabilities: HashSet<String>,
    pub extensions: HashSet<String>,
    pub raw_syntaxes: HashSet<String>,
    /// A build key the runtime names itself, as a recompilation does.
    pub build: Option<String>,
    pub held: HashSet<String>,
    /// Parts of the core this runtime does not have yet: FEATURES.
    pub unsupported: HashSet<String>,
    /// Module name and (offset, length) runs of code the runtime changed.
    pub rewritten: HashMap<String, Vec<(i128, i128)>>,
}

fn set(items: &[&str]) -> HashSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

impl Runtime {
    /// A runtime of a platform with every capability, both extensions and Atmosphère's raw syntax, and nothing else.
    pub fn new(platform: &str) -> Runtime {
        Runtime {
            platform: platform.to_string(),
            game_id: None,
            arch: None,
            modules: Vec::new(),
            regions: Vec::new(),
            memory: None,
            capabilities: set(&CAPABILITIES),
            extensions: set(&crate::KNOWN_EXTENSIONS),
            raw_syntaxes: set(&["atmosphere"]),
            build: None,
            held: HashSet::new(),
            unsupported: HashSet::new(),
            rewritten: HashMap::new(),
        }
    }

    pub fn module(&self, name: &str) -> Option<&Module> {
        self.modules.iter().find(|(n, _)| n == name).map(|(_, m)| m)
    }

    pub fn region(&self, name: &str) -> Option<(u64, u64)> {
        self.regions.iter().find(|(n, _)| n == name).map(|(_, r)| *r)
    }

    pub fn was_rewritten(&self, module: &str, offset: i128, length: i128) -> bool {
        self.rewritten.get(module).is_some_and(|runs| runs.iter().any(|&(o, n)| o < offset + length && offset < o + n))
    }

    pub fn read(&self, address: u64, size: usize) -> Option<Vec<u8>> {
        if let Some(mem) = &self.memory {
            return mem(address, size);
        }
        for (_, m) in &self.modules {
            if let Some(d) = &m.data {
                let end = m.base as u128 + d.len() as u128;
                if m.base <= address && address as u128 + size as u128 <= end {
                    let s = (address - m.base) as usize;
                    return Some(d[s..s + size].to_vec());
                }
            }
        }
        None
    }
}

/// What the player chose: cheats switched on or off against their default, and values ("cheat.value": number).
#[derive(Debug, Clone, Default)]
pub struct Choices {
    pub on: Vec<String>,
    pub off: Vec<String>,
    pub values: Table,
}

impl Choices {
    pub fn new(on: Vec<String>, off: Vec<String>, values: Table) -> Choices {
        Choices { on, off, values }
    }
}

/// One resolved operation of a cheat, as the conformance suite lists it.
#[derive(Debug, Clone, Default)]
pub struct ResolvedOp {
    pub kind: String,
    pub address: Option<u64>,
    pub module: Option<String>,
    pub offset: Option<i128>,
    pub typ: Option<String>,
    pub expect: Option<Vec<u8>>,
    pub bytes: Option<Vec<u8>>,
    pub action: Option<String>,
    pub value: Option<Value>,
    pub op: Option<String>,
    pub label: Option<String>,
    pub syntax: Option<String>,
    pub build: Option<String>,
    pub code: Option<String>,
}

impl ResolvedOp {
    fn of(kind: &str) -> ResolvedOp {
        ResolvedOp { kind: kind.to_string(), ..Default::default() }
    }

    /// The operation as a table of the keys it has.
    pub fn as_table(&self) -> Table {
        let mut t = Table::new();
        t.insert("kind", Value::from(self.kind.as_str()));
        if let Some(a) = self.address {
            t.insert("address", Value::Int(a as i128));
        }
        if let Some(m) = &self.module {
            t.insert("module", Value::from(m.as_str()));
        }
        if let Some(o) = self.offset {
            t.insert("offset", Value::Int(o));
        }
        if let Some(x) = &self.typ {
            t.insert("type", Value::from(x.as_str()));
        }
        if let Some(e) = &self.expect {
            t.insert("expect", Value::Str(hex_bytes(e)));
        }
        if let Some(b) = &self.bytes {
            t.insert("bytes", Value::Str(hex_bytes(b)));
        }
        if let Some(a) = &self.action {
            t.insert("action", Value::from(a.as_str()));
        }
        if let Some(v) = &self.value {
            t.insert("value", v.clone());
        }
        for (k, v) in [
            ("op", &self.op),
            ("label", &self.label),
            ("syntax", &self.syntax),
            ("build", &self.build),
            ("code", &self.code),
        ] {
            if let Some(s) = v {
                t.insert(k, Value::from(s.as_str()));
            }
        }
        t
    }
}

/// A cheat's state, reason, how it runs and its resolved operations.
#[derive(Debug, Clone)]
pub struct CheatResult {
    pub id: String,
    /// off, on, waiting or refused.
    pub state: String,
    pub reason: String,
    /// core, raw, or empty for a refused cheat.
    pub uses: String,
    pub ops: Vec<ResolvedOp>,
    pub path_broken: bool,
    /// The planned operations, for the pass engine.
    pub plans: Vec<Plan>,
    pub raw_entry: Option<Raw>,
}

impl CheatResult {
    pub fn refused(id: &str, reason: impl Into<String>) -> CheatResult {
        CheatResult {
            id: id.to_string(),
            state: "refused".into(),
            reason: reason.into(),
            uses: String::new(),
            ops: Vec::new(),
            path_broken: false,
            plans: Vec::new(),
            raw_entry: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Evaluation {
    pub build: Option<String>,
    pub cheats: Vec<CheatResult>,
}

impl Evaluation {
    pub fn cheat(&self, id: &str) -> Option<&CheatResult> {
        self.cheats.iter().find(|c| c.id == id)
    }
}

type Refused<T> = Result<T, String>;

/// The key of the build that runs, or None (section 5).
pub fn identify(f: &MncfFile, rt: &Runtime) -> Option<String> {
    if let Some(b) = &rt.build {
        return f.build(b).map(|_| b.clone());
    }
    for b in &f.builds {
        let all = b.modules.iter().all(|(name, ident)| {
            rt.module(name).and_then(|m| m.id.as_deref()).is_some_and(|id| f.platform.module_id_matches(ident, id))
        });
        if all {
            return Some(b.key.clone());
        }
    }
    None
}

/// The cache of pattern searches: module name, pattern and section, and the offsets found.
pub type SearchCache = HashMap<(String, Vec<i16>, Option<String>), Vec<usize>>;

/// The build that runs and every cheat's state, reason and resolved operations.
pub fn evaluate(f: &MncfFile, rt: &Runtime, choices: &Choices) -> Evaluation {
    load_state(f, rt, choices, &mut SearchCache::new()).0
}

/// The evaluation, the cheats that are on, and each cheat's own result before relations were looked at.
pub fn load_state(
    f: &MncfFile,
    rt: &Runtime,
    choices: &Choices,
    cache: &mut SearchCache,
) -> (Evaluation, Vec<String>, Vec<CheatResult>) {
    let build = identify(f, rt);
    let own: Vec<CheatResult> =
        f.cheats.iter().map(|c| own_result(f, c, rt, build.as_deref(), choices, cache)).collect();
    let mut results = relations(f, &own);
    let on = switch(f, &mut results, choices, rt);
    (Evaluation { build, cheats: results }, on, own)
}

fn arch_of<'a>(f: &MncfFile, rt: &'a Runtime) -> &'a str {
    rt.arch.as_deref().unwrap_or(f.platform.archs[0])
}

/// A cheat's own result for the choices: refused with a reason, or its planned operations or raw entry.
pub fn own_result(
    f: &MncfFile,
    c: &Cheat,
    rt: &Runtime,
    build: Option<&str>,
    choices: &Choices,
    cache: &mut SearchCache,
) -> CheatResult {
    if let Some(reason) = file_reason(f, rt) {
        return CheatResult::refused(&c.id, reason);
    }
    if let Some(p) = &c.problem {
        return CheatResult::refused(&c.id, p.clone());
    }
    cheat_result(f, c, rt, build, arch_of(f, rt), choices, cache)
}

fn file_reason(f: &MncfFile, rt: &Runtime) -> Option<String> {
    if rt.platform != f.platform.name
        || rt.game_id.as_ref().is_some_and(|g| g.to_lowercase() != f.game_id.to_lowercase())
    {
        return Some("game-mismatch".into());
    }
    if f.signature.result == "invalid" || f.signature.result == "revoked" {
        return Some("signature".into());
    }
    f.required.iter().find(|n| !rt.extensions.contains(*n)).map(|n| format!("extension-missing:{}", n))
}

/// Whether the runtime applies this override by writing a stub over the function's first bytes.
fn by_bytes(op: &Override, rt: &Runtime, arch: &str) -> bool {
    rt.capabilities.contains("code-bytes") && op.expect.is_some() && encode::has_stub(arch)
}

fn needs(c: &Cheat, rt: &Runtime, arch: &str) -> (Vec<&'static str>, Vec<&'static str>) {
    let mut caps = Vec::new();
    let mut exts = Vec::new();
    for op in &c.ops {
        let mut path = !op.at().path.is_empty();
        if let Op::Condition(cond) = op {
            if let CondValue::Place(l, _) = &cond.value {
                path |= !l.path.is_empty();
            }
        }
        if path || matches!(op, Op::Condition(_) | Op::Read(_)) {
            caps.push("guest-read");
        }
        match op {
            Op::Write(_) => caps.push("guest-write"),
            Op::Patch(p) => {
                caps.push("code-bytes");
                if p.encode.is_some() {
                    exts.push("arm64-imm/1");
                }
            }
            Op::Read(_) => caps.push("display"),
            Op::Override(o) if !by_bytes(o, rt, arch) => caps.push("code-hook"),
            _ => {}
        }
    }
    (caps, exts)
}

/// The parts of the core in FEATURES that a cheat uses, in that order.
pub fn uses(c: &Cheat) -> Vec<&'static str> {
    let conditions = c.ops.iter().filter(|op| matches!(op, Op::Condition(_))).count();
    let run = format!("run.{}", c.run);
    let used = |k: &str| -> bool {
        match k {
            "hold" => c.hold.is_some(),
            "toggle" => c.toggle.is_some(),
            "press" => c.press.is_some(),
            "when" => conditions > 0,
            "when.many" => conditions > 1,
            "match.any" => c.match_ == "any" && conditions > 0,
            "trigger.enter" => c.trigger == "enter" && conditions > 0,
            "interval" => c.interval != 1 && conditions > 0,
            "override" => c.ops.iter().any(|op| matches!(op, Op::Override(_))),
            _ => c.run != "on" && k == run,
        }
    };
    FEATURES.iter().copied().filter(|k| used(k)).collect()
}

fn cheat_result(
    f: &MncfFile,
    c: &Cheat,
    rt: &Runtime,
    build: Option<&str>,
    arch: &str,
    choices: &Choices,
    cache: &mut SearchCache,
) -> CheatResult {
    if let Some(part) = uses(c).into_iter().find(|k| rt.unsupported.contains(*k)) {
        return CheatResult::refused(&c.id, format!("runtime:unsupported:{}", part));
    }
    let button_caps: Vec<&str> =
        if c.hold.is_some() || c.toggle.is_some() || c.press.is_some() { vec!["buttons"] } else { vec![] };
    let (mut caps, exts) = needs(c, rt, arch);
    caps.extend(button_caps.iter().copied());
    let missing: Vec<&str> =
        CAPABILITIES.iter().copied().filter(|cap| caps.contains(cap) && !rt.capabilities.contains(*cap)).collect();
    let missing_ext: Vec<&str> = exts.iter().copied().filter(|e| !rt.extensions.contains(*e)).collect();
    let runs_raw = rt.extensions.contains("raw/1") && c.raw.iter().any(|r| rt.raw_syntaxes.contains(&r.syntax));
    let entry =
        c.raw.iter().find(|r| runs_raw && Some(r.build.as_str()) == build && rt.raw_syntaxes.contains(&r.syntax));
    let buttons_missing: Vec<&str> =
        button_caps.iter().copied().filter(|cap| !rt.capabilities.contains(*cap)).collect();
    if c.has_core_ops() {
        if missing.is_empty() && missing_ext.is_empty() {
            return core(f, c, rt, build, arch, choices, cache);
        }
        if let Some(e) = entry {
            if buttons_missing.is_empty() {
                return raw_result(c, e);
            }
        }
        let reason = match missing.first() {
            Some(cap) => format!("capability-missing:{}", cap),
            None => format!("extension-missing:{}", missing_ext[0]),
        };
        return CheatResult::refused(&c.id, reason);
    }
    if !runs_raw {
        return CheatResult::refused(&c.id, "extension-missing:raw/1");
    }
    if let Some(cap) = buttons_missing.first() {
        return CheatResult::refused(&c.id, format!("capability-missing:{}", cap));
    }
    match entry {
        None => CheatResult::refused(&c.id, "build-unknown"),
        Some(e) => raw_result(c, e),
    }
}

fn raw_result(c: &Cheat, r: &Raw) -> CheatResult {
    let op = ResolvedOp {
        syntax: Some(r.syntax.clone()),
        build: Some(r.build.clone()),
        code: Some(r.code.clone()),
        ..ResolvedOp::of("raw")
    };
    CheatResult {
        id: c.id.clone(),
        state: "off".into(),
        reason: String::new(),
        uses: "raw".into(),
        ops: vec![op],
        path_broken: false,
        plans: Vec::new(),
        raw_entry: Some(r.clone()),
    }
}

/// Whether a value the player chose is one the value spec takes: the type, the range and the choices.
pub fn chosen_ok(spec: &ValueSpec, v: &Value) -> Option<Num> {
    let n = v.num()?;
    let ok = if spec.typ == "bool" {
        n.is_bool()
    } else if is_float_type(&spec.typ) {
        !n.is_bool() && !n.is_nan() && fits(&spec.typ, n)
    } else {
        matches!(n, Num::Int(_)) && fits(&spec.typ, n)
    };
    if !ok || spec.min.is_some_and(|m| n.lt(m)) || spec.max.is_some_and(|m| n.gt(m)) || !spec.has_choice(n) {
        return None;
    }
    Some(n)
}

/// The value the player chose, or the default; refuses a chosen value that is not one the player can choose.
pub fn value_of(c: &Cheat, name: &str, choices: &Choices) -> Refused<Num> {
    let spec = c.value(name).expect("a checked value");
    match choices.values.get(&format!("{}.{}", c.id, name)) {
        None => Ok(spec.default),
        Some(v) => chosen_ok(spec, v).ok_or_else(|| "value-out-of-range".to_string()),
    }
}

/// Resolves a cheat's operations for the runtime as it is now: plans them, then follows their pointer paths.
fn core(
    f: &MncfFile,
    c: &Cheat,
    rt: &Runtime,
    build: Option<&str>,
    arch: &str,
    choices: &Choices,
    cache: &mut SearchCache,
) -> CheatResult {
    let mut ops = Vec::new();
    let mut plans = Vec::new();
    let mut waiting = false;
    let reader = |a: u64, n: usize| rt.read(a, n);
    for (i, op) in c.ops.iter().enumerate() {
        let p = match plan(f, c, i, op, rt, build, arch, choices, cache) {
            Ok(p) => p,
            Err(reason) => return CheatResult::refused(&c.id, reason),
        };
        match follow_all(f.platform, &p, &reader) {
            None => {
                waiting = true;
                ops.push(ResolvedOp::of(p.kind));
            }
            Some(places) => {
                if p.path_expect {
                    let data = if p.kind == "patch" { p.data.as_deref() } else { None };
                    if let Err(reason) = check_expect(rt, &places[0], p.expect.as_deref().unwrap_or(&[]), data) {
                        return CheatResult::refused(&c.id, reason);
                    }
                }
                ops.push(p.resolved(&places));
            }
        }
        plans.push(p);
    }
    CheatResult {
        id: c.id.clone(),
        state: "off".into(),
        reason: String::new(),
        uses: "core".into(),
        ops,
        path_broken: waiting,
        plans,
        raw_entry: None,
    }
}

/// A place an operation acts on before its pointer path is followed: the place of its base, the path, and how many
/// bytes the operation reads or writes there.
#[derive(Debug, Clone)]
pub struct Target {
    pub base: Place,
    pub path: Vec<i128>,
    pub size: usize,
}

/// What a planned operation compares with or returns.
#[derive(Debug, Clone)]
pub enum PlanValue {
    None,
    Num(Num),
    Range(Num, Num),
    /// The second target of the plan, of this type.
    Place(String),
}

/// One operation of a cheat, resolved as far as it can be without reading guest memory that changes.
///
/// `targets` holds the operation's place and, for a condition that compares with another place, that place too.
/// `data` is what a patch, a write or an override stub writes; an override that the runtime hooks has none.
#[derive(Debug, Clone)]
pub struct Plan {
    pub kind: &'static str,
    pub index: usize,
    pub targets: Vec<Target>,
    pub data: Option<Vec<u8>>,
    pub expect: Option<Vec<u8>>,
    pub typ: Option<String>,
    pub action: Option<String>,
    pub value: PlanValue,
    pub label: Option<String>,
    /// The operator of a condition.
    pub op: Option<String>,
    /// A patch or override stub behind a pointer path: expect is checked there.
    pub path_expect: bool,
}

impl Plan {
    fn new(kind: &'static str, index: usize, targets: Vec<Target>) -> Plan {
        Plan {
            kind,
            index,
            targets,
            data: None,
            expect: None,
            typ: None,
            action: None,
            value: PlanValue::None,
            label: None,
            op: None,
            path_expect: false,
        }
    }

    pub fn resolved(&self, places: &[Place]) -> ResolvedOp {
        let p = &places[0];
        let mut r = ResolvedOp {
            address: Some(p.address),
            module: p.module.clone(),
            offset: p.offset,
            ..ResolvedOp::of(self.kind)
        };
        match self.kind {
            "patch" => {
                r.expect = self.expect.clone();
                r.bytes = self.data.clone();
            }
            "write" => {
                r.typ = self.typ.clone();
                r.expect = self.expect.clone();
                r.bytes = self.data.clone();
            }
            "override" => {
                r.action = self.action.clone();
                if let PlanValue::Num(n) = self.value {
                    r.value = Some(Value::from(n));
                }
                r.expect = self.expect.clone();
                r.bytes = self.data.clone();
            }
            "read" => {
                r.typ = self.typ.clone();
                r.label = self.label.clone();
            }
            _ => {
                r.typ = self.typ.clone();
                r.op = self.op.clone();
                r.value = match &self.value {
                    PlanValue::None => None,
                    PlanValue::Num(n) => Some(Value::from(*n)),
                    PlanValue::Range(a, b) => Some(Value::Array(vec![Value::from(*a), Value::from(*b)])),
                    PlanValue::Place(t) => {
                        let mut tab = Table::new();
                        tab.insert("address", Value::Int(places[1].address as i128));
                        tab.insert("type", Value::from(t.as_str()));
                        Some(Value::Table(tab))
                    }
                };
            }
        }
        r
    }
}

#[allow(clippy::too_many_arguments)]
fn plan(
    f: &MncfFile,
    c: &Cheat,
    index: usize,
    op: &Op,
    rt: &Runtime,
    build: Option<&str>,
    arch: &str,
    choices: &Choices,
    cache: &mut SearchCache,
) -> Refused<Plan> {
    let little = f.platform.little_endian;
    match op {
        Op::Patch(p) => {
            let target = target(f, &p.at, rt, build, p.expect.len(), cache)?;
            let data = match &p.encode {
                Some(e) => {
                    let v = match &e.value {
                        Amount::Ref(name) => value_of(c, name, choices)?,
                        Amount::Num(n) => *n,
                    };
                    encode::arm64_imm(&e.insn, e.width, e.rd, v).ok_or("value-out-of-range")?
                }
                None => p.bytes.clone().expect("a patch has bytes or encode"),
            };
            if target.path.is_empty() {
                check_rewritten(rt, &target.base, p.expect.len())?;
                check_expect(rt, &target.base, &p.expect, Some(&data))?;
            }
            let path_expect = !target.path.is_empty();
            let mut pl = Plan::new("patch", index, vec![target]);
            pl.data = Some(data);
            pl.expect = Some(p.expect.clone());
            pl.path_expect = path_expect;
            Ok(pl)
        }
        Op::Write(w) => {
            let size = match &w.value {
                WriteValue::Bytes(b) => b.len(),
                _ => type_size(&w.typ).expect("a type"),
            };
            let target = target(f, &w.at, rt, build, size, cache)?;
            let (data, expect) = match &w.value {
                WriteValue::Bytes(b) => (
                    b.clone(),
                    match &w.expect {
                        Some(WriteExpect::Bytes(e)) => Some(e.clone()),
                        _ => None,
                    },
                ),
                other => {
                    let v = match other {
                        WriteValue::Ref(name) => {
                            let v = value_of(c, name, choices)?;
                            let v = match v {
                                Num::Bool(b) => Num::Int(i128::from(b)),
                                n => n,
                            };
                            if !fits(&w.typ, v) {
                                return Err("value-out-of-range".into());
                            }
                            v
                        }
                        WriteValue::Num(n) => *n,
                        WriteValue::Bytes(_) => unreachable!(),
                    };
                    let expect = match &w.expect {
                        Some(WriteExpect::Num(e)) => Some(scalar::encode(&w.typ, *e, little)),
                        _ => None,
                    };
                    (scalar::encode(&w.typ, v, little), expect)
                }
            };
            let mut pl = Plan::new("write", index, vec![target]);
            pl.data = Some(data);
            pl.expect = expect;
            pl.typ = Some(w.typ.clone());
            Ok(pl)
        }
        Op::Override(o) => {
            let v: Option<i128> = match &o.value {
                None => None,
                Some(Amount::Num(n)) => n.int(),
                Some(Amount::Ref(name)) => {
                    let n = value_of(c, name, choices)?;
                    Some(n.int().unwrap_or(n.as_f64() as i128))
                }
            };
            let patches = by_bytes(o, rt, arch);
            let stub = if patches { encode::stub(arch, &o.action, v.unwrap_or(0)) } else { None };
            let size = o.expect.as_ref().map_or(4, Vec::len);
            let target = target(f, &o.function, rt, build, size, cache)?;
            if patches {
                let expect = o.expect.as_ref().expect("checked");
                let stub = stub.as_ref().expect("checked");
                if stub.len() > expect.len() {
                    return Err(if matches!(o.value, Some(Amount::Ref(_))) {
                        "value-out-of-range".into()
                    } else {
                        "invalid:override.expect".into()
                    });
                }
                if target.path.is_empty() {
                    check_rewritten(rt, &target.base, stub.len())?;
                    check_expect(rt, &target.base, expect, None)?;
                }
            }
            let path_expect = patches && !target.path.is_empty();
            let mut pl = Plan::new("override", index, vec![target]);
            pl.data = stub;
            pl.expect = o.expect.clone();
            pl.action = Some(o.action.clone());
            pl.value = match v {
                Some(n) => PlanValue::Num(Num::Int(n)),
                None => PlanValue::None,
            };
            pl.path_expect = path_expect;
            Ok(pl)
        }
        Op::Read(r) => {
            let target = target(f, &r.at, rt, build, type_size(&r.typ).expect("a type"), cache)?;
            let mut pl = Plan::new("read", index, vec![target]);
            pl.typ = Some(r.typ.clone());
            pl.label = r.label.clone();
            Ok(pl)
        }
        Op::Condition(cond) => {
            let mut targets = vec![target(f, &cond.at, rt, build, type_size(&cond.typ).expect("a type"), cache)?];
            let value = match &cond.value {
                CondValue::None => PlanValue::None,
                CondValue::Num(n) => PlanValue::Num(*n),
                CondValue::Range(a, b) => PlanValue::Range(*a, *b),
                CondValue::Ref(name) => PlanValue::Num(value_of(c, name, choices)?),
                CondValue::Place(at, typ) => {
                    targets.push(target(f, at, rt, build, type_size(typ).expect("a type"), cache)?);
                    PlanValue::Place(typ.clone())
                }
            };
            let mut pl = Plan::new("when", index, targets);
            pl.typ = Some(cond.typ.clone());
            pl.op = Some(cond.op.clone());
            pl.value = value;
            Ok(pl)
        }
    }
}

/// A place: its address, and for a place in a module without a path, the module and the offset in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub address: u64,
    pub module: Option<String>,
    pub offset: Option<i128>,
    /// The module whose own bytes the place is in, for expect.
    pub in_module: Option<String>,
}

impl Place {
    fn at(address: u64) -> Place {
        Place { address, module: None, offset: None, in_module: None }
    }
}

/// The place of a location's base (section 6.2), checked, and the pointer path that follows it.
fn target(
    f: &MncfFile,
    loc: &Location,
    rt: &Runtime,
    build: Option<&str>,
    size: usize,
    cache: &mut SearchCache,
) -> Refused<Target> {
    let need = if loc.path.is_empty() { size } else { f.platform.pointer_size } as i128;
    let by_build = |loc: &Location| -> Refused<i128> {
        build.and_then(|b| loc.offset_for(b)).ok_or_else(|| "build-unknown".to_string())
    };
    let place = match loc.kind {
        LocKind::Address => {
            let a = loc.address as u64;
            if rt.read(a, need as usize).is_none() {
                return Err("outside".into());
            }
            Place::at(a)
        }
        LocKind::Module | LocKind::ModuleBuilds | LocKind::Pattern => {
            let name = loc.module.as_deref().expect("a module location");
            let m = rt.module(name).ok_or("module-unknown")?;
            let off = match loc.kind {
                LocKind::Module => loc.offset,
                LocKind::ModuleBuilds => by_build(loc)?,
                _ => search(name, m, loc, cache)? as i128 + loc.offset,
            };
            if off < 0 || m.size.is_some_and(|s| off + need > s as i128) {
                return Err("outside".into());
            }
            Place {
                address: (m.base as i128 + off) as u64,
                module: Some(name.to_string()),
                offset: Some(off),
                in_module: Some(name.to_string()),
            }
        }
        LocKind::Region | LocKind::RegionBuilds => {
            let name = loc.region.as_deref().expect("a region location");
            let (base, rsize) = rt.region(name).ok_or("region-unknown")?;
            let off = if loc.kind == LocKind::Region { loc.offset } else { by_build(loc)? };
            if off + need > rsize as i128 {
                return Err("outside".into());
            }
            Place::at((base as i128 + off) as u64)
        }
    };
    Ok(Target { base: place, path: loc.path.clone(), size })
}

/// The place a target names now: its base, or where its pointer path leads. None where the path does not resolve
/// at the moment: a null pointer, or a pointer or the place outside guest memory.
pub fn follow(plat: &Platform, target: &Target, read: &dyn Fn(u64, usize) -> Option<Vec<u8>>) -> Option<Place> {
    if target.path.is_empty() {
        return Some(target.base.clone());
    }
    let mut address = target.base.address;
    let mask: u64 = if plat.pointer_size >= 8 { u64::MAX } else { (1u64 << (8 * plat.pointer_size)) - 1 };
    for &step in &target.path {
        let raw = read(address, plat.pointer_size)?;
        let pointer = match scalar::decode(if plat.pointer_size == 8 { "u64" } else { "u32" }, &raw, plat.little_endian)
        {
            Num::Int(p) => p,
            _ => unreachable!(),
        };
        if pointer == 0 {
            return None;
        }
        address = ((pointer + step) as u64) & mask;
    }
    read(address, target.size)?;
    Some(Place::at(address))
}

/// The places of every target of a planned operation, or None if one of them does not resolve now.
pub fn follow_all(plat: &Platform, plan: &Plan, read: &dyn Fn(u64, usize) -> Option<Vec<u8>>) -> Option<Vec<Place>> {
    plan.targets.iter().map(|t| follow(plat, t, read)).collect()
}

fn search(name: &str, m: &Module, loc: &Location, cache: &mut SearchCache) -> Refused<usize> {
    let key = (name.to_string(), loc.find.iter().map(|b| b.map_or(-1, i16::from)).collect(), loc.section.clone());
    let found = cache.entry(key).or_insert_with(|| find_all(m, &loc.find, loc.section.as_deref(), Some(2)));
    match found.len() {
        0 => Err("pattern-not-found".into()),
        1 => Ok(found[0]),
        _ => Err("pattern-ambiguous".into()),
    }
}

fn matches_at(data: &[u8], at: usize, items: &[Option<u8>]) -> bool {
    items.iter().enumerate().all(|(i, b)| b.is_none_or(|b| data[at + i] == b))
}

/// Every module offset where the pattern matches, within the searched sections, up to limit matches.
pub fn find_all(m: &Module, items: &[Option<u8>], section: Option<&str>, limit: Option<usize>) -> Vec<usize> {
    let Some(data) = &m.data else { return Vec::new() };
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let n = items.len();
    for (start, end) in m.search_ranges(section) {
        let end = end.min(data.len());
        if n == 0 || start >= end || end - start < n {
            continue;
        }
        let last = end - n;
        let mut at = start;
        while at <= last {
            // Jump to the next place the first byte matches.
            if let Some(first) = items[0] {
                match data[at..=last].iter().position(|&b| b == first) {
                    Some(k) => at += k,
                    None => break,
                }
            }
            if matches_at(data, at, items) && seen.insert(at) {
                found.push(at);
                if limit.is_some_and(|l| found.len() >= l) {
                    return found;
                }
            }
            at += 1;
        }
    }
    found
}

/// Refuses a change over code the runtime rewrote for its own reasons (section 11.3).
fn check_rewritten(rt: &Runtime, place: &Place, length: usize) -> Refused<()> {
    if let (Some(m), Some(off)) = (&place.module, place.offset) {
        if rt.was_rewritten(m, off, length as i128) {
            return Err("runtime:rewritten".into());
        }
    }
    Ok(())
}

fn check_expect(rt: &Runtime, place: &Place, expect: &[u8], data: Option<&[u8]>) -> Refused<()> {
    let module_data = place.in_module.as_deref().and_then(|n| rt.module(n)).and_then(|m| m.data.clone());
    let actual: Vec<u8> = match (module_data, place.offset) {
        (Some(d), Some(off)) => {
            let s = (off as usize).min(d.len());
            let e = (s + expect.len()).min(d.len());
            d[s..e].to_vec()
        }
        _ => rt.read(place.address, expect.len()).ok_or("outside")?,
    };
    if actual != expect && data.is_none_or(|d| actual != d) {
        return Err("expect-mismatch".into());
    }
    Ok(())
}

// ---- relations between cheats (section 7.8)

fn cheat<'a>(f: &'a MncfFile, id: &str) -> &'a Cheat {
    f.cheat(id).expect("a checked cheat id")
}

/// The cheat and every cheat it requires, directly or not, in file order.
fn closure(f: &MncfFile, id: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut todo = vec![id.to_string()];
    while let Some(x) = todo.pop() {
        if seen.insert(x.clone()) {
            todo.extend(cheat(f, &x).requires.iter().cloned());
        }
    }
    f.cheats.iter().filter(|c| seen.contains(&c.id)).map(|c| c.id.clone()).collect()
}

fn result_mut<'a>(results: &'a mut [CheatResult], id: &str) -> &'a mut CheatResult {
    results.iter_mut().find(|r| r.id == id).expect("a result for every cheat")
}

fn result<'a>(results: &'a [CheatResult], id: &str) -> &'a CheatResult {
    results.iter().find(|r| r.id == id).expect("a result for every cheat")
}

/// The results after the relations between cheats (section 7.8), from each cheat's own result.
pub fn relations(f: &MncfFile, own: &[CheatResult]) -> Vec<CheatResult> {
    let mut results = own.to_vec();
    let mut changed = true;
    while changed {
        changed = false;
        for c in &f.cheats {
            if result(&results, &c.id).state == "refused" {
                continue;
            }
            if let Some(req) = c.requires.iter().find(|req| result(&results, req).state == "refused") {
                *result_mut(&mut results, &c.id) = CheatResult::refused(&c.id, format!("requires:{}", req));
                changed = true;
            }
        }
    }
    for c in &f.cheats {
        if result(&results, &c.id).state == "refused" {
            continue;
        }
        if let Some(conflict) = conflict_in(f, &closure(f, &c.id), &c.id) {
            *result_mut(&mut results, &c.id) = CheatResult::refused(&c.id, format!("excludes:{}", conflict));
        }
    }
    results
}

/// A cheat of the group that can never be on together with the rest: what `excludes:<id>` names, or None.
fn conflict_in(f: &MncfFile, group: &[String], own: &str) -> Option<String> {
    let pick = |x: &String, y: &String| if y != own { y.clone() } else { x.clone() };
    for x in group {
        for y in &cheat(f, x).excludes {
            if group.contains(y) {
                return Some(pick(x, y));
            }
        }
    }
    for (i, x) in group.iter().enumerate() {
        let Some(rx) = &cheat(f, x).radio else { continue };
        for y in &group[i + 1..] {
            if cheat(f, y).radio.as_ref() == Some(rx) {
                return Some(pick(x, y));
            }
        }
    }
    None
}

fn conflicts(f: &MncfFile, a: &str, b: &str) -> bool {
    let (ca, cb) = (cheat(f, a), cheat(f, b));
    a != b
        && (ca.excludes.iter().any(|x| x == b)
            || cb.excludes.iter().any(|x| x == a)
            || (ca.radio.is_some() && ca.radio == cb.radio))
}

/// Switches on the cheats that are on when the file is loaded (section 11.2) and gives every cheat its state.
/// Returns the cheats that are on.
fn switch(f: &MncfFile, results: &mut [CheatResult], choices: &Choices, rt: &Runtime) -> Vec<String> {
    let wanted: Vec<&Cheat> = f
        .cheats
        .iter()
        .filter(|c| !c.master && ((c.default && !choices.off.contains(&c.id)) || choices.on.contains(&c.id)))
        .collect();
    let mut on: Vec<String> = Vec::new();
    for c in wanted {
        if result(results, &c.id).state != "refused" {
            on = switch_on(f, &on, &c.id);
        }
    }
    for c in &f.cheats {
        let r = result_mut(results, &c.id);
        if r.state == "refused" {
            continue;
        }
        if !on.contains(&c.id) {
            r.state = "off".into();
        } else if r.path_broken {
            r.state = "waiting".into();
            r.reason = "path-broken".into();
        } else if r.uses == "core" && waits_for_buttons(c, &rt.held, false) {
            r.state = "waiting".into();
        } else {
            r.state = "on".into();
        }
    }
    on
}

/// Whether a cheat that is on waits for buttons: held buttons it needs, or the first press of an action.
pub fn waits_for_buttons(c: &Cheat, held: &HashSet<String>, pressed_once: bool) -> bool {
    if let Some(h) = &c.hold {
        if !h.split('+').all(|b| held.contains(b)) {
            return true;
        }
    }
    c.run == "action" && !pressed_once
}

/// The cheats that are on after x is switched on (section 7.8): x and the cheats it requires are on, and every
/// cheat that conflicts with one of them is off, with the cheats that require it.
pub fn switch_on(f: &MncfFile, on: &[String], x: &str) -> Vec<String> {
    let group = closure(f, x);
    let kept: Vec<String> = on.iter().filter(|y| !group.iter().any(|g| conflicts(f, y, g))).cloned().collect();
    let mut on = drop_unmet(f, kept);
    for g in group {
        if !on.contains(&g) {
            on.push(g);
        }
    }
    drop_masters(f, on)
}

/// The cheats that are on after x is switched off: without x, the cheats that require it, and the master cheats
/// that nothing on needs any more.
pub fn switch_off(f: &MncfFile, on: &[String], x: &str) -> Vec<String> {
    drop_masters(f, drop_unmet(f, on.iter().filter(|y| *y != x).cloned().collect()))
}

fn drop_masters(f: &MncfFile, on: Vec<String>) -> Vec<String> {
    let mut needed = HashSet::new();
    for y in &on {
        if !cheat(f, y).master {
            needed.extend(closure(f, y));
        }
    }
    on.into_iter().filter(|y| needed.contains(y)).collect()
}

fn drop_unmet(f: &MncfFile, mut on: Vec<String>) -> Vec<String> {
    loop {
        let kept: Vec<String> =
            on.iter().filter(|y| cheat(f, y).requires.iter().all(|r| on.contains(r))).cloned().collect();
        if kept == on {
            return on;
        }
        on = kept;
    }
}
