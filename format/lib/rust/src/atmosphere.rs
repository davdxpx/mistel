//! Atmosphère cheat files (the dmnt cheat code of the Switch): reading, decoding, understanding and writing.
//!
//! A file is a list of entries: `[Name]` or `{Name}` (the master entry) followed by opcodes, words of 8 hexadecimal
//! digits. [`derive`] reads an entry's opcodes the way the cheat machine runs them and gives the plain writes they
//! make, with the button mask and the memory condition around them, wherever the code says that plainly.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::schema::{py_split, py_strip};

pub const REGIONS: [&str; 4] = ["main", "heap", "alias", "aslr"];
pub const KEYS: [(&str, u64); 26] = [
    ("A", 0x1),
    ("B", 0x2),
    ("X", 0x4),
    ("Y", 0x8),
    ("LSTICK", 0x10),
    ("RSTICK", 0x20),
    ("L", 0x40),
    ("R", 0x80),
    ("ZL", 0x100),
    ("ZR", 0x200),
    ("PLUS", 0x400),
    ("MINUS", 0x800),
    ("DLEFT", 0x1000),
    ("DUP", 0x2000),
    ("DRIGHT", 0x4000),
    ("DDOWN", 0x8000),
    ("LSTICK_LEFT", 0x10000),
    ("LSTICK_UP", 0x20000),
    ("LSTICK_RIGHT", 0x40000),
    ("LSTICK_DOWN", 0x80000),
    ("RSTICK_LEFT", 0x100000),
    ("RSTICK_UP", 0x200000),
    ("RSTICK_RIGHT", 0x400000),
    ("RSTICK_DOWN", 0x800000),
    ("SL", 0x1000000),
    ("SR", 0x2000000),
];
const CONDITIONS: [(u32, &str); 6] = [(1, ">"), (2, ">="), (3, "<"), (4, "<="), (5, "=="), (6, "!=")];
const WIDTHS: [u32; 4] = [1, 2, 4, 8];

pub fn region_name(code: u32) -> Option<&'static str> {
    REGIONS.get(code as usize).copied()
}

pub fn region_code(name: &str) -> Option<u32> {
    REGIONS.iter().position(|r| *r == name).map(|i| i as u32)
}

fn condition_name(code: u32) -> Option<&'static str> {
    CONDITIONS.iter().find(|(c, _)| *c == code).map(|(_, n)| *n)
}

pub fn condition_code(op: &str) -> Option<u32> {
    CONDITIONS.iter().find(|(_, n)| *n == op).map(|(c, _)| *c)
}

/// A file that is not an Atmosphère cheat file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtmosphereError(pub String);

/// The opcodes do something the core operations of .mncf cannot say plainly, or, back to Atmosphère, a cheat does
/// something Atmosphère cannot say. `why` says what; `code`, back to Atmosphère, is its stable reason (section 15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unclear {
    pub why: String,
    pub code: Option<String>,
}

pub fn unclear<T>(why: impl Into<String>) -> Result<T, Unclear> {
    Err(Unclear { why: why.into(), code: None })
}

pub fn unclear_code<T>(why: impl Into<String>, code: &str) -> Result<T, Unclear> {
    Err(Unclear { why: why.into(), code: Some(code.to_string()) })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub master: bool,
    pub line: usize,
    /// The code lines as written, stripped.
    pub lines: Vec<String>,
    pub words: Vec<u32>,
    /// Lenient reading: lines that mix code words with other text.
    pub broken: Vec<String>,
}

impl Entry {
    pub fn code(&self) -> String {
        if self.lines.is_empty() {
            String::new()
        } else {
            self.lines.join("\n") + "\n"
        }
    }
}

/// Python's `str.splitlines()`: the line ends it knows, a CR and LF counting as one.
pub fn py_splitlines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, ch)) = chars.next() {
        let end = match ch {
            '\r' => {
                if let Some(&(_, '\n')) = chars.peek() {
                    chars.next();
                    i + 2
                } else {
                    i + 1
                }
            }
            '\n' | '\u{b}' | '\u{c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                i + ch.len_utf8()
            }
            _ => continue,
        };
        out.push(&text[start..i]);
        start = end;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

fn is_word(tok: &str) -> bool {
    tok.len() == 8 && tok.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The entries of an Atmosphère cheat file.
///
/// Strictly, as Atmosphère reads a file, any line that is neither a name nor code is an error. With `notes`, a line
/// without any code word goes into it as (line number, text) instead, and a line that mixes code words with other
/// text marks its entry as broken.
pub fn parse(text: &str, mut notes: Option<&mut Vec<(usize, String)>>) -> Result<Vec<Entry>, AtmosphereError> {
    let mut entries: Vec<Entry> = Vec::new();
    let text = text.trim_start_matches('\u{feff}');
    for (k, raw) in py_splitlines(text).into_iter().enumerate() {
        let n = k + 1;
        // a slice of the line, moved past each name: a line of many names stays linear
        let mut line: &str = py_strip(raw);
        while !line.is_empty() {
            let first = line.chars().next().unwrap();
            if first == '[' || first == '{' {
                let close = if first == '[' { ']' } else { '}' };
                let Some(end) = line.find(close) else {
                    return Err(AtmosphereError(format!("line {}: the name has no closing {}", n, close)));
                };
                entries.push(Entry {
                    name: py_strip(&line[1..end]).to_string(),
                    master: first == '{',
                    line: n,
                    lines: Vec::new(),
                    words: Vec::new(),
                    broken: Vec::new(),
                });
                line = py_strip(&line[end + 1..]);
                continue;
            }
            let tokens = py_split(line);
            let bad: Vec<&str> = tokens.iter().copied().filter(|t| !is_word(t)).collect();
            if !bad.is_empty() {
                if let Some(notes) = notes.as_deref_mut() {
                    match entries.last_mut() {
                        Some(cur) if bad.len() != tokens.len() => cur.broken.push(line.to_string()),
                        _ => notes.push((n, line.to_string())),
                    }
                    break;
                }
                return Err(AtmosphereError(format!("line {}: {:?} is not a word of 8 hexadecimal digits", n, bad[0])));
            }
            let Some(cur) = entries.last_mut() else {
                if let Some(notes) = notes.as_deref_mut() {
                    notes.push((n, line.to_string()));
                    break;
                }
                return Err(AtmosphereError(format!("line {}: code before the first name", n)));
            };
            cur.words.extend(tokens.iter().map(|t| u32::from_str_radix(t, 16).expect("checked")));
            cur.lines.push(line.to_string());
            break;
        }
    }
    Ok(entries)
}

// ---- opcodes

/// The fields of one opcode; which ones it has depends on its kind.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fields {
    pub width: u32,
    pub mem: u32,
    pub reg: u32,
    pub offset: u64,
    pub value: u64,
    pub cond: u32,
    pub use_reg: u32,
    pub is_else: bool,
    pub start: bool,
    pub from: u32,
    pub oreg: u32,
    pub inc: u32,
    pub use_oreg: u32,
    pub op: u32,
    pub mask: u64,
    pub repeat: u32,
    pub dst: u32,
    pub src: u32,
    pub src2: u32,
    pub imm: Option<u64>,
    pub kind: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Op {
    /// store, begin-cond, end-cond, loop, load-const, load-mem, store-reg-imm, arith, keys, arith-reg, store-reg,
    /// reg-cond, save, save-mask, static-reg, pause or resume.
    pub kind: &'static str,
    pub words: Vec<u32>,
    pub f: Fields,
}

/// The i-th hexadecimal digit of a word, from the left.
fn nib(w: u32, i: u32) -> u32 {
    (w >> (28 - 4 * i)) & 0xF
}

/// The opcodes in a list of words.
pub fn decode(words: &[u32]) -> Result<Vec<Op>, Unclear> {
    let mut ops = Vec::new();
    let mut i = 0;
    let take = |i: &mut usize, n: usize| -> Result<Vec<u32>, Unclear> {
        if *i + n > words.len() {
            return unclear("the code ends inside an opcode");
        }
        let got = words[*i..*i + n].to_vec();
        *i += n;
        Ok(got)
    };
    let wide = |ws: &[u32], width: u32, at: usize| -> u64 {
        if width == 8 {
            (ws[at] as u64) << 32 | ws[at + 1] as u64
        } else {
            ws[at] as u64
        }
    };
    while i < words.len() {
        let w = words[i];
        let t = nib(w, 0);
        let high = ((w & 0xFF) as u64) << 32;
        let op = match t {
            0x0 | 0x1 => {
                let width = nib(w, 1);
                if !WIDTHS.contains(&width) {
                    return unclear(format!("a {} of width {}", if t == 0 { "store" } else { "condition" }, width));
                }
                let ws = take(&mut i, if width == 8 { 4 } else { 3 })?;
                let f = Fields {
                    width,
                    mem: nib(w, 2),
                    reg: nib(w, 3),
                    cond: nib(w, 3),
                    use_reg: nib(w, 4),
                    offset: high | ws[1] as u64,
                    value: wide(&ws, width, 2),
                    ..Default::default()
                };
                let f = if t == 0 { Fields { cond: 0, use_reg: 0, ..f } } else { Fields { reg: nib(w, 5), ..f } };
                Op { kind: if t == 0 { "store" } else { "begin-cond" }, words: ws, f }
            }
            0x2 => Op {
                kind: "end-cond",
                words: take(&mut i, 1)?,
                f: Fields { is_else: nib(w, 1) == 1, ..Default::default() },
            },
            0x3 => {
                let start = nib(w, 1) == 0;
                let ws = take(&mut i, if start { 2 } else { 1 })?;
                Op { kind: "loop", words: ws, f: Fields { start, reg: nib(w, 3), ..Default::default() } }
            }
            0x4 => {
                let ws = take(&mut i, 3)?;
                let f = Fields { reg: nib(w, 3), value: (ws[1] as u64) << 32 | ws[2] as u64, ..Default::default() };
                Op { kind: "load-const", words: ws, f }
            }
            0x5 => {
                let ws = take(&mut i, 2)?;
                let f = Fields {
                    width: nib(w, 1),
                    mem: nib(w, 2),
                    reg: nib(w, 3),
                    from: nib(w, 4),
                    oreg: nib(w, 5),
                    offset: high | ws[1] as u64,
                    ..Default::default()
                };
                Op { kind: "load-mem", words: ws, f }
            }
            0x6 => {
                let ws = take(&mut i, 3)?;
                let f = Fields {
                    width: nib(w, 1),
                    reg: nib(w, 3),
                    inc: nib(w, 4),
                    use_oreg: nib(w, 5),
                    oreg: nib(w, 6),
                    value: (ws[1] as u64) << 32 | ws[2] as u64,
                    ..Default::default()
                };
                Op { kind: "store-reg-imm", words: ws, f }
            }
            0x7 => {
                let ws = take(&mut i, 2)?;
                let f = Fields {
                    width: nib(w, 1),
                    reg: nib(w, 3),
                    op: nib(w, 4),
                    value: ws[1] as u64,
                    ..Default::default()
                };
                Op { kind: "arith", words: ws, f }
            }
            0x8 => Op {
                kind: "keys",
                words: take(&mut i, 1)?,
                f: Fields { mask: (w & 0x0FFF_FFFF) as u64, ..Default::default() },
            },
            0x9 => {
                let width = nib(w, 1);
                let base = Fields { width, op: nib(w, 2), dst: nib(w, 3), src: nib(w, 4), ..Default::default() };
                if nib(w, 5) == 1 {
                    let ws = take(&mut i, if width == 8 { 3 } else { 2 })?;
                    let imm = wide(&ws, width, 1);
                    Op { kind: "arith-reg", words: ws, f: Fields { imm: Some(imm), ..base } }
                } else {
                    Op { kind: "arith-reg", words: take(&mut i, 1)?, f: Fields { src2: nib(w, 6), ..base } }
                }
            }
            0xA => {
                let kind = nib(w, 5);
                let ws = take(&mut i, if matches!(kind, 2 | 4 | 5) { 2 } else { 1 })?;
                let imm = if ws.len() == 2 { Some(((w & 0xF) as u64) << 32 | ws[1] as u64) } else { None };
                let f = Fields {
                    width: nib(w, 1),
                    src: nib(w, 2),
                    reg: nib(w, 3),
                    inc: nib(w, 4),
                    kind,
                    mem: nib(w, 6),
                    oreg: nib(w, 7),
                    imm,
                    ..Default::default()
                };
                Op { kind: "store-reg", words: ws, f }
            }
            0xC => match nib(w, 1) {
                0 => {
                    let n = match nib(w, 5) {
                        0 => 2,
                        1 => 1,
                        2 => 2,
                        3 => 1,
                        4 => {
                            if nib(w, 2) == 8 {
                                3
                            } else {
                                2
                            }
                        }
                        5 => 1,
                        _ => return unclear("a register condition of an unknown kind"),
                    };
                    Op { kind: "reg-cond", words: take(&mut i, n)?, f: Fields::default() }
                }
                4 => {
                    let ws = take(&mut i, 3)?;
                    let f =
                        Fields { mask: (ws[1] as u64) << 32 | ws[2] as u64, repeat: nib(w, 2), ..Default::default() };
                    Op { kind: "keys", words: ws, f }
                }
                sub @ 1..=3 => {
                    let kind = ["save", "save-mask", "static-reg"][sub as usize - 1];
                    Op { kind, words: take(&mut i, 1)?, f: Fields::default() }
                }
                sub => return unclear(format!("code type C{:X}", sub)),
            },
            0xF => {
                let sub = nib(w, 2);
                if nib(w, 1) != 0xF || sub > 1 {
                    return unclear(format!("code type {:03X}", w >> 20));
                }
                Op { kind: if sub == 0 { "pause" } else { "resume" }, words: take(&mut i, 1)?, f: Fields::default() }
            }
            _ => return unclear(format!("code type {:X}", t)),
        };
        ops.push(op);
    }
    Ok(ops)
}

// ---- what the opcodes do

/// A place the code writes: a region of Appendix A and an offset, maybe followed by a pointer path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    pub region: String,
    pub offset: u64,
    pub path: Option<Vec<u64>>,
}

impl Place {
    pub fn new(region: &str, offset: u64, path: Option<Vec<u64>>) -> Place {
        Place { region: region.to_string(), offset, path }
    }

    pub fn plus(&self, n: i128) -> Place {
        let add = |x: u64| x.wrapping_add(n as u64);
        match &self.path {
            Some(p) if !p.is_empty() => {
                let mut q = p.clone();
                let last = q.len() - 1;
                q[last] = add(q[last]);
                Place::new(&self.region, self.offset, Some(q))
            }
            _ => Place::new(&self.region, add(self.offset), None),
        }
    }

    pub fn read(&self) -> Place {
        let mut p = self.path.clone().unwrap_or_default();
        p.push(0);
        Place::new(&self.region, self.offset, Some(p))
    }

    pub fn has_path(&self) -> bool {
        self.path.as_ref().is_some_and(|p| !p.is_empty())
    }
}

/// A store of width bytes. Its value is the low bytes of what the code gives: a type 6 store carries 64 bits, and
/// dmnt writes as many of them as the width says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Store {
    pub place: Place,
    pub width: u32,
    pub value: u64,
}

impl Store {
    pub fn new(place: Place, width: u32, value: u64) -> Store {
        let value = if width >= 8 { value } else { value & ((1u64 << (8 * width)) - 1) };
        Store { place, width, value }
    }
    pub fn data(&self) -> Vec<u8> {
        self.value.to_le_bytes()[..self.width as usize].to_vec()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condition {
    pub place: Place,
    pub width: u32,
    pub op: &'static str,
    pub value: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Derived {
    pub stores: Vec<Store>,
    pub keys: u64,
    pub condition: Option<Condition>,
    /// The stores of an else branch of the button block: what is put back on release.
    pub released: Option<Vec<Store>>,
    /// Registers read before the entry wrote them.
    pub reads: HashSet<u32>,
    /// Registers the entry writes.
    pub writes: HashSet<u32>,
}

/// What the entry does, as plain stores, or Unclear.
pub fn derive(entry: &Entry) -> Result<Derived, Unclear> {
    let ops = decode(&entry.words)?;
    let mut out = Derived::default();
    let mut body: &[Op] = &ops;
    if body.first().is_some_and(|o| o.kind == "keys") {
        if body[0].f.repeat != 0 {
            return unclear("a button block that repeats");
        }
        out.keys = body[0].f.mask;
        body = &body[1..];
        if body.last().is_none_or(|o| o.kind != "end-cond") {
            return unclear("a button block that does not end");
        }
        body = &body[..body.len() - 1];
        let elses: Vec<usize> = (0..body.len())
            .filter(|&i| body[i].kind == "end-cond" && body[i].f.is_else && depth(&body[..i]) == 0)
            .collect();
        if let Some(&i) = elses.first() {
            out.released = Some(plain(&body[i + 1..], &mut out)?);
            body = &body[..i];
        }
    }
    if body.first().is_some_and(|o| o.kind == "begin-cond") {
        let c = &body[0].f;
        let (Some(region), Some(op)) = (region_name(c.mem), condition_name(c.cond)) else {
            return unclear("a memory condition through a register");
        };
        if c.use_reg != 0 {
            return unclear("a memory condition through a register");
        }
        if body.last().is_none_or(|o| o.kind != "end-cond" || o.f.is_else) {
            return unclear("a memory condition that does not end plainly");
        }
        out.condition =
            Some(Condition { place: Place::new(region, c.offset, None), width: c.width, op, value: c.value });
        body = &body[1..body.len() - 1];
    }
    out.stores = plain(body, &mut out)?;
    if let Some(released) = &out.released {
        if out.condition.is_some() {
            return unclear("a button block with an else branch and a condition");
        }
        let held: HashSet<Place> =
            out.stores.iter().flat_map(|s| (0..s.width).map(move |i| s.place.plus(i as i128))).collect();
        if released.iter().any(|s| (0..s.width).any(|i| !held.contains(&s.place.plus(i as i128)))) {
            return unclear("an else branch that writes places the button block does not");
        }
    }
    Ok(out)
}

fn depth(ops: &[Op]) -> i64 {
    let mut d = 0;
    for op in ops {
        match op.kind {
            "begin-cond" | "keys" | "reg-cond" => d += 1,
            "end-cond" if !op.f.is_else => d -= 1,
            _ => {}
        }
    }
    d
}

#[derive(Debug, Clone)]
enum Reg {
    Const(u64),
    Place(Place),
}

fn add(v: &Reg, n: i128) -> Reg {
    match v {
        Reg::Const(c) => Reg::Const(c.wrapping_add(n as u64)),
        Reg::Place(p) => Reg::Place(p.plus(n)),
    }
}

fn constant(v: &Reg) -> Result<u64, Unclear> {
    match v {
        Reg::Const(c) => Ok(*c),
        Reg::Place(_) => unclear("an offset register that holds an address"),
    }
}

/// The stores of a sequence of opcodes without blocks, following the registers.
fn plain(ops: &[Op], out: &mut Derived) -> Result<Vec<Store>, Unclear> {
    let mut regs: HashMap<u32, Reg> = HashMap::new();
    let get = |r: u32, regs: &HashMap<u32, Reg>, out: &mut Derived| -> Reg {
        match regs.get(&r) {
            Some(v) => v.clone(),
            None => {
                if !out.writes.contains(&r) {
                    out.reads.insert(r);
                }
                Reg::Const(0)
            }
        }
    };
    let put = |r: u32, v: Reg, regs: &mut HashMap<u32, Reg>, out: &mut Derived| {
        regs.insert(r, v);
        out.writes.insert(r);
    };
    let mut stores = Vec::new();
    for op in ops {
        let f = &op.f;
        match op.kind {
            "store" => {
                let base = get(f.reg, &regs, out);
                let (Reg::Const(b), Some(region)) = (&base, region_name(f.mem)) else {
                    return unclear("a store whose offset register holds an address");
                };
                stores.push(Store::new(Place::new(region, f.offset.wrapping_add(*b), None), f.width, f.value));
            }
            "load-const" => put(f.reg, Reg::Const(f.value), &mut regs, out),
            "load-mem" => {
                if f.width != 8 {
                    return unclear("a load of a value that is not a pointer");
                }
                match f.from {
                    0 => {
                        let Some(region) = region_name(f.mem) else { return unclear("a load from an unknown region") };
                        put(f.reg, Reg::Place(Place::new(region, f.offset, None).read()), &mut regs, out);
                    }
                    1 => {
                        let Reg::Place(src) = get(f.reg, &regs, out) else {
                            return unclear("a load from an address the code computed");
                        };
                        put(f.reg, Reg::Place(src.plus(f.offset as i128).read()), &mut regs, out);
                    }
                    _ => return unclear("a load through an offset register"),
                }
            }
            "arith" => {
                if f.op > 1 {
                    return unclear("arithmetic other than adding or subtracting");
                }
                let n = if f.op == 0 { f.value as i128 } else { -(f.value as i128) };
                let v = add(&get(f.reg, &regs, out), n);
                put(f.reg, v, &mut regs, out);
            }
            "arith-reg" => {
                let src = get(f.src, &regs, out);
                let other = match f.imm {
                    Some(imm) => Reg::Const(imm),
                    None => get(f.src2, &regs, out),
                };
                let v = match (f.op, &src, &other) {
                    (9, _, _) => src.clone(),
                    (0, _, Reg::Const(o)) => add(&src, *o as i128),
                    (1, _, Reg::Const(o)) => add(&src, -(*o as i128)),
                    (0, Reg::Const(s), _) => add(&other, *s as i128),
                    _ => return unclear("arithmetic on registers that the core operations cannot say"),
                };
                put(f.dst, v, &mut regs, out);
            }
            "store-reg-imm" => {
                let mut target = get(f.reg, &regs, out);
                if f.use_oreg != 0 {
                    let o = constant(&get(f.oreg, &regs, out))?;
                    target = add(&target, o as i128);
                }
                let Reg::Place(p) = target else { return unclear("a store to an address the code computed") };
                if !WIDTHS.contains(&f.width) {
                    return unclear(format!("a store of width {}", f.width));
                }
                stores.push(Store::new(p, f.width, f.value));
                if f.inc != 0 {
                    let v = add(&get(f.reg, &regs, out), f.width as i128);
                    put(f.reg, v, &mut regs, out);
                }
            }
            "store-reg" => {
                let Reg::Const(value) = get(f.src, &regs, out) else {
                    return unclear("a store of a value the code computed");
                };
                let target = match f.kind {
                    0 => get(f.reg, &regs, out),
                    1 => {
                        let base = get(f.reg, &regs, out);
                        let o = constant(&get(f.oreg, &regs, out))?;
                        add(&base, o as i128)
                    }
                    2 => add(&get(f.reg, &regs, out), f.imm.unwrap_or(0) as i128),
                    3..=5 if region_name(f.mem).is_some() => {
                        let o = if f.kind == 3 || f.kind == 5 { constant(&get(f.oreg, &regs, out))? } else { 0 };
                        let off = o.wrapping_add(f.imm.unwrap_or(0));
                        Reg::Place(Place::new(region_name(f.mem).unwrap(), off, None))
                    }
                    _ => return unclear("a register store of an unknown kind"),
                };
                let Reg::Place(p) = target else { return unclear("a store to an address the code computed") };
                if !WIDTHS.contains(&f.width) {
                    return unclear(format!("a store of width {}", f.width));
                }
                stores.push(Store::new(p, f.width, value));
                if f.inc != 0 {
                    let v = add(&get(f.reg, &regs, out), f.width as i128);
                    put(f.reg, v, &mut regs, out);
                }
            }
            kind => {
                let why = match kind {
                    "begin-cond" => "a memory condition inside the code",
                    "end-cond" => "a block inside the code",
                    "keys" => "a button block inside the code",
                    "loop" => "a loop",
                    "reg-cond" => "a register condition",
                    "save" | "save-mask" => "saved registers",
                    "static-reg" => "static registers",
                    "pause" | "resume" => "pausing the game",
                    other => other,
                };
                return unclear(why);
            }
        }
    }
    Ok(stores)
}

pub fn keys_to_buttons(mask: u64) -> Option<String> {
    let names: Vec<&str> = KEYS.iter().filter(|(_, bit)| mask & bit != 0).map(|(n, _)| *n).collect();
    let sum: u64 = KEYS.iter().filter(|(_, bit)| mask & bit != 0).map(|(_, b)| b).sum();
    if names.is_empty() || sum != mask {
        return None;
    }
    Some(names.join("+"))
}

pub fn buttons_to_keys(text: &str) -> Result<u64, Unclear> {
    let mut sum = 0;
    for name in text.split('+') {
        match KEYS.iter().find(|(n, _)| *n == name) {
            Some((_, bit)) => sum += bit,
            None => return unclear(format!("the buttons {} have no Atmosphère key mask", text)),
        }
    }
    Ok(sum)
}

/// Whether an entry has no code, or only ends of blocks: a heading such as `[--- Items ---]`.
pub fn is_noop(entry: &Entry) -> bool {
    decode(&entry.words).is_ok_and(|ops| ops.iter().all(|op| op.kind == "end-cond"))
}

// ---- writing

/// The opcodes that write value at place: a type 0 store, or for a pointer path the loads and a type 6 store.
pub fn store_words(place: &Place, width: u32, value: u64) -> Result<Vec<u32>, Unclear> {
    if place.offset >> 40 != 0 {
        return unclear("an offset beyond the 40 bits of a store");
    }
    let region = region_code(&place.region).expect("a region of Appendix A");
    let hi = ((place.offset >> 32) & 0xFF) as u32;
    let lo = (place.offset & 0xFFFF_FFFF) as u32;
    let path = match &place.path {
        Some(p) if !p.is_empty() => p,
        _ => {
            let mut words = vec![width << 24 | region << 20 | hi, lo];
            if width == 8 {
                words.extend([(value >> 32) as u32, value as u32]);
            } else {
                words.push(value as u32);
            }
            return Ok(words);
        }
    };
    let reg = 0xF;
    let mut words = vec![0x5800_0000 | region << 20 | reg << 16 | hi, lo];
    for step in &path[..path.len() - 1] {
        words.extend(add_words(reg, *step, true));
    }
    let last = path[path.len() - 1];
    if last != 0 {
        words.extend(add_words(reg, last, false));
    }
    words.extend([0x6000_0000 | width << 24 | reg << 16, (value >> 32) as u32, value as u32]);
    Ok(words)
}

/// The opcodes that add a path step to the register, and with then_load read the pointer there.
fn add_words(reg: u32, step: u64, then_load: bool) -> Vec<u32> {
    let signed = step as i64 as i128;
    if then_load && (0..1i128 << 40).contains(&signed) {
        return vec![0x5800_1000 | reg << 16 | ((signed >> 32) & 0xFF) as u32, signed as u32];
    }
    let mut words = Vec::new();
    if signed != 0 && signed.abs() < 1 << 32 {
        let op = u32::from(signed < 0);
        words.extend([0x7800_0000 | reg << 16 | op << 12, signed.unsigned_abs() as u32]);
    } else if signed != 0 {
        words.extend([0x9800_0100 | reg << 16 | reg << 12, (step >> 32) as u32, step as u32]);
    }
    if then_load {
        words.extend([0x5800_1000 | reg << 16, 0]);
    }
    words
}

pub fn condition_words(place: &Place, width: u32, op: &str, value: u64) -> Result<Vec<u32>, Unclear> {
    if place.offset >> 40 != 0 {
        return unclear("an offset beyond the 40 bits of a condition");
    }
    let region = region_code(&place.region).expect("a region of Appendix A");
    let first = 0x1000_0000
        | width << 24
        | region << 20
        | condition_code(op).expect("a condition of Atmosphère") << 16
        | ((place.offset >> 32) & 0xFF) as u32;
    let mut words = vec![first, place.offset as u32];
    if width == 8 {
        words.extend([(value >> 32) as u32, value as u32]);
    } else {
        words.push(value as u32);
    }
    Ok(words)
}

/// Code lines: one opcode per line, as cheat files write them.
pub fn format_words(words: &[u32]) -> Result<Vec<String>, Unclear> {
    Ok(decode(words)?
        .iter()
        .map(|op| op.words.iter().map(|w| format!("{:08X}", w)).collect::<Vec<_>>().join(" "))
        .collect())
}

/// The text of an Atmosphère cheat file: (name, master, code lines) for each entry.
pub fn write_file(entries: &[(String, bool, Vec<String>)]) -> String {
    let mut out: Vec<String> = Vec::new();
    for (name, master, lines) in entries {
        out.push(if *master { format!("{{{}}}", name) } else { format!("[{}]", name) });
        out.extend(lines.iter().cloned());
        out.push(String::new());
    }
    out.join("\n")
}

/// The registers an entry may write, for an entry that derive cannot read: all of them when its opcodes are not
/// even known.
pub fn registers_written(entry: &Entry) -> HashSet<u32> {
    let Ok(ops) = decode(&entry.words) else { return (0..16).collect() };
    let mut regs = HashSet::new();
    for op in &ops {
        let f = &op.f;
        match op.kind {
            "load-const" | "load-mem" | "arith" => {
                regs.insert(f.reg);
            }
            "loop" if f.start => {
                regs.insert(f.reg);
            }
            "arith-reg" => {
                regs.insert(f.dst);
            }
            "store-reg-imm" | "store-reg" if f.inc != 0 => {
                regs.insert(f.reg);
            }
            "save" | "save-mask" | "static-reg" => return (0..16).collect(),
            _ => {}
        }
    }
    regs
}

/// The offsets of every plain store into the main module in an entry, whatever blocks are around them.
pub fn main_offsets(entry: &Entry) -> BTreeSet<u64> {
    match decode(&entry.words) {
        Ok(ops) => ops.iter().filter(|op| op.kind == "store" && op.f.mem == 0).map(|op| op.f.offset).collect(),
        Err(_) => BTreeSet::new(),
    }
}
