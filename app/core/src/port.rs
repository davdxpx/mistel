//! `mistel port`: a file's cheats for a new build of the game, from the old build's code.
//!
//! Step one, the places in the main module's code and read-only data. For each such place that a cheat names by an
//! offset for the old build, the original bytes around it in the old build's main, with the bytes that move between
//! builds left open (branch and page offsets), are searched in the new build's main. Where they are found exactly
//! once, that is the place in the new build, and the cheat gets its offset there, checked against `expect`. A place
//! found by a pattern needs nothing; the tool checks that the pattern still finds one place.
//!
//! Step two, the places in main's data, such as the pointer a pointer path starts at. Such a place has no code of its
//! own: it is found by the code that uses it, an ADRP and the ADD, load or store that give its address, or the start
//! of the object it lies in and the field there. That code is searched like a place in code, and the address the same
//! code gives in the new build is the place there. A pointer path after the place is kept as it was.
//!
//! Places in regions or at addresses, places in other modules, and raw code stay as they are and are named in the
//! report. Only the code modules of the player's own dump are read: the old and the new build's main.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use mncf::arm64::{self, word};
use mncf::module::CodeModule;
use mncf::pattern::make_pattern;
use mncf::scalar::{integer, parse_bytes, parse_pattern};
use mncf::{find_all, Choices, MncfFile, Module, Table, Value};
use serde::Serialize;

use crate::check::runtime;
use crate::error::{Error, Result};
use crate::{Cancel, Progress};

/// The operations of a cheat that have a place, and the key of the place, in the order a port reports their places.
pub const OPS: [(&str, &str); 5] =
    [("patch", "at"), ("write", "at"), ("override", "function"), ("read", "at"), ("when", "at")];

/// What became of one place of a cheat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    /// patch, write, override, read, when (or cheat for a cheat that breaks the spec).
    pub op: String,
    /// pattern, same, moved, has, region-fixed, not-found, ambiguous, changed, no-pattern, data-unused,
    /// data-not-found, data-ambiguous, outside, region, address, module, no-offset, pattern-not-found,
    /// pattern-ambiguous, invalid.
    pub outcome: String,
    pub old: Option<i128>,
    pub new: Option<i128>,
    /// A pointer path follows the place: kept as it was, the tool does not check it.
    pub path: bool,
    /// A place in data found by the start of its object: as far into it as before.
    pub inside: bool,
    /// How the place was found in the new main, where it was.
    pub how: How,
}

/// How a place was found in the new main.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct How {
    /// pattern (its own pattern, found once), file (the file has its offset for the new build), same (the same bytes at
    /// the same offset), code (its own code and the code around it, found once), near (code near it, found once, with
    /// the same bytes up to the place), around (the code around it with its own bytes left open), uses (the code that
    /// uses a place in data), object (the code that uses the start of the object a place in data lies in). Empty where
    /// it was not found.
    pub by: String,
    /// Instructions next to the place, before and after it together, that are alike in both mains.
    pub alike: Option<i128>,
    /// The whole function around the place is alike in both mains.
    pub function: bool,
    /// (old offset, new offset, length) of the code that found the place: the code near it, or the code that uses a
    /// place in data, from its ADRP to the instruction that gives the address.
    pub via: Option<(i128, i128, i128)>,
    /// Of the code that uses a place in data: how many gave the new place, of how many tried.
    pub agree: Option<(usize, usize)>,
    /// How far into its object a place in data lies, for one found by the start of the object.
    pub into: Option<i128>,
}

impl How {
    fn by(by: &str) -> How {
        How { by: by.into(), ..How::default() }
    }
}

impl Place {
    fn new(op: &str, outcome: &str) -> Place {
        Place {
            op: op.into(),
            outcome: outcome.into(),
            old: None,
            new: None,
            path: false,
            inside: false,
            how: How::default(),
        }
    }
    fn at(op: &str, outcome: &str, old: Option<i128>, new: Option<i128>) -> Place {
        Place { old, new, ..Place::new(op, outcome) }
    }
}

/// What became of one cheat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheatPort {
    pub id: String,
    pub name: String,
    pub places: Vec<Place>,
    /// It has raw code for the old build and none for the new one (kept for the old build).
    pub raw: bool,
    /// fits (nothing to change), ported (new offsets), raw, or the first problem of its places.
    pub outcome: String,
    /// Whether a runtime of the new build runs it from the new file (relations and values counted).
    pub fit: bool,
    /// The reason code a runtime of the new build gives where it leaves the cheat off, else empty.
    pub reason: String,
}

impl CheatPort {
    fn find_outcome(&self) -> String {
        let good = ["pattern", "same", "moved", "has", "region-fixed"];
        if let Some(bad) = self.places.iter().find(|p| !good.contains(&p.outcome.as_str())) {
            return bad.outcome.clone();
        }
        if self.raw && self.places.is_empty() {
            return "raw".into();
        }
        if self.places.iter().any(|p| p.outcome == "moved") { "ported" } else { "fits" }.into()
    }
}

/// What a port made.
#[derive(Debug, Clone, Serialize)]
pub struct Port {
    /// The new file.
    pub text: String,
    pub old_key: String,
    pub new_key: String,
    /// One for each cheat, in file order.
    pub cheats: Vec<CheatPort>,
    /// Cheats the reader finds fit for the new build with the new main.
    pub fit: usize,
    pub total: usize,
}

impl Port {
    pub fn count(&self, outcome: &str) -> usize {
        self.cheats.iter().filter(|c| c.outcome == outcome).count()
    }
}

/// What an outcome means, in words a person reads.
pub fn words(outcome: &str) -> &str {
    match outcome {
        "fits" => "fits as it is",
        "ported" => "ported",
        "not-found" => "the code around its place is not in the new build",
        "ambiguous" => "the code around its place is in the new build more than once",
        "changed" => "its place is found, but the code there is not what it expects",
        "no-pattern" => "the code around its place is not unique even in the old build",
        "data-unused" => {
            "no code in the old build uses its place in data, or the start of an object it lies in (a place in a \
             memory pool, for example)"
        }
        "data-not-found" => "the code that uses its place in data is not in the new build",
        "data-ambiguous" => "the code that uses its place in data gives other places in the new build",
        "outside" => "its place is outside the old main",
        "region" => "a place in a region with an offset for each build: not ported",
        "address" => "a fixed address: not ported",
        "module" => "a place in a module other than main: not ported",
        "no-offset" => "no offset for the old build",
        "pattern-not-found" => "its pattern is not in the new build",
        "pattern-ambiguous" => "its pattern is in the new build more than once",
        "invalid" => "the cheat breaks a rule of the spec",
        "raw" => "only raw code, for the old build: not ported yet (step 3)",
        other => other,
    }
}

/// The file's build whose main module is this build ID, or None.
pub fn build_key(f: &MncfFile, build_id: &str) -> Option<String> {
    f.builds
        .iter()
        .find(|b| b.module("main").is_some_and(|m| f.platform.module_id_matches(m, build_id)))
        .map(|b| b.key.clone())
}

// ---- searching a module

fn section_of(m: &CodeModule, offset: i128) -> Option<&str> {
    usize::try_from(offset).ok().and_then(|o| m.section_of(o))
}

fn in_code(m: &CodeModule, offset: i128) -> bool {
    matches!(section_of(m, offset), Some("code" | "rodata"))
}

/// The bytes [lo, hi) of the image, as far as it has them.
fn slice(image: &[u8], lo: i128, hi: i128) -> &[u8] {
    let len = image.len() as i128;
    let (a, b) = (lo.clamp(0, len), hi.clamp(0, len));
    if a >= b {
        &[]
    } else {
        &image[a as usize..b as usize]
    }
}

fn whole(m: &CodeModule) -> Module {
    Module::new(None, 0, Some(m.image.clone()), Some(m.image.len()), Some(m.sections.clone()))
}

/// Where the pattern is, up to limit places, as find_all gives them: found by the pattern's longest run of fixed bytes
/// and then checked whole, which is much faster on a main of 50 MB.
pub fn find(m: &CodeModule, items: &[Option<u8>], section: Option<&str>, limit: usize) -> Vec<usize> {
    let (mut a0, mut a1, mut i) = (0, 0, 0);
    while i < items.len() {
        if items[i].is_none() {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < items.len() && items[j].is_some() {
            j += 1;
        }
        if j - i > a1 - a0 {
            (a0, a1) = (i, j);
        }
        i = j;
    }
    let w = whole(m);
    if a1 - a0 < 4 {
        return find_all(&w, items, section, Some(limit));
    }
    let image = &m.image[..];
    let run: Vec<u8> = items[a0..a1].iter().map(|b| b.unwrap_or(0)).collect();
    let n = items.len();
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for (start, end) in w.search_ranges(section) {
        let end = end.min(image.len());
        if start >= end || end - start < n {
            continue;
        }
        let mut pos = start + a0;
        let last = end - n + a0; // the latest place the run may start
        while pos <= last {
            let Some(k) = image[pos..=last].iter().position(|&b| b == run[0]) else { break };
            let at = pos + k;
            if image[at..at + run.len()] == run[..] {
                let h = at - a0;
                if items.iter().enumerate().all(|(x, b)| b.is_none_or(|b| image[h + x] == b)) && seen.insert(h) {
                    found.push(h);
                    if found.len() >= limit {
                        return found;
                    }
                }
            }
            pos = at + 1;
        }
    }
    found
}

const RET: [u8; 4] = [0xc0, 0x03, 0x5f, 0xd6];

/// How often needle is in hay, without overlaps.
fn count(hay: &[u8], needle: &[u8]) -> usize {
    let (mut n, mut i) = (0, 0);
    while i + needle.len() <= hay.len() {
        if hay[i..i + needle.len()] == *needle {
            n += 1;
            i += needle.len();
        } else {
            i += 1;
        }
    }
    n
}

/// Whether the module's code is 32-bit ARM rather than AArch64: more of ARM's function returns (bx lr, pop with pc)
/// than of AArch64's ret in it.
fn arm32(m: &CodeModule) -> bool {
    let code_end = m.section("code").map_or(m.image.len(), |(_, e)| e);
    let end = m.image.len().min(m.text_size.filter(|&t| t != 0).unwrap_or(code_end));
    let code = &m.image[..end];
    let a64 = count(code, &RET);
    let mut pops = 0;
    let mut i = 0;
    while i + 3 <= code.len() {
        if code[i] >= 0x80 && code[i + 1] == 0xbd && code[i + 2] == 0xe8 {
            pops += 1;
            i += 3;
        } else {
            i += 1;
        }
    }
    count(code, &[0x1e, 0xff, 0x2f, 0xe1]) + pops > a64
}

/// The top bytes of B and BL in [lo, hi): their low bits are the top of the branch offset, which flips when the target
/// moves to the other side of the branch.
fn branch_signs(image: &[u8], lo: usize, hi: usize) -> HashSet<usize> {
    let mut out = HashSet::new();
    let mut off = lo & !3;
    while off < hi {
        if off + 4 <= image.len() && lo <= off + 3 && off + 3 < hi && image[off + 3] & 0x7C == 0x14 {
            out.insert(off + 3);
        }
        off += 4;
    }
    out
}

/// The bytes [lo, hi) with the ones that move between builds left open.
fn masked(image: &[u8], lo: usize, hi: usize) -> Vec<Option<u8>> {
    let mut moving = arm64::moving_bytes(image, lo, hi);
    moving.extend(branch_signs(image, lo, hi));
    (lo..hi).map(|i| if moving.contains(&i) { None } else { image.get(i).copied() }).collect()
}

/// Whether the old word at o and the new one at n are the same instruction where only what moves between builds
/// differs: an ADRP or ADR the same kind into the same register, a B or BL the same kind, and otherwise the bytes that
/// do not move the same.
fn alike(old: &[u8], new: &[u8], o: usize, n: usize) -> bool {
    let (a, b) = (slice(old, o as i128, o as i128 + 4), slice(new, n as i128, n as i128 + 4));
    if a.len() < 4 || b.len() < 4 {
        return false;
    }
    if a == b {
        return true;
    }
    let (wa, wb) = (word(old, o), word(new, n));
    if wa & 0x1F00_0000 == 0x1000_0000 {
        return wa & 0x9F00_001F == wb & 0x9F00_001F;
    }
    if wa & 0x7C00_0000 == 0x1400_0000 {
        return wa & 0xFC00_0000 == wb & 0xFC00_0000;
    }
    let (x, y) = (masked(old, o, o + 4), masked(new, n, n + 4));
    x.iter().zip(&y).all(|(i, j)| i.is_none() || j.is_none() || i == j)
}

const SURE: i128 = 7; // instructions the same next to a place (before and after it together) for a find to count
const NEAR: i128 = 1024; // how far from a place the code that finds it may be, in bytes
const ANCHOR: i128 = 32; // the length of that code
const REACH: usize = 16; // instructions after an ADRP in which the code adds the low bits of the address to its page
const FIELDS: usize = 16; // instructions after that in which it uses the fields of an object there
const FIELD: i128 = 0x8000; // how far a field may lie after the start of its object (an LDR of 8 bytes reaches 32 KB)
const OBJECT: i128 = 0x1000; // how far a place in data may lie after the start of the object it is found by
const REFERENCES: usize = 12; // code that uses a place in data, at most, looked for in the new main
const AGREE: usize = 3; // places of that code in the new main that give the same new place, for the search to end early

/// What a search gave: found (or object) and the new offset, else the problem; and how it was found.
#[derive(Debug, Clone)]
struct Found {
    outcome: &'static str,
    at: Option<i128>,
    how: How,
}

impl Found {
    fn none(outcome: &'static str) -> Found {
        Found { outcome, at: None, how: How::default() }
    }
    fn at(at: i128, how: How) -> Found {
        Found { outcome: "found", at: Some(at), how }
    }
}

/// The How of a place found by its own code: the instructions alike next to it, or the whole function.
fn by_code(by: &str, (alike, function): (i128, bool)) -> How {
    How { alike: Some(alike), function, ..How::by(by) }
}

/// (offset of the ADRP, of the instruction that adds the low bits, of the load or store of a field or None).
type Ref = (usize, usize, Option<usize>);
type Pages = HashMap<i128, Vec<(usize, u32)>>;

/// A port from one main to another, with what it found so far.
struct Ctx<'a> {
    old: &'a CodeModule,
    new: &'a CodeModule,
    adrps: RefCell<Option<Pages>>,
    data: RefCell<HashMap<i128, Found>>,
}

impl Ctx<'_> {
    fn same_word(&self, o: i128, n: i128) -> bool {
        o >= 0 && n >= 0 && alike(&self.old.image, &self.new.image, o as usize, n as usize)
    }

    /// Whether the code next to a place found at n is the same as next to it in the old main: SURE instructions or
    /// more before and after it together, or the whole function, from the return before it to the one after it. A
    /// short pattern can be unique in the old main and found once in the new one at code that only looks alike.
    /// Where it is: (the instructions alike, whether that is the whole function).
    fn confirmed(&self, offset: i128, n: i128, length: i128) -> Option<(i128, bool)> {
        let mut counts = Vec::new();
        for (step, o0, n0) in [(-4, offset - 4, n - 4), (4, offset + length, n + length)] {
            let (mut k, mut end) = (0, false);
            while k <= SURE && self.same_word(o0 + step * k, n0 + step * k) {
                k += 1;
                let at = o0 + step * (k - 1);
                if slice(&self.old.image, at, at + 4) == RET {
                    end = true;
                    break;
                }
            }
            counts.push((k, end));
        }
        let ((before, start), (after, stop)) = (counts[0], counts[1]);
        (before + after >= SURE || (start && stop)).then_some((before + after, start && stop))
    }

    /// Whether the old main's bytes [o_lo, o_hi) are the new main's from n_lo on, bytes that move left open.
    fn same(&self, o_lo: i128, o_hi: i128, n_lo: i128) -> bool {
        let n_hi = n_lo + o_hi - o_lo;
        if o_lo >= o_hi {
            return true;
        }
        if n_lo < 0 || n_hi > self.new.image.len() as i128 || o_lo < 0 {
            return false;
        }
        let (old, new) = (&self.old.image[..], &self.new.image[..]);
        if o_lo % 4 == 0 && n_lo % 4 == 0 && (o_hi - o_lo) % 4 == 0 {
            return (0..o_hi - o_lo).step_by(4).all(|i| alike(old, new, (o_lo + i) as usize, (n_lo + i) as usize));
        }
        let (a, b) = (masked(old, o_lo as usize, o_hi as usize), masked(new, n_lo as usize, n_hi as usize));
        a.iter().zip(&b).all(|(x, y)| x.is_none() || y.is_none() || x == y)
    }

    /// The offset in the new main of the place at `offset` in the old one.
    fn search(&self, offset: i128, length: i128) -> Found {
        if !in_code(self.old, offset) {
            return if section_of(self.old, offset) == Some("data") {
                self.in_data(offset, length)
            } else {
                Found::none("outside")
            };
        }
        let Some(p) = make_pattern(self.old, offset as usize, length.clamp(0, 4) as usize, 64, 200000) else {
            return self.by_neighbour(offset, length).unwrap_or_else(|| Found::none("no-pattern"));
        };
        let hits = find(self.new, &p.items, None, 2);
        if hits.is_empty() {
            return self.around(offset, length);
        }
        let at = hits[0] as i128 + p.place as i128;
        let sure = if hits.len() > 1 { None } else { self.confirmed(offset, at, length) };
        match sure {
            Some(alike) => Found::at(at, by_code("code", alike)),
            None => self
                .by_neighbour(offset, length)
                .unwrap_or_else(|| Found::none(if hits.len() > 1 { "ambiguous" } else { "not-found" })),
        }
    }

    /// The place found through code near it, for a place whose own code is in the old main more than once (copies of
    /// a function) or is found more than once in the new one: the nearest ANCHOR bytes within NEAR bytes, in the same
    /// section, that are found once in the old main and once in the new one, where every byte between them and the
    /// place is the same in both. The place is then as far from them as before.
    fn by_neighbour(&self, offset: i128, length: i128) -> Option<Found> {
        let section = section_of(self.old, offset)?;
        let (start, mut end) = self.old.section(section)?;
        if section == "code" {
            if let Some(t) = self.old.text_size {
                end = end.min(t);
            }
        }
        let (start, end) = (start as i128, end.min(self.old.image.len()) as i128);
        let mut d = ANCHOR;
        while d < NEAR + ANCHOR {
            for lo in [offset - d, offset + length + d - ANCHOR] {
                let hi = lo + ANCHOR;
                if lo < start || hi > end {
                    continue;
                }
                let items = masked(&self.old.image, lo as usize, hi as usize);
                if (items.iter().filter(|b| b.is_some()).count() as i128) < ANCHOR / 2
                    || find(self.old, &items, None, 2) != [lo as usize]
                {
                    continue;
                }
                let hits = find(self.new, &items, None, 2);
                if hits.len() != 1 {
                    continue;
                }
                let h = hits[0] as i128;
                let n = h + offset - lo;
                let between = if lo < offset {
                    self.same(hi, offset, h + ANCHOR)
                } else {
                    self.same(offset + length, lo, n + length)
                };
                if between {
                    return Some(Found::at(n, How { via: Some((lo, h, ANCHOR)), ..How::by("near") }));
                }
            }
            d += ANCHOR;
        }
        None
    }

    /// The place found by the code around it alone, its own bytes left open: where an update changed the instruction
    /// a cheat expects but not the code around it, so that the report can say the code there changed.
    fn around(&self, offset: i128, length: i128) -> Found {
        let Some((start, end)) = section_of(self.old, offset).and_then(|s| self.old.section(s)) else {
            return Found::none("not-found");
        };
        let image = &self.old.image[..];
        for w in [8, 16, 24, 32, 48, 64] {
            let mut lo = (start as i128).max(offset - w) as usize;
            let hi = (end.min(image.len()) as i128).min(offset + length + w).max(lo as i128) as usize;
            let mut moving = arm64::moving_bytes(image, lo, hi);
            moving.extend(branch_signs(image, lo, hi));
            let mut items: Vec<Option<u8>> = (lo..hi)
                .map(|i| {
                    let own = offset <= i as i128 && (i as i128) < offset + length;
                    if moving.contains(&i) || own {
                        None
                    } else {
                        Some(image[i])
                    }
                })
                .collect();
            let lead = items.iter().take_while(|b| b.is_none()).count();
            items.drain(..lead);
            lo += lead;
            while items.last() == Some(&None) {
                items.pop();
            }
            if items.iter().filter(|b| b.is_some()).count() < 8 || find(self.old, &items, None, 2) != [lo] {
                continue;
            }
            let hits = find(self.new, &items, None, 2);
            if hits.len() == 1 {
                let n = hits[0] as i128 + offset - lo as i128;
                if let Some(alike) = self.confirmed(offset, n, length) {
                    return Found::at(n, by_code("around", alike));
                }
            }
            return Found::none("not-found");
        }
        Found::none("not-found")
    }

    /// Every ADRP in the old main's code, by the page it gives: {page: [(offset, register)]}. Made once.
    fn with_adrps<T>(&self, f: impl FnOnce(&Pages) -> T) -> T {
        let mut cache = self.adrps.borrow_mut();
        let pages = cache.get_or_insert_with(|| {
            let m = self.old;
            let mut pages = Pages::new();
            let image = &m.image[..];
            let (start, mut end) = m.section("code").unwrap_or((0, image.len()));
            if let Some(t) = m.text_size {
                end = end.min(t);
            }
            for pos in start + 3..end.min(image.len()) {
                if !matches!(image[pos], 0x90 | 0xb0 | 0xd0 | 0xf0) || (pos - 3) % 4 != 0 {
                    continue;
                }
                let off = pos - 3;
                let w = word(image, off);
                if let Some(page) = arm64::pc_relative_target(w, off as i128) {
                    pages.entry(page).or_default().push((off, w & 31));
                }
            }
            pages
        });
        f(pages)
    }

    /// The code in the old main that gives the address target, for every ADRP to its page that is used for it, and
    /// every ADRP and ADD that give the start of an object whose field at target is used. The code that gives the
    /// address itself comes first.
    fn references(&self, target: i128) -> Vec<Ref> {
        let image = &self.old.image[..];
        let mut out = Vec::new();
        self.with_adrps(|adrps| {
            let mut page = (target - FIELD).max(0) & !0xFFF;
            while page < (target & !0xFFF) + 0x1000 {
                for &(adrp, reg) in adrps.get(&page).map_or(&[][..], Vec::as_slice) {
                    let Some((use_at, lo)) = use_of(image, adrp, reg) else { continue };
                    let at = page + lo;
                    if at == target {
                        out.push((adrp, use_at, None));
                    } else if at < target && is_add(word(image, use_at)) {
                        if let Some((field, _)) = fields(image, use_at).into_iter().find(|&(_, k)| at + k == target) {
                            out.push((adrp, use_at, Some(field)));
                        }
                    }
                }
                page += 0x1000;
            }
        });
        out.sort_by_key(|r| r.2.is_some());
        out
    }

    /// The start of the object a place in data lies in, as far as the code shows it: the last address before it, less
    /// than OBJECT bytes before it, that an ADRP and an ADD give. None where there is none.
    fn object_of(&self, target: i128) -> Option<i128> {
        let image = &self.old.image[..];
        let mut best: Option<i128> = None;
        self.with_adrps(|adrps| {
            let mut page = (target - OBJECT).max(0) & !0xFFF;
            while page < (target & !0xFFF) + 0x1000 {
                for &(adrp, reg) in adrps.get(&page).map_or(&[][..], Vec::as_slice) {
                    if let Some((use_at, lo)) = use_of(image, adrp, reg) {
                        let a = page + lo;
                        if is_add(word(image, use_at))
                            && target - OBJECT < a
                            && a < target
                            && best.is_none_or(|b| a > b)
                        {
                            best = Some(a);
                        }
                    }
                }
                page += 0x1000;
            }
        });
        best
    }

    /// The address that the code at adrp..use (..field) of the old main gives in the new one, where that code is found
    /// there and is the same ADRP and the same kinds of instructions, with the same registers, and the offset of that
    /// code in the new main; or None.
    fn reference_in(&self, r: Ref) -> Option<(i128, i128)> {
        let (adrp, use_at, field) = r;
        let end = field.unwrap_or(use_at) + 4;
        let n = self.search(adrp as i128, (end - adrp) as i128).at?;
        if n < 0 || n + (end - adrp) as i128 > self.new.image.len() as i128 {
            return None;
        }
        let (old, new) = (&self.old.image[..], &self.new.image[..]);
        let (a0, a1) = (word(old, adrp), word(new, n as usize));
        if !arm64::is_adrp(a1) || a0 & 31 != a1 & 31 {
            return None;
        }
        let mut address = arm64::pc_relative_target(a1, n)?;
        for at in [Some(use_at), field].into_iter().flatten() {
            let (w0, w1) = (word(old, at), word(new, (n + (at - adrp) as i128) as usize));
            let (o0, o1) = (offset_of(w0)?, offset_of(w1)?);
            if w0 & !o0.2 != w1 & !o1.2 {
                return None;
            }
            address += o1.1;
        }
        Some((address, n))
    }

    /// A place in main's data found by the code that uses it: each ADRP and ADD or load or store that gives its address
    /// in the old main, or the start of an object and the field at the place, is searched in the new one like a place
    /// in code, and the address the same code gives there is the place in the new build, where every such code that is
    /// found gives the same. Where no code uses the place, the start of the object it lies in is found the same way,
    /// and the place is as far into it as before (outcome object). Many cheats start at the same place (a pointer to
    /// the game's state), so each place is searched once per pair of mains.
    fn in_data(&self, offset: i128, length: i128) -> Found {
        let cached = self.data.borrow().get(&offset).cloned();
        let found = match cached {
            Some(f) => f,
            None => {
                let f = self.data_search(offset);
                self.data.borrow_mut().insert(offset, f.clone());
                f
            }
        };
        if let Some(n) = found.at {
            if section_of(self.new, n) != Some("data") || section_of(self.new, n + length - 1) != Some("data") {
                return Found::none("data-not-found");
            }
        }
        found
    }

    fn agree(&self, refs: &[Ref]) -> Found {
        // (new place, how many gave it, the first code that gave it: old ADRP, new ADRP, length)
        let mut found: Vec<(i128, usize, (i128, i128, i128))> = Vec::new();
        let mut tried = 0;
        for &r in refs.iter().take(REFERENCES) {
            tried += 1;
            if let Some((n, at)) = self.reference_in(r) {
                match found.iter_mut().find(|(k, _, _)| *k == n) {
                    Some(e) => e.1 += 1,
                    None => {
                        let length = (r.2.unwrap_or(r.1) + 4 - r.0) as i128;
                        found.push((n, 1, (r.0 as i128, at, length)))
                    }
                }
                if found.len() > 1 {
                    return Found::none("data-ambiguous");
                }
                if found[0].1 >= AGREE {
                    break;
                }
            }
        }
        match found.first() {
            None => Found::none("data-not-found"),
            Some(&(n, k, via)) => Found::at(n, How { via: Some(via), agree: Some((k, tried)), ..How::by("uses") }),
        }
    }

    fn data_search(&self, offset: i128) -> Found {
        let refs = self.references(offset);
        if !refs.is_empty() {
            return self.agree(&refs);
        }
        let Some(start) = self.object_of(offset) else { return Found::none("data-unused") };
        let f = self.agree(&self.references(start));
        match f.at {
            Some(n) => Found {
                outcome: "object",
                at: Some(n + offset - start),
                how: How { by: "object".into(), into: Some(offset - start), ..f.how },
            },
            None => f,
        }
    }
}

fn signed(value: u32, bits: u32) -> i128 {
    let v = value as i128;
    if value & (1 << (bits - 1)) != 0 {
        v - (1i128 << bits)
    } else {
        v
    }
}

/// ADD (immediate), not shifted.
fn is_add(w: u32) -> bool {
    w & 0x7F80_0000 == 0x1100_0000 && w & (1 << 22) == 0
}

/// (base register, offset, the bits of the word that hold the offset) of an instruction that adds an offset to a base
/// register: ADD (immediate, not shifted), and loads and stores with an unsigned, an unscaled or a pair offset.
fn offset_of(w: u32) -> Option<(u32, i128, u32)> {
    let base = (w >> 5) & 31;
    if is_add(w) {
        return Some((base, ((w >> 10) & 0xFFF) as i128, 0xFFF << 10));
    }
    if w & 0x3B00_0000 == 0x3900_0000 {
        let scale = if w & (1 << 26) != 0 && w & (1 << 23) != 0 { 4 } else { w >> 30 };
        return Some((base, (((w >> 10) & 0xFFF) as i128) << scale, 0xFFF << 10));
    }
    if w & 0x3B20_0C00 == 0x3800_0000 {
        return Some((base, signed((w >> 12) & 0x1FF, 9), 0x1FF << 12));
    }
    if w & 0x3B80_0000 == 0x2900_0000 {
        let scale = if w & (1 << 26) != 0 { 2 + (w >> 30) } else { 2 + (w >> 31) };
        return Some((base, signed((w >> 15) & 0x7F, 7) << scale, 0x7F << 15));
    }
    None
}

fn is_branch(w: u32) -> bool {
    w & 0x7C00_0000 == 0x1400_0000
        || w & 0xFE00_0000 == 0x5400_0000
        || matches!(w & 0x7E00_0000, 0x3400_0000 | 0x3600_0000)
        || w & 0xFE00_0000 == 0xD600_0000
}

/// Whether the instruction sets reg, as far as these tools need it: its low five bits name reg, and it is not a store
/// (loads and stores have bit 27 set and bit 25 clear, and a store has bit 22 clear).
fn sets(w: u32, reg: u32) -> bool {
    w & 31 == reg && !(w & 0x0A00_0000 == 0x0800_0000 && w & (1 << 22) == 0)
}

/// (offset, low bits) of the instruction after the ADRP at adrp that adds the low bits of an address to its page in
/// reg: an ADD, or a load or store with an unsigned offset. None where reg is set anew or a branch comes first.
fn use_of(image: &[u8], adrp: usize, reg: u32) -> Option<(usize, i128)> {
    let stop = (adrp + 4 * (REACH + 1)).min(image.len().saturating_sub(3));
    let mut off = adrp + 4;
    while off < stop {
        let w = word(image, off);
        if let Some(o) = offset_of(w) {
            if o.0 == reg && (is_add(w) || w & 0x3B00_0000 == 0x3900_0000) {
                return Some((off, o.1));
            }
        }
        if is_branch(w) || sets(w, reg) {
            return None;
        }
        off += 4;
    }
    None
}

/// (offset, field offset) of each load or store after the ADD at add that takes its result as the base, until that
/// register is set anew or a branch comes.
fn fields(image: &[u8], add: usize) -> Vec<(usize, i128)> {
    let reg = word(image, add) & 31;
    let stop = (add + 4 * (FIELDS + 1)).min(image.len().saturating_sub(3));
    let mut out = Vec::new();
    let mut off = add + 4;
    while off < stop {
        let w = word(image, off);
        if let Some(o) = offset_of(w) {
            if o.0 == reg && !is_add(w) {
                out.push((off, o.1));
            }
        }
        if is_branch(w) || sets(w, reg) {
            break;
        }
        off += 4;
    }
    out
}

// ---- one place of a cheat

fn bytes_of(op: &Table, key: &str) -> Option<Vec<u8>> {
    op.get(key).filter(|v| matches!(v, Value::Str(_))).and_then(parse_bytes)
}

/// Whether the new main holds a patch's or an override's `expect` at offset (writes and reads have none to check).
fn expect_at(new: &CodeModule, offset: i128, expect: &Option<Vec<u8>>, done: &Option<Vec<u8>>) -> bool {
    let Some(want) = expect else { return true };
    let have = slice(&new.image, offset, offset + want.len() as i128);
    have == want.as_slice() || done.as_deref().is_some_and(|d| have == d)
}

struct Keys<'a> {
    old: &'a str,
    new: &'a str,
    all: &'a [String],
}

/// Ports one location table op[key] in place; returns its Place.
fn place(ctx: &Ctx, kind: &str, op: &mut Table, key: &str, k: &Keys) -> Place {
    let (expect, done) = (bytes_of(op, "expect"), bytes_of(op, "bytes"));
    let size = expect.as_ref().or(done.as_ref()).map_or(4, |b| b.len() as i128);
    let checks = kind == "patch" || kind == "override";
    let expect_ok = |n: i128| !checks || expect_at(ctx.new, n, &expect, &done);
    let Some(Value::Table(loc)) = op.get_mut(key) else { return Place::new(kind, "no-offset") };
    if loc.contains_key("address") {
        return Place::new(kind, "address");
    }
    if loc.contains_key("region") {
        return Place::new(kind, if loc.contains_key("offsets") { "region" } else { "region-fixed" });
    }
    if loc.get("module").and_then(Value::as_str) != Some("main") {
        return Place::new(kind, "module");
    }
    if let Some(f) = loc.get("find") {
        let items = parse_pattern(f).unwrap_or_default();
        let section = loc.get("section").and_then(Value::as_str);
        let hits = if items.is_empty() { vec![] } else { find(ctx.new, &items, section, 2) };
        let outcome = match hits.len() {
            1 => "pattern",
            0 => "pattern-not-found",
            _ => "pattern-ambiguous",
        };
        let how = if hits.len() == 1 { How::by("pattern") } else { How::default() };
        return Place { how, ..Place::new(kind, outcome) };
    }
    let path = loc.contains_key("path");
    let length = if path { 8 } else { size }; // a pointer path starts with a pointer
    if let Some(Value::Table(offsets)) = loc.get_mut("offsets") {
        if let Some(v) = offsets.get(k.new) {
            let has = Place::at(kind, "has", offsets.get(k.old).and_then(integer), integer(v));
            return Place { how: How::by("file"), ..has };
        }
        let Some(o) = offsets.get(k.old).and_then(integer) else { return Place::new(kind, "no-offset") };
        let f = ctx.search(o, length);
        let Some(n) = f.at else { return Place::at(kind, f.outcome, Some(o), None) };
        if !expect_ok(n) {
            return Place { how: f.how, ..Place::at(kind, "changed", Some(o), Some(n)) };
        }
        offsets.insert(k.new, Value::Int(n));
        let moved = if n != o { "moved" } else { "same" };
        return Place { path, inside: f.outcome == "object", how: f.how, ..Place::at(kind, moved, Some(o), Some(n)) };
    }
    let o = loc.get("offset").and_then(integer).unwrap_or(0);
    if checks
        && in_code(ctx.new, o)
        && expect_ok(o)
        && slice(&ctx.old.image, o, o + length) == slice(&ctx.new.image, o, o + length)
    {
        return Place { how: How::by("same"), ..Place::at(kind, "same", Some(o), Some(o)) };
    }
    let f = ctx.search(o, length);
    let Some(n) = f.at else { return Place::at(kind, f.outcome, Some(o), None) };
    if !expect_ok(n) {
        return Place { how: f.how, ..Place::at(kind, "changed", Some(o), Some(n)) };
    }
    let inside = f.outcome == "object";
    if n == o {
        return Place { path, inside, how: f.how, ..Place::at(kind, "same", Some(o), Some(n)) };
    }
    // a fixed offset that moved: per build from now on, the same for every build the file had
    let mut offsets = Table::new();
    for b in k.all {
        offsets.insert(b.clone(), Value::Int(o));
    }
    offsets.insert(k.new, Value::Int(n));
    let mut fresh = Table::new();
    fresh.insert("module", Value::Str("main".into()));
    fresh.insert("offsets", Value::Table(offsets));
    for (x, v) in loc.iter().filter(|(x, _)| *x != "module" && *x != "offset") {
        fresh.insert(x, v.clone());
    }
    *loc = fresh;
    Place { path, inside, how: f.how, ..Place::at(kind, "moved", Some(o), Some(n)) }
}

/// What a port run takes besides the file and the two mains.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The file's build key of the old main, where its build ID does not say it.
    pub old_key: Option<String>,
    /// The build key for the new build (default: the version, else its build ID).
    pub new_key: Option<String>,
    /// The version players see for the new build, such as 1.0.4.
    pub version: Option<String>,
}

/// The file of bytes `data` for the build of the code module `new`, from the build of `old`. `progress` hears of each
/// cheat done; `cancel` stops the run between cheats.
pub fn port(
    data: &[u8],
    old: &CodeModule,
    new: &CodeModule,
    o: &Options,
    progress: Option<&Progress<'_>>,
    cancel: Option<&Cancel>,
) -> Result<Port> {
    let f = mncf::load(data, None)?;
    let Some(new_id) = new.short_id() else {
        return Err(Error::Port("the new main names no build ID: give an NSO file".into()));
    };
    for (which, m) in [("old", old), ("new", new)] {
        if arm32(m) {
            return Err(Error::Port(format!(
                "the {} main is 32-bit ARM code: mistel port finds places in AArch64 code only (a game that moved from \
                 32 to 64 bits in an update was compiled anew, and no place can be found by its code)",
                which
            )));
        }
    }
    let old_key = o.old_key.clone().or_else(|| old.short_id().and_then(|id| build_key(&f, &id)));
    let Some(old_key) = old_key.filter(|k| f.build(k).is_some()) else {
        let id = old.short_id().map(|id| format!(" ({})", id)).unwrap_or_default();
        return Err(Error::Port(format!(
            "the file has no build of the old main{}: give --from with the build key",
            id
        )));
    };
    let mut doc = f.doc.clone();
    let new_key = match build_key(&f, &new_id) {
        Some(have) => have,
        None => {
            let key = o.new_key.clone().or_else(|| o.version.clone()).unwrap_or_else(|| new_id.clone());
            if f.build(&key).is_some() {
                return Err(Error::Port(format!(
                    "the file has a build {} for another main already: give --build",
                    crate::text::repr(&key)
                )));
            }
            let mut entry = Table::new();
            if let Some(v) = o.version.as_ref().filter(|v| !v.is_empty() && **v != key) {
                entry.insert("version", Value::Str(v.clone()));
            }
            entry.insert("modules", Value::Table(Table::from_pairs(vec![("main".into(), Value::Str(new_id.clone()))])));
            if !doc.contains_key("builds") {
                doc.insert("builds", Value::Table(Table::new()));
            }
            if let Some(Value::Table(b)) = doc.get_mut("builds") {
                b.insert(key.clone(), Value::Table(entry));
            }
            key
        }
    };
    let all: Vec<String> = f.builds.iter().map(|b| b.key.clone()).collect();
    let k = Keys { old: &old_key, new: &new_key, all: &all };
    let ctx = Ctx { old, new, adrps: RefCell::new(None), data: RefCell::new(HashMap::new()) };
    let mut cheats = Vec::new();
    let tables: Vec<&mut Table> = match doc.get_mut("cheat") {
        Some(Value::Array(a)) => {
            a.iter_mut().filter_map(|v| if let Value::Table(t) = v { Some(t) } else { None }).collect()
        }
        _ => Vec::new(),
    };
    for (i, (c, table)) in f.cheats.iter().zip(tables).enumerate() {
        if cancel.is_some_and(Cancel::is_cancelled) {
            return Err(Error::Cancelled);
        }
        let mut cp = CheatPort {
            id: c.id.clone(),
            name: c.name.clone().unwrap_or_else(|| c.id.clone()),
            places: Vec::new(),
            raw: false,
            outcome: String::new(),
            fit: false,
            reason: String::new(),
        };
        if c.problem.is_some() {
            cp.places.push(Place::new("cheat", "invalid"));
        } else {
            for (kind, key) in OPS {
                let Some(Value::Array(ops)) = table.get_mut(kind) else { continue };
                for op in ops.iter_mut() {
                    let Value::Table(op) = op else { continue };
                    cp.places.push(place(&ctx, kind, op, key, &k));
                    if kind == "when" {
                        if let Some(Value::Table(v)) = op.get_mut("value") {
                            if v.contains_key("at") {
                                cp.places.push(place(&ctx, kind, v, "at", &k));
                            }
                        }
                    }
                }
            }
            let raws: Vec<&str> = c.raw.iter().map(|r| r.build.as_str()).collect();
            cp.raw = raws.contains(&old_key.as_str()) && !raws.contains(&new_key.as_str());
        }
        cp.outcome = cp.find_outcome();
        cheats.push(cp);
        if let Some(p) = progress {
            p(i + 1, f.cheats.len());
        }
    }
    let text = mncf::write::dumps(&doc);
    let ported = mncf::load(text.as_bytes(), None)?;
    let ev = mncf::evaluate(&ported, &runtime(&ported, &[("main".into(), new)]), &Choices::default());
    for (c, r) in cheats.iter_mut().zip(&ev.cheats) {
        c.fit = r.state != "refused";
        c.reason = if c.fit { String::new() } else { r.reason.clone() };
    }
    let fit = ev.cheats.iter().filter(|r| r.state != "refused").count();
    Ok(Port { text, old_key, new_key, cheats, fit, total: ev.cheats.len() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_of_loads_and_stores() {
        assert_eq!(offset_of(0x91000108 | 0x10 << 10), Some((8, 0x10, 0xFFF << 10))); // add x8, x8, #0x10
        assert_eq!(offset_of(0xF9400108 | 2 << 10).map(|o| o.1), Some(0x10)); // ldr x8, [x8, #0x10]
        assert_eq!(offset_of(0xD503201F), None); // nop
        assert!(is_branch(0x94000040));
        assert!(!sets(0xB9001268, 8)); // str w8 does not set w8
    }

    #[test]
    fn counts_without_overlaps() {
        assert_eq!(count(&[1, 1, 1, 1], &[1, 1]), 2);
        assert_eq!(count(&[], &[1]), 0);
    }
}
