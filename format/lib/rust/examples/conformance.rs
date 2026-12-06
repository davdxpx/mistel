//! Runs the conformance suite in format/tests against this library.
//!
//!     cargo run --example conformance -- ../../tests --dump
//!
//! With `--dump` it prints each case's results as JSON, in the form of the Python runner's `--dump`
//! (`json.dumps(results, indent=1, sort_keys=True)`); `tests/compare_dump.py` compares the two byte for byte. As the
//! Python runner checks every result against the case's `[expect]` table, the same dump means the same results.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use mncf::convert::{self, AtmosphereLimits, BackSource, PatchSource, Source};
use mncf::evaluate::{Module, Runtime, CAPABILITIES};
use mncf::module::CodeModule;
use mncf::value::{float_repr, Table, Value};
use mncf::{update, Choices, Engine, TrustList};

fn s(v: &str) -> Value {
    Value::Str(v.to_string())
}

fn table(pairs: Vec<(&str, Value)>) -> Value {
    Value::Table(Table::from_pairs(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()))
}

fn strs(items: &[String]) -> Value {
    Value::Array(items.iter().map(|x| s(x)).collect())
}

fn str_of(t: &Table, key: &str) -> Option<String> {
    t.get(key).and_then(Value::as_str).map(str::to_string)
}

fn list_of(t: &Table, key: &str) -> Vec<String> {
    t.get(key).and_then(Value::str_list).unwrap_or_default()
}

fn int_of(v: &Value) -> i128 {
    v.as_int().expect("an integer in the case")
}

fn from_hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    digits
        .chunks(2)
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).expect("hexadecimal digits"))
        .collect()
}

fn read_file(folder: &Path, name: &str) -> Vec<u8> {
    std::fs::read(folder.join(name)).unwrap_or_else(|e| panic!("{}: {}", folder.join(name).display(), e))
}

fn case_bytes(case: &Table, folder: &Path) -> Vec<u8> {
    if let Some(f) = str_of(case, "file") {
        return read_file(folder, &f);
    }
    if let Some(h) = str_of(case, "hex") {
        return from_hex(&h);
    }
    str_of(case, "text").expect("text, file or hex").into_bytes()
}

fn trust_list(case: &Table) -> TrustList {
    let mut trust = TrustList::new();
    if let Some(t) = case.get("trust").and_then(Value::as_table) {
        for key in t.get("key").and_then(Value::as_array).into_iter().flatten() {
            let k = key.as_table().unwrap();
            let public = mncf::base64::decode_canonical(&str_of(k, "public").unwrap()).expect("a public key");
            trust.trust(&str_of(k, "name").unwrap(), public.try_into().expect("32 bytes"));
        }
        for kid in list_of(t, "revoked") {
            trust.revoke(&kid);
        }
    }
    trust
}

/// The guest memory of a case: the modules' images, the regions, and pieces of memory of their own.
#[derive(Default)]
struct Memory {
    chunks: Vec<(u64, Vec<u8>)>,
}

impl Memory {
    fn add(&mut self, start: u64, data: Vec<u8>) {
        self.chunks.push((start, data));
    }
    /// Writes bytes into the piece they lie in, or makes a piece of their own.
    fn put(&mut self, at: u64, raw: &[u8]) {
        for (start, buf) in self.chunks.iter_mut() {
            if *start <= at && at as u128 + raw.len() as u128 <= *start as u128 + buf.len() as u128 {
                let o = (at - *start) as usize;
                buf[o..o + raw.len()].copy_from_slice(raw);
                return;
            }
        }
        self.chunks.push((at, raw.to_vec()));
    }
    fn read(&self, address: u64, size: usize) -> Option<Vec<u8>> {
        for (start, buf) in &self.chunks {
            if *start <= address && address as u128 + size as u128 <= *start as u128 + buf.len() as u128 {
                let o = (address - *start) as usize;
                return Some(buf[o..o + size].to_vec());
            }
        }
        None
    }
}

fn put_pieces(memory: &mut Memory, pieces: Option<&Value>) {
    for piece in pieces.and_then(Value::as_array).into_iter().flatten() {
        let p = piece.as_table().unwrap();
        let at = int_of(p.get("at").unwrap()) as u64;
        let raw = match str_of(p, "hex") {
            Some(h) => from_hex(&h),
            None => vec![0; int_of(p.get("size").unwrap()) as usize],
        };
        memory.put(at, &raw);
    }
}

fn sections(m: &Table) -> Vec<(String, (usize, usize))> {
    let mut out = Vec::new();
    for k in ["code", "rodata", "data"] {
        if let Some(Value::Array(r)) = m.get(k) {
            out.push((k.to_string(), (int_of(&r[0]) as usize, int_of(&r[1]) as usize)));
        }
    }
    out
}

fn image(m: &Table) -> Vec<u8> {
    let mut data = vec![0u8; int_of(m.get("size").unwrap()) as usize];
    for piece in m.get("bytes").and_then(Value::as_array).into_iter().flatten() {
        let p = piece.as_table().unwrap();
        let at = int_of(p.get("at").unwrap()) as usize;
        let raw = from_hex(&str_of(p, "hex").unwrap());
        data[at..at + raw.len()].copy_from_slice(&raw);
    }
    data
}

fn set_of(env: &Table, key: &str, default: &[&str]) -> HashSet<String> {
    match env.get(key) {
        Some(v) => v.str_list().unwrap().into_iter().collect(),
        None => default.iter().map(|x| x.to_string()).collect(),
    }
}

/// The runtime of a case's [env] table, with its guest memory in `memory`.
fn runtime(env: &Table, memory: Rc<RefCell<Memory>>) -> Runtime {
    let mut rt = Runtime::new(&str_of(env, "platform").unwrap_or_else(|| "switch".into()));
    let empty = Table::new();
    for (name, m) in env.get("modules").and_then(Value::as_table).unwrap_or(&empty).iter() {
        let m = m.as_table().unwrap();
        let data = image(m);
        let base = m.get("base").map_or(0, int_of) as u64;
        let size = int_of(m.get("size").unwrap()) as usize;
        rt.modules.push((
            name.to_string(),
            Module::new(
                Some(&str_of(m, "id").unwrap()),
                base,
                Some(Arc::new(data.clone())),
                Some(size),
                Some(sections(m)),
            ),
        ));
        memory.borrow_mut().add(base, data);
    }
    for (name, r) in env.get("regions").and_then(Value::as_table).unwrap_or(&empty).iter() {
        let r = r.as_table().unwrap();
        let (base, size) = (int_of(r.get("base").unwrap()) as u64, int_of(r.get("size").unwrap()) as u64);
        rt.regions.push((name.to_string(), (base, size)));
        memory.borrow_mut().add(base, vec![0; size as usize]);
    }
    put_pieces(&mut memory.borrow_mut(), env.get("memory"));
    rt.game_id = str_of(env, "game");
    rt.arch = str_of(env, "arch");
    let mem = memory.clone();
    rt.memory = Some(Box::new(move |a, n| mem.borrow().read(a, n)));
    rt.capabilities = set_of(env, "capabilities", &CAPABILITIES);
    rt.extensions = set_of(env, "extensions", &mncf::KNOWN_EXTENSIONS);
    rt.raw_syntaxes = set_of(env, "raw", &["atmosphere"]);
    rt.build = str_of(env, "build");
    rt.held = set_of(env, "held", &[]);
    rt.unsupported = set_of(env, "unsupported", &[]);
    for (m, runs) in env.get("rewritten").and_then(Value::as_table).unwrap_or(&empty).iter() {
        let runs = runs.as_array().unwrap().iter().map(|r| {
            let r = r.as_array().unwrap();
            (int_of(&r[0]), int_of(&r[1]))
        });
        rt.rewritten.insert(m.to_string(), runs.collect());
    }
    rt
}

fn choices_of(t: &Table) -> Choices {
    Choices::new(
        list_of(t, "on"),
        list_of(t, "off"),
        t.get("values").and_then(Value::as_table).cloned().unwrap_or_default(),
    )
}

fn error(code: &str) -> Value {
    table(vec![("error", s(code))])
}

fn file_results(case: &Table, folder: &Path) -> Value {
    let trust = trust_list(case);
    let f = match mncf::load(&case_bytes(case, folder), Some(&trust)) {
        Ok(f) => f,
        Err(e) => return error(&e.code),
    };
    let empty = Table::new();
    let env = case.get("env").and_then(Value::as_table).unwrap_or(&empty);
    let rt = runtime(env, Rc::new(RefCell::new(Memory::default())));
    let ev = mncf::evaluate(&f, &rt, &choices_of(env));
    let mut warnings = f.warnings.clone();
    warnings.sort();
    let mut cheats = Table::new();
    for c in &ev.cheats {
        let ops = Value::Array(c.ops.iter().map(|op| Value::Table(op.as_table())).collect());
        cheats.insert(
            c.id.clone(),
            table(vec![("state", s(&c.state)), ("reason", s(&c.reason)), ("uses", s(&c.uses)), ("ops", ops)]),
        );
    }
    table(vec![
        ("signature", s(&f.signature.result)),
        ("signers", strs(&f.signature.signers)),
        ("build", s(ev.build.as_deref().unwrap_or(""))),
        ("warnings", strs(&warnings)),
        ("cheat", Value::Table(cheats)),
    ])
}

fn states(eng: &Engine) -> Value {
    let mut t = Table::new();
    for c in eng.states() {
        t.insert(c.id.clone(), table(vec![("state", s(&c.state)), ("reason", s(&c.reason))]));
    }
    Value::Table(t)
}

fn pass_results(case: &Table, folder: &Path) -> Value {
    let trust = trust_list(case);
    let f = match mncf::load(&case_bytes(case, folder), Some(&trust)) {
        Ok(f) => f,
        Err(e) => return error(&e.code),
    };
    let empty = Table::new();
    let env = case.get("env").and_then(Value::as_table).unwrap_or(&empty);
    let memory = Rc::new(RefCell::new(Memory::default()));
    let rt = runtime(env, memory.clone());
    let rate = case.get("rate").and_then(Value::num).map_or(60.0, |n| n.as_f64());
    let mut eng = Engine::new(Arc::new(f), rt, &choices_of(env), rate).expect("a rate above 0");
    let mut steps = Vec::new();
    let no_steps = Vec::new();
    let load = states(&eng);
    for step in case.get("step").and_then(Value::as_array).unwrap_or(&no_steps) {
        let step = step.as_table().unwrap();
        put_pieces(&mut memory.borrow_mut(), step.get("memory"));
        for (key, value) in step.get("values").and_then(Value::as_table).unwrap_or(&empty).iter() {
            eng.set_value(key, value.clone()).expect("a value of the file");
        }
        for id in list_of(step, "off") {
            eng.switch(&id, false).expect("a cheat of the file");
        }
        for id in list_of(step, "on") {
            eng.switch(&id, true).expect("a cheat of the file");
        }
        if step.contains_key("held") {
            eng.hold(&list_of(step, "held"));
        }
        for combo in list_of(step, "press") {
            eng.press(&combo);
        }
        let mut got = Table::new();
        let mut changes = None;
        if step.get("stop").and_then(Value::as_bool).unwrap_or(false) {
            changes = Some(eng.stop());
            got.insert("shown", Value::Table(Table::new()));
        } else if step.get("pass").and_then(Value::as_bool).unwrap_or(true) {
            let now = step.get("now").and_then(Value::num).map(|n| n.as_f64());
            let mem = memory.clone();
            let reader = move |a: u64, n: usize| mem.borrow().read(a, n);
            let p = eng.tick(Some(&reader), now);
            let mut shown = Table::new();
            for (id, values) in &p.shown {
                shown.insert(id.clone(), Value::Array(values.iter().map(|v| Value::Table(v.as_table())).collect()));
            }
            got.insert("shown", Value::Table(shown));
            changes = Some(p.changes);
        }
        if let Some(changes) = changes {
            for ch in &changes {
                if matches!(ch.kind.as_str(), "patch" | "restore" | "write") {
                    memory.borrow_mut().put(ch.address.unwrap(), ch.bytes.as_ref().unwrap());
                }
            }
            got.insert("changes", Value::Array(changes.iter().map(|c| Value::Table(c.as_table())).collect()));
        }
        got.insert("cheat", states(&eng));
        steps.push(Value::Table(got));
    }
    table(vec![("load", load), ("steps", Value::Array(steps))])
}

/// The bytes of a case's ZIP table: text, exact hex, or entries made from files of the folder.
fn zip_bytes(z: &Table, folder: &Path) -> Vec<u8> {
    if let Some(t) = str_of(z, "text") {
        return t.into_bytes();
    }
    if let Some(h) = str_of(z, "hex") {
        return from_hex(&h);
    }
    let files: Vec<(String, Vec<u8>)> =
        z.iter().map(|(entry, source)| (entry.to_string(), read_file(folder, source.as_str().unwrap()))).collect();
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    mncf::zip::write_stored(&refs)
}

fn pack_results(case: &Table, folder: &Path) -> Value {
    let empty = Table::new();
    let data = zip_bytes(case.get("zip").and_then(Value::as_table).unwrap_or(&empty), folder);
    let trust = trust_list(case);
    match mncf::pack::read_pack(&data, Some(&trust)) {
        Err(e) => error(&e.code),
        Ok(pack) => {
            let mut files = Table::new();
            for f in &pack.files {
                files.insert(f.path.clone(), s(&f.status));
            }
            table(vec![
                ("signature", s(&pack.signature.result)),
                ("signers", strs(&pack.signature.signers)),
                ("files", Value::Table(files)),
            ])
        }
    }
}

fn side_bytes(case: &Table, side: &str, folder: &Path) -> Vec<u8> {
    if let Some(t) = str_of(case, &format!("{}_text", side)) {
        return t.into_bytes();
    }
    if let Some(h) = str_of(case, &format!("{}_hex", side)) {
        return from_hex(&h);
    }
    read_file(folder, &str_of(case, side).unwrap())
}

fn syntax_results(case: &Table) -> Value {
    let items = |kind: &str| case.get(kind).and_then(Value::as_array).cloned().unwrap_or_default();
    let text = |x: &Value| str_of(x.as_table().unwrap(), "text").unwrap();
    table(vec![
        (
            "url",
            Value::Array(items("url").iter().map(|x| s(&update::url_host(&text(x)).unwrap_or_default())).collect()),
        ),
        ("version", Value::Array(items("version").iter().map(|x| Value::Bool(update::is_version(&text(x)))).collect())),
        (
            "compare",
            Value::Array(
                items("compare")
                    .iter()
                    .map(|x| {
                        let t = x.as_table().unwrap();
                        let r = update::compare(&str_of(t, "a").unwrap(), &str_of(t, "b").unwrap()).expect("versions");
                        Value::Int(r as i128)
                    })
                    .collect(),
            ),
        ),
        ("id", Value::Array(items("id").iter().map(|x| Value::Bool(update::is_file_id(&text(x)))).collect())),
        ("date", Value::Array(items("date").iter().map(|x| Value::Bool(update::is_date(&text(x)))).collect())),
    ])
}

fn opt_str(v: Option<&str>) -> Value {
    s(v.unwrap_or(""))
}

fn update_results(case: &Table, folder: &Path) -> Value {
    if ["url", "version", "compare", "id", "date"].iter().any(|k| case.contains_key(k)) {
        return syntax_results(case);
    }
    let trust = trust_list(case);
    let language = str_of(case, "language");
    let mut out = Table::new();
    let since_of = |shown: &[&update::Release], texts: Vec<String>, out: &mut Table| {
        out.insert("since", Value::Array(shown.iter().map(|r| s(&r.version)).collect()));
        out.insert("texts", strs(&texts));
    };
    if let Some(iz) = case.get("installed_zip").and_then(Value::as_table) {
        let old = mncf::pack::read_pack(&zip_bytes(iz, folder), Some(&trust)).expect("the installed pack reads");
        let nz = case.get("new_zip").and_then(Value::as_table).unwrap();
        let check = update::check_pack(&old, &zip_bytes(nz, folder), Some(&trust));
        out.insert("reason", s(&check.reason));
        out.insert("from", opt_str(old.file_version.as_deref()));
        out.insert("to", opt_str(check.to_version.as_deref()));
        for k in ["since", "texts", "new", "fixed"] {
            out.insert(k, Value::Array(Vec::new()));
        }
        let Some(new) = &check.file else { return Value::Table(out) };
        let shown = update::since(new, old.file_version.as_deref());
        let texts = shown.iter().map(|r| r.text.clone().unwrap_or_default()).collect();
        since_of(&shown, texts, &mut out);
        let mut pairs = Table::new();
        for (k, v) in update::pairs(&old, new, Some(&trust)) {
            pairs.insert(k, s(v.as_deref().unwrap_or("")));
        }
        out.insert("pairs", Value::Table(pairs));
        return Value::Table(out);
    }
    let old = mncf::load(&side_bytes(case, "installed", folder), Some(&trust)).expect("the installed file loads");
    let check = update::check(&old, &side_bytes(case, "new", folder), Some(&trust));
    out.insert("reason", s(&check.reason));
    out.insert("from", opt_str(old.file_version.as_deref()));
    out.insert("to", opt_str(check.to_version.as_deref()));
    for k in ["since", "texts", "new", "fixed"] {
        out.insert(k, Value::Array(Vec::new()));
    }
    let Some(new) = &check.file else { return Value::Table(out) };
    let version = old.file_version.as_deref();
    let shown = update::since(new, version);
    let texts = shown.iter().map(|r| update::text(new, r, language.as_deref()).unwrap_or("").to_string()).collect();
    since_of(&shown, texts, &mut out);
    let (n, x) = update::marks(new, version);
    out.insert("new", strs(&n));
    out.insert("fixed", strs(&x));
    if let Some(st) = case.get("settings").and_then(Value::as_table) {
        let preset = str_of(st, "preset").filter(|p| !p.is_empty());
        let c = update::carry(new, version, &choices_of(st), preset.as_deref(), &list_of(st, "kept"));
        let mut ids = Table::new();
        for (k, v) in &c.ids {
            ids.insert(k.clone(), s(v.as_deref().unwrap_or("")));
        }
        let mut reset = Table::new();
        for (k, v) in &c.reset {
            reset.insert(k.clone(), s(v));
        }
        out.insert(
            "settings",
            table(vec![
                ("on", strs(&c.choices.on)),
                ("off", strs(&c.choices.off)),
                ("values", Value::Table(c.choices.values.clone())),
                ("preset", opt_str(c.preset.as_deref())),
                ("ids", Value::Table(ids)),
                ("dropped", strs(&c.dropped)),
                ("gone", strs(&c.gone)),
                ("reset", Value::Table(reset)),
            ]),
        );
    }
    Value::Table(out)
}

/// The code module a conversion case describes: zero bytes with the given pieces, its sections and runs.
fn case_module(m: &Table, build_id: Option<String>) -> CodeModule {
    let exclude = m
        .get("exclude")
        .and_then(Value::as_array)
        .map(|runs| {
            runs.iter()
                .map(|r| {
                    let r = r.as_array().unwrap();
                    (int_of(&r[0]) as usize, int_of(&r[1]) as usize)
                })
                .collect()
        })
        .unwrap_or_default();
    CodeModule {
        image: Arc::new(image(m)),
        sections: sections(m),
        build_id,
        text_size: m.get("text_size").map(|v| int_of(v) as usize),
        exclude,
    }
}

/// The limits of a case back to Atmosphère: Atmosphère's, "none", or a table that changes some of them.
fn case_limits(limits: Option<&Value>) -> Result<AtmosphereLimits, String> {
    match limits {
        None => Ok(convert::ATMOSPHERE_LIMITS),
        Some(Value::Str(x)) if x == "none" => Ok(convert::NO_LIMITS),
        Some(Value::Table(t)) => {
            let mut l = convert::ATMOSPHERE_LIMITS;
            for (k, v) in t.iter() {
                let n = match v {
                    Value::Str(x) if x == "none" => None,
                    Value::Int(i) if *i >= 1 => Some(*i as usize),
                    _ => return Err("error".into()),
                };
                match k {
                    "entries" => l.entries = n,
                    "words" => l.words = n,
                    "size" => l.size = n,
                    "name" => l.name = n,
                    _ => return Err("error".into()),
                }
            }
            Ok(l)
        }
        Some(_) => Err("error".into()),
    }
}

fn reports(written: &[(String, String)]) -> Value {
    let mut t = Table::new();
    for (k, v) in written {
        t.insert(k.clone(), s(v));
    }
    Value::Table(t)
}

fn back_results(case: &Table, folder: &Path) -> Value {
    let load = |t: &Table| -> mncf::MncfFile {
        let text = match str_of(t, "text") {
            Some(x) => x,
            None => String::from_utf8(read_file(folder, &str_of(t, "mncf").unwrap())).unwrap(),
        };
        mncf::load(text.as_bytes(), None).expect("the file loads")
    };
    let choices = |t: &Table| -> Option<Choices> {
        t.get("values").and_then(Value::as_table).map(|v| Choices::new(Vec::new(), Vec::new(), v.clone()))
    };
    let prefer_cheats = |t: &Table| -> Option<Vec<(String, String)>> {
        t.get("prefer_cheats")
            .and_then(Value::as_table)
            .map(|p| p.iter().map(|(k, v)| (k.to_string(), v.as_str().unwrap_or("").to_string())).collect())
    };
    let module = case.get("module").and_then(Value::as_table).map(|m| case_module(m, str_of(case, "module_build_id")));
    let limits = match case_limits(case.get("limits")) {
        Ok(l) => l,
        Err(code) => return error(&code),
    };
    if let Some(sources) = case.get("source").and_then(Value::as_array) {
        let sources: Vec<BackSource> = sources
            .iter()
            .map(|x| {
                let t = x.as_table().unwrap();
                BackSource {
                    file: load(t),
                    choices: choices(t),
                    prefer: str_of(t, "prefer").unwrap_or_else(|| "raw".into()),
                    prefer_cheats: prefer_cheats(t),
                }
            })
            .collect();
        let modules = module.map(|m| vec![(str_of(case, "module_build_id").unwrap(), m)]);
        let files = match convert::to_atmosphere_merged(&sources, modules.as_deref(), &limits) {
            Ok(f) => f,
            Err(e) => return error(&e.code),
        };
        let back = files
            .iter()
            .map(|b| {
                let mut t = Table::new();
                if let Some(n) = &b.name {
                    t.insert("name", s(n));
                }
                if let Some(r) = &b.reason {
                    t.insert("reason", s(r));
                }
                t.insert("builds", Value::Array(b.builds.iter().map(|k| opt_str(k.as_deref())).collect()));
                Value::Table(t)
            })
            .collect();
        let want = str_of(case, "build_id");
        let b = files.iter().find(|b| b.build_id == want).expect("the build of the case");
        let rs = b.reports.as_ref().unwrap();
        return table(vec![
            ("back", Value::Array(back)),
            ("name", s(b.name.as_deref().unwrap())),
            ("text", s(b.text.as_deref().unwrap())),
            ("written", Value::Array(rs.iter().map(|r| reports(&r.written)).collect())),
            ("reasons", Value::Array(rs.iter().map(|r| reports(&r.reasons)).collect())),
        ]);
    }
    let f = load(case);
    let r = convert::to_atmosphere(
        &f,
        &str_of(case, "build").unwrap(),
        module.as_ref(),
        &str_of(case, "prefer").unwrap_or_else(|| "raw".into()),
        choices(case).as_ref(),
        prefer_cheats(case).as_deref(),
        &limits,
    );
    match r {
        Err(e) => error(&e.code),
        Ok((name, text, report)) => table(vec![
            ("name", s(&name)),
            ("text", s(&text)),
            ("written", reports(&report.written)),
            ("reasons", reports(&report.reasons)),
        ]),
    }
}

fn convert_results(case: &Table, folder: &Path) -> Value {
    if str_of(case, "to").as_deref() == Some("atmosphere") {
        return back_results(case, folder);
    }
    let patches = str_of(case, "from").as_deref() == Some("patches");
    let options = convert::Options {
        game_id: str_of(case, "game").unwrap(),
        platform: str_of(case, "platform").unwrap_or_else(|| "switch".into()),
        game_name: str_of(case, "game_name"),
        name: str_of(case, "name"),
        origin: str_of(case, "origin"),
        authors: case.get("authors").and_then(Value::str_list),
        asm: false,
        disasm: None,
        values: case.get("values").and_then(Value::as_bool).unwrap_or(true),
    };
    let sources = case.get("source").and_then(Value::as_array).unwrap();
    let result = if patches {
        let srcs: Vec<PatchSource> = sources
            .iter()
            .map(|x| {
                let t = x.as_table().unwrap();
                PatchSource {
                    data: match str_of(t, "hex") {
                        Some(h) => from_hex(&h),
                        None => str_of(t, "text").unwrap().into_bytes(),
                    },
                    module: t.get("module").and_then(Value::as_table).map(|m| case_module(m, str_of(t, "build_id"))),
                    file_name: str_of(t, "file_name"),
                    set_name: str_of(t, "set"),
                    module_name: str_of(t, "module_name").unwrap_or_else(|| "main".into()),
                    build_id: str_of(t, "build_id"),
                    version: str_of(t, "version"),
                    build_key: str_of(t, "build_key"),
                }
            })
            .collect();
        convert::from_patches(&srcs, &options)
    } else {
        let srcs: Vec<Source> = sources
            .iter()
            .map(|x| {
                let t = x.as_table().unwrap();
                Source {
                    build_id: str_of(t, "build_id").unwrap(),
                    text: str_of(t, "text").unwrap(),
                    version: str_of(t, "version"),
                    module: t.get("module").and_then(Value::as_table).map(|m| case_module(m, str_of(t, "build_id"))),
                    build_key: str_of(t, "build_key"),
                }
            })
            .collect();
        convert::from_atmosphere(&srcs, &options)
    };
    match result {
        Ok(conv) => table(vec![("text", s(&conv.text))]),
        Err(e) => error(&e.code),
    }
}

// ---- JSON as Python's json.dumps(indent=1, sort_keys=True) writes it

fn json_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(ch),
            _ => {
                let mut buf = [0u16; 2];
                for unit in ch.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{:04x}", unit));
                }
            }
        }
    }
    out.push('"');
}

fn json(v: &Value, indent: usize, out: &mut String) {
    let pad = |n: usize| " ".repeat(n);
    match v {
        Value::Str(x) | Value::Datetime(x) => json_string(x, out),
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Float(f) => out.push_str(&if f.is_nan() {
            "NaN".to_string()
        } else if f.is_infinite() {
            (if *f > 0.0 { "Infinity" } else { "-Infinity" }).to_string()
        } else {
            float_repr(*f)
        }),
        Value::Array(a) => {
            if a.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (i, x) in a.iter().enumerate() {
                out.push_str(&pad(indent + 1));
                json(x, indent + 1, out);
                out.push_str(if i + 1 < a.len() { ",\n" } else { "\n" });
            }
            out.push_str(&pad(indent));
            out.push(']');
        }
        Value::Table(t) => {
            if t.is_empty() {
                out.push_str("{}");
                return;
            }
            let mut keys: Vec<&str> = t.keys().collect();
            keys.sort();
            out.push_str("{\n");
            for (i, k) in keys.iter().enumerate() {
                out.push_str(&pad(indent + 1));
                json_string(k, out);
                out.push_str(": ");
                json(t.get(k).unwrap(), indent + 1, out);
                out.push_str(if i + 1 < keys.len() { ",\n" } else { "\n" });
            }
            out.push_str(&pad(indent));
            out.push('}');
        }
    }
}

type Run = fn(&Table, &Path) -> Value;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dump = args.iter().any(|a| a == "--dump");
    let suite = PathBuf::from(args.iter().find(|a| !a.starts_with("--")).map_or("../../tests", |s| s.as_str()));
    let kinds: [(&str, Run); 5] = [
        ("cases", file_results),
        ("packs", pack_results),
        ("convert", convert_results),
        ("passes", pass_results),
        ("updates", update_results),
    ];
    let mut results = Table::new();
    let mut total = 0;
    for (kind, run) in kinds {
        let folder = suite.join(kind);
        let mut paths: Vec<PathBuf> = std::fs::read_dir(&folder)
            .unwrap_or_else(|e| panic!("{}: {}", folder.display(), e))
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "toml"))
            .collect();
        paths.sort();
        for path in paths {
            let text = std::fs::read_to_string(&path).unwrap();
            let case = mncf::toml::parse(&text).unwrap_or_else(|e| panic!("{}: {}", path.display(), e.0));
            let name = format!("{}/{}", kind, path.file_stem().unwrap().to_string_lossy());
            results.insert(name, run(&case, &folder));
            total += 1;
        }
    }
    if dump {
        let mut out = String::new();
        json(&Value::Table(results), 0, &mut out);
        println!("{}", out);
    }
    println!("conformance: {} cases run", total);
}
