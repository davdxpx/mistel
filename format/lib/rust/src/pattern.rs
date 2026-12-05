//! The shortest byte pattern that finds one place in a module exactly once (spec, section 6.3).
//!
//! The bytes that change when the code moves in another build (branch and page offsets, see
//! [`arm64::moving_bytes`]) become `??`, so that a pattern keeps finding its place after an update as long as the
//! code around it stays the same.

use crate::arm64;
use crate::evaluate::{find_all, Module};
use crate::module::CodeModule;
use crate::value::{Table, Value};

const STEP: i64 = 4;
/// Candidates left after which a search looks at its last window first.
const CROWD: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    /// Byte values, None for `??`.
    pub items: Vec<Option<u8>>,
    /// The module offset where the pattern matches.
    pub start: i64,
    /// The place's offset from the match: the location's `offset`.
    pub place: i64,
}

impl Pattern {
    pub fn text(&self) -> String {
        self.items.iter().map(|b| b.map_or("??".to_string(), |b| format!("{:02X}", b))).collect::<Vec<_>>().join(" ")
    }

    pub fn location(&self, module: &str) -> Table {
        let mut t = Table::new();
        t.insert("module", Value::from(module));
        t.insert("find", Value::Str(self.text()));
        if self.place != 0 {
            t.insert("offset", Value::Int(self.place as i128));
        }
        t
    }
}

/// A slice as Python's `seq[a:b]` takes it, negative indices counted from the end.
fn py_slice<T: Clone>(seq: &[T], a: i64, b: i64) -> Vec<T> {
    let n = seq.len() as i64;
    let fix = |i: i64| if i < 0 { (i + n).max(0) } else { i.min(n) };
    let (a, b) = (fix(a), fix(b));
    if a >= b {
        Vec::new()
    } else {
        seq[a as usize..b as usize].to_vec()
    }
}

/// The default search: code and read-only data, cut where the image ends.
pub fn search_ranges(module: &CodeModule) -> Vec<(i64, i64)> {
    let size = module.image.len();
    ["code", "rodata"]
        .iter()
        .filter_map(|n| module.section(n))
        .map(|(s, e)| (s.min(size) as i64, e.min(size) as i64))
        .collect()
}

/// The window's bytes, None where they move between builds or are not the module's own.
fn items(module: &CodeModule, start: usize, end: usize, moving: &std::collections::HashSet<usize>) -> Vec<Option<u8>> {
    (start..end)
        .map(|i| if moving.contains(&i) || module.excluded(i, 1) { None } else { Some(module.image[i]) })
        .collect()
}

/// The words of fixed bytes in the window, aligned as the place is, nearest the place first: (offset, bytes).
fn anchors(items: &[Option<u8>], base: i64, site: i64) -> Vec<(i64, Vec<u8>)> {
    let first = (site - base).rem_euclid(STEP);
    let mut words = Vec::new();
    let mut i = first;
    while i + STEP <= items.len() as i64 {
        let piece = &items[i as usize..(i + STEP) as usize];
        if piece.iter().all(Option::is_some) {
            words.push(((base + i - site).abs(), base + i, piece.iter().map(|b| b.unwrap()).collect::<Vec<u8>>()));
        }
        i += STEP;
    }
    words.sort();
    words.into_iter().map(|(_, start, piece)| (start, piece)).collect()
}

fn find_from(image: &[u8], needle: &[u8], from: usize, end: usize) -> Option<usize> {
    if needle.is_empty() || end < from || end - from < needle.len() {
        return None;
    }
    (from..=end - needle.len()).find(|&i| image[i] == needle[0] && &image[i..i + needle.len()] == needle)
}

fn occurrences(image: &[u8], needle: &[u8], ranges: &[(i64, i64)], limit: usize) -> Option<Vec<i64>> {
    let mut found = Vec::new();
    for &(start, end) in ranges {
        let (start, end) = (start as usize, end as usize);
        let mut at = find_from(image, needle, start, end);
        while let Some(a) = at {
            found.push(a as i64);
            if found.len() > limit {
                return None;
            }
            at = find_from(image, needle, a + 1, end);
        }
    }
    Some(found)
}

/// The shortest pattern that finds `offset` exactly once and covers the first `cover` bytes of the place, or None
/// when the place is not in code or read-only data, or no pattern up to `longest` bytes is unique.
///
/// Each pattern grows from a word of fixed bytes near the place, and the places where that word is found are the
/// candidates. A candidate is checked only for the bytes the pattern gained since; and where many are left, the
/// longest window the search could reach is tried first, as a window that two candidates match cannot have a unique
/// one inside it. Both only save time: the result is the one a check of every window would give.
pub fn make_pattern(module: &CodeModule, offset: usize, cover: usize, longest: usize, limit: usize) -> Option<Pattern> {
    let section = module.section_of(offset)?;
    if section != "code" && section != "rodata" {
        return None;
    }
    let (sec_start, sec_end) = module.section(section)?;
    let mut sec_end = sec_end.min(module.image.len());
    if section == "code" {
        if let Some(t) = module.text_size {
            if offset >= t {
                return None; // the zero bytes after the code: nothing there to find
            }
            sec_end = sec_end.min(t);
        }
    }
    let lo = sec_start.max(offset.saturating_sub(longest));
    let hi = sec_end.min(offset + longest);
    let moving = arm64::moving_bytes(&module.image, lo, hi);
    let window = items(module, lo, hi.max(lo), &moving);
    let cover = cover.min(hi.saturating_sub(offset)).max(1) as i64;
    let ranges = search_ranges(module);
    let (lo, hi, offset, longest) = (lo as i64, hi as i64, offset as i64, longest as i64);
    let mut best: Option<Pattern> = None;
    for (a0, needle) in anchors(&window, lo, offset).into_iter().take(3) {
        let Some(hits) = occurrences(&module.image, &needle, &ranges, limit) else { continue };
        for order in [Order::Forward, Order::Backward, Order::Both] {
            let g = Grow { module, offset, cover, lo, hi, window: &window, a0, ranges: &ranges, order, longest };
            if let Some(found) = g.grow(&hits) {
                let better = best
                    .as_ref()
                    .is_none_or(|b| (found.items.len(), found.place.abs()) < (b.items.len(), b.place.abs()));
                if better {
                    best = Some(found);
                }
            }
        }
    }
    let best = best?;
    let m = Module::new(None, 0, Some(module.image.clone()), Some(module.image.len()), Some(module.sections.clone()));
    if find_all(&m, &best.items, None, Some(2)) != [best.start as usize] {
        return None;
    }
    Some(best)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Order {
    Forward,
    Backward,
    Both,
}

struct Grow<'a> {
    module: &'a CodeModule,
    offset: i64,
    cover: i64,
    lo: i64,
    hi: i64,
    window: &'a [Option<u8>],
    a0: i64,
    ranges: &'a [(i64, i64)],
    order: Order,
    longest: i64,
}

impl Grow<'_> {
    /// Whether the window grows at its end next, and the toggle after it.
    fn ahead(&self, start: i64, end: i64, toggle: &mut i64) -> Option<bool> {
        let grow_back = start - STEP >= self.lo;
        let grow_ahead = end + STEP <= self.hi;
        if end - start >= self.longest || !(grow_back || grow_ahead) {
            return None;
        }
        Some(match self.order {
            Order::Forward => grow_ahead,
            Order::Backward => !grow_back,
            Order::Both => {
                let a = grow_ahead && (*toggle % 2 == 0 || !grow_back);
                *toggle += 1;
                a
            }
        })
    }

    /// The window that growing from (start, end) in this order ends with.
    fn last_window(&self, mut start: i64, mut end: i64, mut toggle: i64) -> (i64, i64) {
        while let Some(ahead) = self.ahead(start, end, &mut toggle) {
            if ahead {
                end += STEP;
            } else {
                start -= STEP;
            }
        }
        (start, end)
    }

    fn grow(&self, hits: &[i64]) -> Option<Pattern> {
        let image: &[u8] = &self.module.image;
        let mut start = self.offset.min(self.a0);
        if self.offset % STEP == 0 {
            start -= start.rem_euclid(STEP);
        }
        let end = (self.offset + self.cover).max(self.a0 + 1);
        let mut end = self.hi.min(start + ((end - start + STEP - 1).div_euclid(STEP)) * STEP);
        let mut alive: Option<Vec<i64>> = None;
        // The module offsets of the pattern whose bytes every candidate in `alive` was checked for.
        let mut verified: Option<(i64, i64)> = None;
        let mut looked_ahead = false;
        let mut toggle = 0i64;
        loop {
            let items = py_slice(self.window, start - self.lo, end - self.lo);
            if !items.is_empty()
                && items[0].is_some()
                && items[items.len() - 1].is_some()
                && start <= self.a0
                && self.a0 < end
                && end - start >= 4
            {
                let shift = self.a0 - start;
                let mut live = alive.take().unwrap_or_else(|| hits.iter().map(|h| h - shift).collect());
                let whole = items.len() as i64 == end - start;
                // The pattern only grows: a candidate needs checking only for the bytes added since it was checked.
                let done = match verified {
                    Some((vs, ve)) if whole => (vs - start, ve - start),
                    _ => (0, 0),
                };
                let runs = fixed_runs(&items, done);
                live.retain(|&q| matches(image, q, items.len() as i64, &runs, self.ranges));
                verified = if whole { Some((start, end)) } else { None };
                if live == [start] {
                    return Some(Pattern { items, start, place: self.offset - start });
                }
                if live.len() > CROWD && !looked_ahead {
                    // Every later window lies inside the last one this order grows to, so where two candidates match
                    // that one, none of the windows before it can be unique.
                    looked_ahead = true;
                    let (fs, fe) = self.last_window(start, end, toggle);
                    let last = py_slice(self.window, fs - self.lo, fe - self.lo);
                    if last.len() as i64 == fe - fs {
                        let last_runs = fixed_runs(&last, (0, 0));
                        let two = live
                            .iter()
                            .filter(|&&q| matches(image, q - (start - fs), last.len() as i64, &last_runs, self.ranges))
                            .take(2)
                            .count();
                        if two == 2 {
                            return None;
                        }
                    }
                }
                alive = Some(live);
            }
            let ahead = self.ahead(start, end, &mut toggle)?;
            if ahead {
                end += STEP;
            } else {
                start -= STEP;
                if let Some(live) = alive.as_mut() {
                    for q in live.iter_mut() {
                        *q -= STEP;
                    }
                }
            }
        }
    }
}

/// (index, bytes) for each run of fixed items of the pattern outside the indices in `done`, which are known to
/// match.
fn fixed_runs(items: &[Option<u8>], done: (i64, i64)) -> Vec<(usize, Vec<u8>)> {
    let mut out = Vec::new();
    let n = items.len() as i64;
    let inside = |i: i64| done.0 <= i && i < done.1;
    let mut i = 0i64;
    while i < n {
        if inside(i) {
            i = done.1;
        } else if items[i as usize].is_none() {
            i += 1;
        } else {
            let mut j = i;
            while j < n && items[j as usize].is_some() && !inside(j) {
                j += 1;
            }
            out.push((i as usize, items[i as usize..j as usize].iter().map(|b| b.unwrap()).collect()));
            i = j;
        }
    }
    out
}

/// Whether a pattern of n items matches at q, inside the search ranges, given the runs of fixed bytes to check.
fn matches(image: &[u8], q: i64, n: i64, runs: &[(usize, Vec<u8>)], ranges: &[(i64, i64)]) -> bool {
    if !ranges.iter().any(|&(s, e)| s <= q && q + n <= e) {
        return false;
    }
    let q = q as usize;
    runs.iter().all(|(i, b)| image.get(q + i..q + i + b.len()) == Some(b.as_slice()))
}
