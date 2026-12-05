//! Runs the cheats of a file pass by pass, as a runtime does (sections 7.2, 7.3, 7.9, 11.3 and 11.5).
//!
//! The engine reads guest memory only through the reader it is given, and changes nothing itself: the caller makes
//! the changes of each pass, all code changes in one stop.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use crate::evaluate::{
    follow_all, load_state, own_result, relations, switch_off, switch_on, waits_for_buttons, CheatResult, Choices,
    Place, PlanValue, Runtime, SearchCache,
};
use crate::model::{Cheat, MncfFile};
use crate::scalar::{decode, hex_bytes, type_size};
use crate::value::{Num, Table, Value};

/// One change of a pass (section 11.5).
///
/// `patch` and `restore` write `bytes` at `address` in code; `hook` makes the function at `address` do `action`
/// (returning `value`) and `unhook` lets it run as it was; `write` writes `bytes` into guest memory; `raw` runs a
/// cheat's raw entry (`syntax`, `build`, `code`) once.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Change {
    pub kind: String,
    pub address: Option<u64>,
    pub bytes: Option<Vec<u8>>,
    pub cheat: Option<String>,
    pub action: Option<String>,
    pub value: Option<Num>,
    pub syntax: Option<String>,
    pub build: Option<String>,
    pub code: Option<String>,
}

impl Change {
    fn new(kind: &str, address: Option<u64>, bytes: Option<Vec<u8>>) -> Change {
        Change { kind: kind.to_string(), address, bytes, ..Default::default() }
    }

    pub fn as_table(&self) -> Table {
        let mut t = Table::new();
        t.insert("kind", Value::from(self.kind.as_str()));
        if let Some(a) = self.address {
            t.insert("address", Value::Int(a as i128));
        }
        if let Some(b) = &self.bytes {
            t.insert("bytes", Value::Str(hex_bytes(b)));
        }
        if let Some(c) = &self.cheat {
            t.insert("cheat", Value::from(c.as_str()));
        }
        if let Some(a) = &self.action {
            t.insert("action", Value::from(a.as_str()));
        }
        if let Some(v) = self.value {
            t.insert("value", Value::from(v));
        }
        for (k, v) in [("syntax", &self.syntax), ("build", &self.build), ("code", &self.code)] {
            if let Some(s) = v {
                t.insert(k, Value::from(s.as_str()));
            }
        }
        t
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheatState {
    pub id: String,
    /// off, on, waiting or refused.
    pub state: String,
    pub reason: String,
}

/// A value a monitor read in a pass.
#[derive(Debug, Clone)]
pub struct Shown {
    pub label: Option<String>,
    pub typ: String,
    pub value: Num,
}

impl Shown {
    pub fn as_table(&self) -> Table {
        let mut t = Table::new();
        t.insert("type", Value::from(self.typ.as_str()));
        t.insert("value", Value::from(self.value));
        if let Some(l) = &self.label {
            t.insert("label", Value::from(l.as_str()));
        }
        t
    }
}

/// What one pass did: its number (from 1), its changes in order, every cheat's state after it, in file order, and
/// the values the monitors read, by cheat in file order.
#[derive(Debug, Clone)]
pub struct Pass {
    pub number: u64,
    pub changes: Vec<Change>,
    pub cheats: Vec<CheatState>,
    pub shown: Vec<(String, Vec<Shown>)>,
}

/// What the engine keeps for one cheat between passes.
#[derive(Debug, Clone, Default)]
struct Run {
    refused: Option<String>,
    state: String,
    reason: String,
    done: bool,
    passes: i128,
    started: Option<f64>,
    pressed: bool,
    held_before: bool,
    /// Condition index and the bytes read at its last test, for "changed".
    last: HashMap<usize, Vec<u8>>,
    active: bool,
    /// Operation index and (address, bytes) of an applied patch or stub.
    covers: HashMap<usize, (u64, Vec<u8>)>,
    /// Operation index and (address, action, value) of a hook.
    hooks: HashMap<usize, (u64, String, Option<Num>)>,
}

impl Run {
    fn restart(&mut self) {
        self.done = false;
        self.passes = 0;
        self.started = None;
        self.pressed = false;
        self.held_before = false;
        self.last.clear();
    }
}

/// What one cheat does in a pass.
#[derive(Default)]
struct Work {
    active: bool,
    keep: bool,
    places: HashMap<usize, Vec<Place>>,
    out: Vec<Change>,
    shown: Option<Vec<Shown>>,
    acted: bool,
}

type Combo = BTreeSet<String>;

fn buttons(text: &str) -> Combo {
    text.split('+').map(str::to_string).collect()
}

/// A reader that reads each place once in a pass.
struct Reads<'a> {
    read: &'a dyn Fn(u64, usize) -> Option<Vec<u8>>,
    seen: RefCell<HashMap<(u64, usize), Option<Vec<u8>>>>,
}

impl Reads<'_> {
    fn get(&self, address: u64, size: usize) -> Option<Vec<u8>> {
        if let Some(v) = self.seen.borrow().get(&(address, size)) {
            return v.clone();
        }
        let v = (self.read)(address, size);
        self.seen.borrow_mut().insert((address, size), v.clone());
        v
    }
}

/// The cheats of a loaded file in one runtime, from pass to pass.
///
/// `rate` is the number of passes per second. A `timed` cheat measures its time with the `now` the caller gives to
/// each pass, in seconds, or, where the caller gives none, with the number of passes before it divided by `rate`.
pub struct Engine {
    file: Arc<MncfFile>,
    runtime: Rc<Runtime>,
    rate: f64,
    pub build: Option<String>,
    values: Table,
    cache: SearchCache,
    own: Vec<CheatResult>,
    on: Vec<String>,
    runs: Vec<Run>,
    held: HashSet<String>,
    held_before: HashSet<String>,
    presses: Vec<Combo>,
    number: u64,
    /// Address and original byte, for every code byte a cheat covers.
    kept: HashMap<u64, u8>,
    /// Address and the byte the engine knows is there now.
    now: HashMap<u64, u8>,
    hooked: HashMap<u64, (String, Option<Num>)>,
}

impl Engine {
    /// An engine for a loaded file in a runtime, which it keeps. Fails where `rate` is not above 0.
    pub fn new(file: Arc<MncfFile>, runtime: Runtime, choices: &Choices, rate: f64) -> Result<Engine, String> {
        if rate.is_nan() || rate <= 0.0 {
            return Err("rate is the number of passes per second, above 0".into());
        }
        let mut cache = SearchCache::new();
        let values = choices.values.clone();
        let (ev, on, own) = load_state(
            &file,
            &runtime,
            &Choices::new(choices.on.clone(), choices.off.clone(), values.clone()),
            &mut cache,
        );
        let runs = ev
            .cheats
            .iter()
            .map(|r| Run {
                refused: if r.state == "refused" { Some(r.reason.clone()) } else { None },
                state: r.state.clone(),
                reason: r.reason.clone(),
                ..Default::default()
            })
            .collect();
        let held = runtime.held.clone();
        Ok(Engine {
            build: ev.build,
            rate,
            values,
            cache,
            own,
            on,
            runs,
            held_before: held.clone(),
            held,
            presses: Vec::new(),
            number: 0,
            kept: HashMap::new(),
            now: HashMap::new(),
            hooked: HashMap::new(),
            file,
            runtime: Rc::new(runtime),
        })
    }

    fn index(&self, id: &str) -> Result<usize, String> {
        self.file.cheat_index(id).ok_or_else(|| format!("the file has no cheat {}", id))
    }

    // What the player does between passes

    /// Switches a cheat on or off as the player does (section 7.8). A master cheat is not a switch, and a refused
    /// cheat cannot be switched on: both stay as they are. Returns whether the cheat is on afterwards.
    pub fn switch(&mut self, id: &str, on: bool) -> Result<bool, String> {
        let i = self.index(id)?;
        let f = self.file.clone();
        let c = &f.cheats[i];
        if c.master || self.runs[i].refused.is_some() {
            return Ok(self.on.iter().any(|x| x == id));
        }
        let is_on = self.on.iter().any(|x| x == id);
        if on && !is_on {
            let next = switch_on(&f, &self.on, id);
            self.set_on(next, None);
        } else if !on && is_on {
            let next = switch_off(&f, &self.on, id);
            self.set_on(next, None);
        }
        Ok(self.on.iter().any(|x| x == id))
    }

    /// Sets a value the player chose: the key is the cheat's id and the value's id, joined by a dot. A value the
    /// player cannot choose refuses the cheat with value-out-of-range, until a value that fits is set.
    pub fn set_value(&mut self, key: &str, value: Value) -> Result<(), String> {
        let (cid, vid) = key.split_once('.').unwrap_or((key, ""));
        let i = self.index(cid)?;
        let f = self.file.clone();
        let c = &f.cheats[i];
        if c.value(vid).is_none() {
            return Err(format!("cheat {} has no value {}", cid, vid));
        }
        self.values.insert(key, value);
        let choices = Choices::new(Vec::new(), Vec::new(), self.values.clone());
        self.own[i] = own_result(&f, c, &self.runtime, self.build.as_deref(), &choices, &mut self.cache);
        self.refresh();
        Ok(())
    }

    /// Sets the buttons the player holds now.
    pub fn hold(&mut self, held: &[String]) {
        self.held = held.iter().cloned().collect();
    }

    /// Says that the player pressed these buttons together since the last pass, as "ZL+R", for a press shorter
    /// than a pass.
    pub fn press(&mut self, combo: &str) {
        self.presses.push(buttons(combo));
    }

    // What the engine says

    /// Every cheat's state now, in file order.
    pub fn states(&self) -> Vec<CheatState> {
        self.file
            .cheats
            .iter()
            .zip(&self.runs)
            .map(|(c, r)| CheatState { id: c.id.clone(), state: r.state.clone(), reason: r.reason.clone() })
            .collect()
    }

    pub fn state(&self, id: &str) -> Option<CheatState> {
        let i = self.file.cheat_index(id)?;
        Some(self.states().swap_remove(i))
    }

    pub fn file(&self) -> &MncfFile {
        &self.file
    }

    fn is_on(&self, id: &str) -> bool {
        self.on.iter().any(|x| x == id)
    }

    // Passes

    /// Runs one pass and returns what to change. `memory` reads guest memory as it is at this pass (default: the
    /// runtime's reader); `now` is the time in seconds.
    pub fn tick(&mut self, memory: Option<&dyn Fn(u64, usize) -> Option<Vec<u8>>>, now: Option<f64>) -> Pass {
        let f = self.file.clone();
        let rt = self.runtime.clone();
        self.number += 1;
        let now = now.unwrap_or((self.number - 1) as f64 / self.rate);
        let default_read = |a: u64, n: usize| rt.read(a, n);
        let read = Reads { read: memory.unwrap_or(&default_read), seen: RefCell::new(HashMap::new()) };
        let pressed = self.pressed();
        self.held_before = self.held.clone();
        self.presses.clear();

        for (i, c) in f.cheats.iter().enumerate() {
            if let Some(t) = &c.toggle {
                if !c.master && self.runs[i].refused.is_none() && pressed.contains(&buttons(t)) {
                    let on = !self.is_on(&c.id);
                    let _ = self.switch(&c.id, on);
                }
            }
        }
        for (i, c) in f.cheats.iter().enumerate() {
            if c.run == "timed" && self.is_on(&c.id) {
                let run = &mut self.runs[i];
                let started = *run.started.get_or_insert(now);
                if now - started >= c.duration.unwrap_or(0.0) {
                    let next = switch_off(&f, &self.on, &c.id);
                    self.set_on(next, Some(&c.id));
                }
            }
        }

        let mut work: HashMap<usize, Work> = HashMap::new();
        for (i, c) in f.cheats.iter().enumerate() {
            if self.is_on(&c.id) && self.runs[i].refused.is_none() {
                let w = self.work(i, c, &read, &pressed);
                work.insert(i, w);
            }
        }
        let checked = self.check(&work, &read);
        for (i, c) in f.cheats.iter().enumerate() {
            if work.contains_key(&i) && (!self.is_on(&c.id) || self.runs[i].refused.is_some()) {
                work.remove(&i);
            }
        }
        let mut changes = self.code(&work, &checked);
        let mut shown = Vec::new();
        for (i, c) in f.cheats.iter().enumerate() {
            let Some(w) = work.get_mut(&i) else { continue };
            changes.append(&mut w.out);
            if let Some(s) = w.shown.take() {
                shown.push((c.id.clone(), s));
            }
        }
        for (i, c) in f.cheats.iter().enumerate() {
            if c.run == "once" && work.get(&i).is_some_and(|w| w.acted) && self.is_on(&c.id) {
                let next = switch_off(&f, &self.on, &c.id);
                self.set_on(next, Some(&c.id));
            }
        }
        Pass { number: self.number, changes, cheats: self.states(), shown }
    }

    /// Switches every cheat off and returns the changes that put back every place the cheats changed, as before a
    /// file is loaded again or the game stops (section 11.3).
    pub fn stop(&mut self) -> Vec<Change> {
        self.set_on(Vec::new(), None);
        self.code(&HashMap::new(), &HashMap::new())
    }

    // The parts of a pass

    /// The button combinations of the file that were pressed since the last pass.
    fn pressed(&self) -> HashSet<Combo> {
        let mut combos: HashSet<Combo> = HashSet::new();
        for c in &self.file.cheats {
            for text in [&c.toggle, &c.press].into_iter().flatten() {
                combos.insert(buttons(text));
            }
        }
        combos
            .into_iter()
            .filter(|combo| {
                let held = combo.iter().all(|b| self.held.contains(b));
                let held_before = combo.iter().all(|b| self.held_before.contains(b));
                (held && !held_before) || self.presses.iter().any(|p| combo.is_subset(p))
            })
            .collect()
    }

    fn wait(run: &mut Run, reason: &str) -> Work {
        run.state = "waiting".into();
        run.reason = reason.into();
        Work::default()
    }

    /// What a cheat that is on does in this pass, and its state after it.
    fn work(&mut self, i: usize, c: &Cheat, read: &Reads, pressed: &HashSet<Combo>) -> Work {
        let f = self.file.clone();
        let own = &self.own[i];
        let held = &self.held;
        let run = &mut self.runs[i];
        run.passes += 1;
        if own.uses == "raw" {
            let r = own.raw_entry.as_ref().expect("a raw cheat has its entry");
            run.state = "on".into();
            run.reason = String::new();
            let ch = Change {
                cheat: Some(c.id.clone()),
                syntax: Some(r.syntax.clone()),
                build: Some(r.build.clone()),
                code: Some(r.code.clone()),
                ..Change::new("raw", None, None)
            };
            return Work { out: vec![ch], acted: true, ..Default::default() };
        }
        if (run.passes - 1) % c.interval != 0 {
            return Work { active: run.active, keep: true, ..Default::default() };
        }
        let pressing = c.run == "action" && c.press.as_ref().is_some_and(|p| pressed.contains(&buttons(p)));
        if waits_for_buttons(c, held, run.pressed || pressing) {
            return Engine::wait(run, "");
        }
        let plat = f.platform;
        let reader = |a: u64, n: usize| read.get(a, n);
        let mut places: HashMap<usize, Vec<Place>> = HashMap::new();
        for p in &own.plans {
            match follow_all(plat, p, &reader) {
                None => return Engine::wait(run, "path-broken"),
                Some(ps) => {
                    places.insert(p.index, ps);
                }
            }
        }
        let Some((holds, last)) = test(c, own, &places, read, run, plat.little_endian) else {
            return Engine::wait(run, "path-broken");
        };
        let acts = holds && (c.trigger == "while" || !run.held_before) && (c.run != "action" || pressing);
        let mut out = Vec::new();
        let mut shown: Option<Vec<Shown>> = None;
        if acts {
            for p in &own.plans {
                let address = places[&p.index][0].address;
                if p.kind == "write" {
                    if let Some(expect) = &p.expect {
                        match read.get(address, expect.len()) {
                            None => return Engine::wait(run, "path-broken"),
                            Some(there) if &there != expect => continue,
                            _ => {}
                        }
                    }
                    out.push(Change {
                        cheat: Some(c.id.clone()),
                        ..Change::new("write", Some(address), p.data.clone())
                    });
                } else if p.kind == "read" {
                    let typ = p.typ.clone().expect("a read has a type");
                    let Some(raw) = read.get(address, type_size(&typ).expect("a type")) else {
                        return Engine::wait(run, "path-broken");
                    };
                    let v = decode(&typ, &raw, plat.little_endian);
                    shown.get_or_insert_with(Vec::new).push(Shown { label: p.label.clone(), typ, value: v });
                }
            }
        }
        run.held_before = holds;
        run.last = last;
        if acts && c.run == "action" {
            run.pressed = true;
        }
        run.state = if c.run == "action" && !run.pressed { "waiting" } else { "on" }.into();
        run.reason = String::new();
        Work { active: holds && (c.run != "action" || run.pressed), keep: false, places, out, shown, acted: acts }
    }

    /// Checks `expect` for every patch and override stub that covers a place it did not cover in the pass before
    /// (section 7.4), and refuses the cheats where it differs. Returns the original bytes found, by place.
    fn check(&mut self, work: &HashMap<usize, Work>, read: &Reads) -> HashMap<(usize, usize), Vec<u8>> {
        let mut checked = HashMap::new();
        let mut refused: Vec<(usize, &str)> = Vec::new();
        for i in 0..self.file.cheats.len() {
            let Some(w) = work.get(&i) else { continue };
            if !w.active || w.keep {
                continue;
            }
            let run = &self.runs[i];
            for p in &self.own[i].plans {
                if (p.kind != "patch" && p.kind != "override") || p.data.is_none() {
                    continue;
                }
                let data = p.data.as_ref().expect("checked");
                let expect = p.expect.as_ref().expect("a patch or stub has expect");
                let address = w.places[&p.index][0].address;
                if let Some((a, b)) = run.covers.get(&p.index) {
                    if *a == address && b.len() == data.len() {
                        continue;
                    }
                }
                let n = expect.len();
                let mut there = None;
                if (0..n).any(|k| !self.kept.contains_key(&address.wrapping_add(k as u64))) {
                    there = read.get(address, n);
                    if there.is_none() {
                        refused.push((i, "outside"));
                        break;
                    }
                }
                let found: Vec<u8> = (0..n)
                    .map(|k| {
                        let a = address.wrapping_add(k as u64);
                        self.kept.get(&a).copied().unwrap_or_else(|| there.as_ref().map_or(0, |t| t[k]))
                    })
                    .collect();
                if &found != expect && (p.kind == "override" || &found != data) {
                    refused.push((i, "expect-mismatch"));
                    break;
                }
                checked.insert((i, p.index), found);
            }
        }
        for (i, reason) in &refused {
            let id = self.file.cheats[*i].id.clone();
            self.own[*i] = CheatResult::refused(&id, *reason);
        }
        if !refused.is_empty() {
            self.refresh();
        }
        checked
    }

    /// The code changes of a pass (section 11.5). Every code byte that a cheat that is active covers gets that
    /// cheat's byte, the last such cheat in file order winning; every other byte the engine changed gets its
    /// original back. A patch or stub is written whole when one of its bytes is not what it should be; the bytes no
    /// cheat covers any more are put back whole, in runs, except a run whose bytes all hold their originals already.
    fn code(&mut self, work: &HashMap<usize, Work>, checked: &HashMap<(usize, usize), Vec<u8>>) -> Vec<Change> {
        let mut want: HashMap<u64, u8> = HashMap::new();
        let mut hooks: HashMap<u64, (String, Option<Num>)> = HashMap::new();
        let mut new_kept: HashMap<u64, u8> = HashMap::new();
        let mut new_now: HashMap<u64, u8> = HashMap::new();
        let mut ranges: Vec<(u64, usize)> = Vec::new();
        for i in 0..self.file.cheats.len() {
            let run = &mut self.runs[i];
            let w = match work.get(&i) {
                Some(w) if w.active => w,
                _ => {
                    run.active = false;
                    run.covers.clear();
                    run.hooks.clear();
                    continue;
                }
            };
            let mut covers = HashMap::new();
            let mut hooked = HashMap::new();
            for p in &self.own[i].plans {
                if p.kind != "patch" && p.kind != "override" {
                    continue;
                }
                let (address, data) = if w.keep {
                    if p.data.is_none() {
                        if let Some(h) = run.hooks.get(&p.index) {
                            hooks.insert(h.0, (h.1.clone(), h.2));
                            hooked.insert(p.index, h.clone());
                        }
                        continue;
                    }
                    match run.covers.get(&p.index) {
                        Some((a, d)) => (*a, Some(d.clone())),
                        None => continue,
                    }
                } else {
                    (w.places[&p.index][0].address, p.data.clone())
                };
                let Some(data) = data else {
                    let action = p.action.clone().unwrap_or_default();
                    let value = match p.value {
                        PlanValue::Num(n) => Some(n),
                        _ => None,
                    };
                    hooks.insert(address, (action.clone(), value));
                    hooked.insert(p.index, (address, action, value));
                    continue;
                };
                let expect = p.expect.as_ref().expect("a patch or stub has expect");
                let found = checked.get(&(i, p.index));
                for (k, &b) in data.iter().enumerate() {
                    let a = address.wrapping_add(k as u64);
                    want.insert(a, b);
                    if !self.kept.contains_key(&a) && !new_kept.contains_key(&a) {
                        new_kept.insert(a, expect[k]);
                        new_now.insert(a, found.map_or(expect[k], |f| f[k]));
                    }
                }
                ranges.push((address, data.len()));
                covers.insert(p.index, (address, data));
            }
            run.active = true;
            run.covers = covers;
            run.hooks = hooked;
        }
        self.kept.extend(new_kept);
        self.now.extend(new_now);

        let mut marked: HashMap<u64, bool> = HashMap::new(); // address and whether a patch (else a restore)
        for (address, n) in &ranges {
            let places: Vec<u64> = (0..*n).map(|k| address.wrapping_add(k as u64)).collect();
            if places.iter().any(|a| want[a] != self.now[a]) {
                for a in places {
                    marked.insert(a, true);
                }
            }
        }
        for a in self.kept.keys() {
            if !want.contains_key(a) {
                marked.insert(*a, false);
            }
        }
        let mut addresses: Vec<u64> = marked.keys().copied().collect();
        addresses.sort_unstable();
        let mut runs: Vec<(u64, bool, Vec<u8>, bool)> = Vec::new();
        for a in addresses {
            let patch = marked[&a];
            let target = if patch { want[&a] } else { self.kept[&a] };
            match runs.last_mut() {
                Some(r) if r.1 == patch && r.0.wrapping_add(r.2.len() as u64) == a => r.2.push(target),
                _ => runs.push((a, patch, vec![target], false)),
            }
            let last = runs.last_mut().expect("just pushed");
            last.3 = last.3 || target != self.now[&a];
        }
        for (a, patch) in &marked {
            if *patch {
                self.now.insert(*a, want[a]);
            } else {
                self.kept.remove(a);
                self.now.remove(a);
            }
        }
        let mut code: Vec<(u64, u8, Change)> = runs
            .into_iter()
            .filter(|r| r.3)
            .map(|(start, patch, data, _)| {
                (start, 0, Change::new(if patch { "patch" } else { "restore" }, Some(start), Some(data)))
            })
            .collect();
        let mut all: Vec<u64> = self.hooked.keys().chain(hooks.keys()).copied().collect();
        all.sort_unstable();
        all.dedup();
        for a in all {
            match hooks.get(&a) {
                Some(h) => {
                    if self.hooked.get(&a) != Some(h) {
                        code.push((
                            a,
                            1,
                            Change { action: Some(h.0.clone()), value: h.1, ..Change::new("hook", Some(a), None) },
                        ));
                    }
                }
                None => code.push((a, 1, Change::new("unhook", Some(a), None))),
            }
        }
        self.hooked = hooks;
        code.sort_by_key(|x| (x.0, x.1));
        code.into_iter().map(|(_, _, ch)| ch).collect()
    }

    // Switching

    /// Makes these the cheats that are on, and gives the ones that changed their state.
    fn set_on(&mut self, on: Vec<String>, done: Option<&str>) {
        let before: HashSet<String> = self.on.iter().cloned().collect();
        self.on = on;
        for (i, c) in self.file.cheats.iter().enumerate() {
            let run = &mut self.runs[i];
            if run.refused.is_some() {
                continue;
            }
            let now_on = self.on.contains(&c.id);
            if before.contains(&c.id) && !now_on {
                run.state = "off".into();
                run.done = done == Some(c.id.as_str());
                run.reason = if run.done { "done".into() } else { String::new() };
            } else if !before.contains(&c.id) && now_on {
                run.restart();
                let waits = self.own[i].uses == "core" && waits_for_buttons(c, &self.held, false);
                run.state = if waits { "waiting" } else { "on" }.into();
                run.reason = String::new();
            }
        }
    }

    /// Gives every cheat the result of its relations after a cheat's own result changed, and switches off the
    /// cheats that are refused now.
    fn refresh(&mut self) {
        let f = self.file.clone();
        let results = relations(&f, &self.own);
        for (i, r) in results.iter().enumerate() {
            let run = &mut self.runs[i];
            if r.state == "refused" {
                run.refused = Some(r.reason.clone());
                run.state = "refused".into();
                run.reason = r.reason.clone();
            } else if run.refused.is_some() {
                run.refused = None;
                run.state = "off".into();
                run.reason = String::new();
            }
        }
        let mut on = self.on.clone();
        for (i, c) in f.cheats.iter().enumerate() {
            if on.contains(&c.id) && self.runs[i].refused.is_some() {
                on = switch_off(&f, &on, &c.id);
            }
        }
        self.set_on(on, None);
    }
}

/// Whether the cheat's conditions hold now, and the bytes its `changed` conditions read; None if a place cannot be
/// read. Every condition is tested, so that the result does not depend on the order of the tests.
fn test(
    c: &Cheat,
    own: &CheatResult,
    places: &HashMap<usize, Vec<Place>>,
    read: &Reads,
    run: &Run,
    little: bool,
) -> Option<(bool, HashMap<usize, Vec<u8>>)> {
    let mut results = Vec::new();
    let mut last = HashMap::new();
    for p in &own.plans {
        if p.kind != "when" {
            continue;
        }
        let typ = p.typ.as_deref().expect("a condition has a type");
        let raw = read.get(places[&p.index][0].address, type_size(typ).expect("a type"))?;
        let op = p.op.as_deref().expect("a condition has an operator");
        if op == "changed" {
            results.push(run.last.get(&p.index).is_some_and(|before| *before != raw));
            last.insert(p.index, raw);
            continue;
        }
        let a = decode(typ, &raw, little);
        let holds = match &p.value {
            PlanValue::Num(v) => holds(op, a, *v, None),
            PlanValue::Range(lo, hi) => holds(op, a, *lo, Some(*hi)),
            PlanValue::Place(t) => {
                let other = read.get(places[&p.index][1].address, type_size(t).expect("a type"))?;
                holds(op, a, decode(t, &other, little), None)
            }
            PlanValue::None => false,
        };
        results.push(holds);
    }
    if results.is_empty() {
        return Some((true, last));
    }
    let all = if c.match_ == "all" { results.iter().all(|&x| x) } else { results.iter().any(|&x| x) };
    Some((all, last))
}

/// Whether a condition's operator holds between the value read and the value it compares with (section 7.9); for
/// `between`, `v` and `high` are the range.
fn holds(op: &str, a: Num, v: Num, high: Option<Num>) -> bool {
    let v = match v {
        Num::Bool(b) => Num::Int(i128::from(b)),
        n => n,
    };
    match op {
        "between" => v.le(a) && a.le(high.expect("a range")),
        "==" => a.same(v),
        "!=" => !a.same(v),
        "<" => a.lt(v),
        "<=" => a.le(v),
        ">" => a.gt(v),
        ">=" => a.ge(v),
        "&" => a.int().unwrap_or(0) & v.int().unwrap_or(0) != 0,
        _ => a.int().unwrap_or(0) & v.int().unwrap_or(0) == 0,
    }
}
