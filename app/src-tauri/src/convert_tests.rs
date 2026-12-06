//! Each source kind through inspect, run_job, save and back, on made-up files: made-up title and build IDs, code
//! that is random words, and cheats that write into it.

use super::*;

const GAME: &str = "0100000000ABC000";
// made-up build IDs; one starting with 01 would read as a title ID in a path
const BUILD: &str = "A1B2C3D4E5F60718";
const BUILD2: &str = "1122334455667788";
const MOVZ_W0_99: u32 = 0x5280_0C60;
const NOP: u32 = 0xD503_201F;

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!(
            "mistel-convert-test-{}-{}",
            tag,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
    fn put(&self, rel: &str, data: &[u8]) -> PathBuf {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, data).unwrap();
        p
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 4 KiB of code words that do not repeat, so every place has a unique pattern.
fn code(seed: u32) -> Vec<u8> {
    let mut x = seed;
    (0..0x400)
        .flat_map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            // a load or a store, so every word is an instruction
            (0xB940_0000u32 | (x >> 12) & 0x3F_FFFF).to_le_bytes()
        })
        .collect()
}

fn word_at(code: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(code[off..off + 4].try_into().unwrap())
}

/// A made-up NSO with an uncompressed text segment of this code.
fn nso(build_id: &str, code: &[u8]) -> Vec<u8> {
    let mut nso = vec![0u8; 0x100];
    nso[..4].copy_from_slice(b"NSO0");
    let size = code.len() as u32;
    nso[0x10..0x14].copy_from_slice(&0x100u32.to_le_bytes());
    nso[0x18..0x1C].copy_from_slice(&size.to_le_bytes());
    for h in [0x20usize, 0x30] {
        nso[h..h + 4].copy_from_slice(&(0x100 + size).to_le_bytes());
        nso[h + 4..h + 8].copy_from_slice(&size.to_le_bytes());
    }
    for (i, b) in (0..8)
        .map(|i| u8::from_str_radix(&build_id[2 * i..2 * i + 2], 16).unwrap())
        .enumerate()
    {
        nso[0x40 + i] = b;
    }
    nso.extend_from_slice(code);
    nso
}

/// A dump folder `<tmp>/dumps/<game>/<build>/exefs/main`.
fn dump(t: &Tmp, build_id: &str, code: &[u8]) -> PathBuf {
    t.put(
        &format!("dumps/{}/{}/exefs/main", GAME, build_id),
        &nso(build_id, code),
    )
    .parent()
    .unwrap()
    .to_path_buf()
}

fn cheats(code: &[u8]) -> String {
    format!(
        "[Cheats by Ann on example forum]\n\n\
         [--SectionStart:Made up--]\n\
         {{Master code}}\n04100000 00000010 00000001\n\n\
         [Money never runs out]\n04000000 00000200 {:08X}\n\n\
         [Jump again]\n04000000 00000300 {:08X}\n\n\
         [Heap value]\n04100000 00000040 0000270F\n\n\
         [Moon jump on L]\n80000040\n04000000 00000400 {:08X}\n04100000 00000044 00000001\n20000000\n\n\
         [Debug off]\n04000000 00000500 {:08X}\n\n\
         [--SectionEnd:Made up--]\n",
        MOVZ_W0_99,
        NOP,
        NOP,
        word_at(code, 0x500)
    )
}

fn job(sources: Vec<JobSource>) -> Job {
    Job {
        id: 1,
        sources,
        game_id: GAME.into(),
        name: Some("Lumen drift".into()),
        origin: Some("made-up.zip".into()),
        author: Some("Mine".into()),
        values: true,
        asm: true,
        exclude: true,
    }
}

fn source(f: &SourceFile, dump: Option<&PathBuf>) -> JobSource {
    JobSource {
        file: f.clone(),
        build_id: None,
        version: f.version.clone(),
        dump: dump.cloned(),
        module: None,
    }
}

fn outcome<'a>(r: &'a JobResult, name: &str, build: &str) -> &'a CheatRow {
    r.cheats
        .iter()
        .find(|c| c.name == name && c.build == build)
        .unwrap_or_else(|| panic!("{} {}", name, build))
}

fn run(j: &Job) -> JobResult {
    run_job(j, &Cancel::new(), &|_, _| {}).unwrap()
}

#[test]
fn a_folder_names_each_cheat_file_its_build_game_and_version() {
    let t = Tmp::new("folder");
    let c = code(1);
    t.put(
        &format!(
            "drop/Lumen 1.0.2/atmosphere/contents/{}/cheats/{}.txt",
            GAME, BUILD
        ),
        cheats(&c).as_bytes(),
    );
    t.put(
        "drop/readme.txt",
        b"Copy the atmosphere folder to the SD card.\n",
    );
    t.put("drop/notes.md", b"# notes\n");
    t.put(
        &format!("drop/broken/{}.txt", BUILD2),
        b"Only words, no code.\n",
    );
    let found = inspect_one(&t.0.join("drop"));
    assert_eq!(found.container, "folder");
    assert_eq!(found.sources.len(), 1, "{:?}", found);
    let s = &found.sources[0];
    assert_eq!(s.kind, Kind::Atmosphere);
    assert_eq!(s.build_id.as_deref(), Some(BUILD));
    assert_eq!(s.game_id.as_deref(), Some(GAME));
    assert_eq!(s.count, 6);
    assert_eq!(s.sections, 1);
    assert!(s.name.starts_with("drop/Lumen 1.0.2/atmosphere/"));
    assert_eq!(
        found.skipped,
        vec![Skipped {
            name: format!("drop/broken/{}.txt", BUILD2),
            why: "no cheat code in it".into()
        }]
    );
    assert_eq!(found.others, 2);
}

#[test]
fn a_lone_file_takes_its_version_from_its_name() {
    let t = Tmp::new("lone");
    let p = t.put("lumen-drift 1.0.2.txt", cheats(&code(1)).as_bytes());
    let found = inspect_one(&p);
    assert_eq!(found.container, "file");
    let s = &found.sources[0];
    assert_eq!(
        (s.version.as_deref(), s.build_id.as_deref()),
        (Some("1.0.2"), None)
    );
    assert!(inspect_one(&t.0.join("missing.txt")).error.is_some());
    let readme = t.put("readme.txt", b"nothing here\n");
    assert_eq!(
        inspect_one(&readme).error.as_deref(),
        Some("Not a cheat file Mistel reads")
    );
}

#[test]
fn versions_in_names() {
    assert_eq!(
        version_in("lumen-drift 1.0.2.txt").as_deref(),
        Some("1.0.2")
    );
    assert_eq!(version_in("Lumen v1.10").as_deref(), Some("1.10"));
    assert_eq!(version_in("0123456789ABCDEF").as_deref(), None);
    assert_eq!(version_in("cheats 2024").as_deref(), None);
    assert_eq!(version_in("x1.2").as_deref(), None);
}

#[test]
fn atmosphere_without_game_code_keeps_what_it_cannot_check() {
    let t = Tmp::new("nocode");
    let c = code(1);
    let p = t.put(&format!("{}.txt", BUILD), cheats(&c).as_bytes());
    let f = &inspect_one(&p).sources[0];
    let r = run(&job(vec![source(f, None)]));
    let key = BUILD;
    assert_eq!(outcome(&r, "Money never runs out", key).outcome, "raw");
    assert_eq!(outcome(&r, "Heap value", key).outcome, "build");
    assert_eq!(
        outcome(&r, "Heap value", key).why,
        format!("Writes into heap+0x40, offset for {}", key)
    );
    assert_eq!(r.authors, vec!["Ann (example forum)".to_string()]);
    assert_eq!(r.builds[0].checked, None);
    assert_eq!(r.builds[0].sources, vec![0]);
    assert!(r.text.contains("group = \"Made up\""));
    mncf::load(r.text.as_bytes(), None).unwrap();
}

#[test]
fn atmosphere_with_game_code_finds_patterns_values_and_instructions() {
    let t = Tmp::new("code");
    let c = code(1);
    let d = dump(&t, BUILD, &c);
    t.put(
        &format!("dumps/{}/{}/exefs/main.changed.tsv", GAME, BUILD),
        b"# made up\n300\t4\n",
    );
    let p = t.put(&format!("{}.txt", BUILD), cheats(&c).as_bytes());
    let mut f = inspect_one(&p).sources[0].clone();
    f.version = Some("1.0.2".into());
    let r = run(&job(vec![source(&f, Some(&d))]));
    let money = outcome(&r, "Money never runs out", "1.0.2");
    assert_eq!(money.outcome, "pattern");
    assert!(
        money.why.starts_with("4-byte pattern in main"),
        "{}",
        money.why
    );
    assert!(
        money.why.contains("movz became a value 0 to 65535"),
        "{}",
        money.why
    );
    // the place the emulator rewrote gives no original bytes, so the cheat stays as written
    let jump = outcome(&r, "Jump again", "1.0.2");
    assert_eq!(jump.outcome, "raw");
    assert_eq!(jump.why, "No original bytes for every byte it writes");
    assert_eq!(outcome(&r, "Moon jump on L", "1.0.2").outcome, "raw");
    assert_eq!(outcome(&r, "Debug off", "1.0.2").outcome, "restore");
    assert_eq!(r.builds[0].checked.as_deref(), Some(BUILD));
    assert_eq!(r.builds[0].excluded, 1);
    assert!(r.text.contains("asm = { expect = \"ldr"), "{}", r.text);
    assert_eq!(r.authors, vec!["Ann (example forum)".to_string()]);
    let mut plain = job(vec![source(&f, Some(&d))]);
    plain.values = false;
    plain.asm = false;
    plain.exclude = false;
    let r = run(&plain);
    assert!(!r.text.contains("asm =") && !r.text.contains("encode ="));
    assert_eq!(outcome(&r, "Jump again", "1.0.2").outcome, "pattern");
}

#[test]
fn two_builds_of_one_game_become_one_file() {
    let t = Tmp::new("merge");
    let (c1, c2) = (code(1), code(1));
    let a = t.put(&format!("a/{}.txt", BUILD), cheats(&c1).as_bytes());
    let b = t.put(&format!("b/{}.txt", BUILD2), cheats(&c2).as_bytes());
    let d1 = dump(&t, BUILD, &c1);
    let d2 = dump(&t, BUILD2, &c2);
    let mut s1 = source(&inspect_one(&a).sources[0], Some(&d1));
    let mut s2 = source(&inspect_one(&b).sources[0], Some(&d2));
    s1.version = Some("1.0.2".into());
    s2.version = Some("1.0.0".into());
    let r = run(&job(vec![s1, s2]));
    assert_eq!(
        r.builds
            .iter()
            .map(|b| (b.key.as_str(), b.sources.clone()))
            .collect::<Vec<_>>(),
        vec![("1.0.2", vec![0]), ("1.0.0", vec![1])]
    );
    let f = mncf::load(r.text.as_bytes(), None).unwrap();
    assert_eq!(f.builds.len(), 2);
    // the same cheat in both builds is one cheat of the file
    assert_eq!(
        f.cheats
            .iter()
            .filter(|c| c.name.as_deref() == Some("Money never runs out"))
            .count(),
        1
    );
    assert_eq!(r.cheats.iter().filter(|c| c.build == "1.0.0").count(), 6);
}

#[test]
fn an_atmosphere_file_without_its_build_takes_the_dumps() {
    let t = Tmp::new("nobuild");
    let c = code(1);
    let d = dump(&t, BUILD, &c);
    let p = t.put("lumen 1.0.2.txt", cheats(&c).as_bytes());
    let f = inspect_one(&p).sources[0].clone();
    let mut s = source(&f, None);
    assert_eq!(
        run_job(&job(vec![s.clone()]), &Cancel::new(), &|_, _| {})
            .unwrap_err()
            .code,
        "source"
    );
    s.dump = Some(d);
    s.build_id = Some(BUILD.into());
    let r = run(&job(vec![s]));
    assert_eq!(r.builds[0].build_id.as_deref(), Some(BUILD));
    assert_eq!(r.builds[0].key, "1.0.2");
}

fn ips(records: &[(u32, &[u8])]) -> Vec<u8> {
    let mut out = b"PATCH".to_vec();
    for (off, data) in records {
        out.extend_from_slice(&off.to_be_bytes()[1..]);
        out.extend_from_slice(&(data.len() as u16).to_be_bytes());
        out.extend_from_slice(data);
    }
    out.extend_from_slice(b"EOF");
    out
}

fn ips32(records: &[(u32, &[u8])]) -> Vec<u8> {
    let mut out = b"IPS32".to_vec();
    for (off, data) in records {
        out.extend_from_slice(&off.to_be_bytes());
        out.extend_from_slice(&(data.len() as u16).to_be_bytes());
        out.extend_from_slice(data);
    }
    out.extend_from_slice(b"EEOF");
    out
}

#[test]
fn patch_files_need_the_module_they_patch() {
    let t = Tmp::new("ips");
    let c = code(2);
    let d = dump(&t, BUILD, &c);
    t.put(
        &format!("drop/exefs_patches/Made up/{}.ips", BUILD),
        &ips(&[(0x300, &NOP.to_le_bytes())]),
    );
    t.put(
        &format!("drop32/exefs_patches/Wide/{}.ips", BUILD),
        &ips32(&[(0x400, &NOP.to_le_bytes())]),
    );
    let text = format!(
        "@nsobid-{}\n# Made up patches by Ann\n// Skip the intro\n@enabled\n00000600 {:08X}\n// Faster\n@disabled\n00000700 1F2003D5\n@stop\n",
        BUILD,
        MOVZ_W0_99.swap_bytes()
    );
    let p = t.put("made up.pchtxt", text.as_bytes());
    let fa = inspect_one(&t.0.join("drop")).sources[0].clone();
    let fb = inspect_one(&t.0.join("drop32")).sources[0].clone();
    let fp = inspect_one(&p).sources[0].clone();
    assert_eq!(
        (fa.kind, fa.build_id.as_deref(), fa.count),
        (Kind::Ips, Some(BUILD), 1)
    );
    assert_eq!(fb.kind, Kind::Ips32);
    assert_eq!(
        (fp.kind, fp.build_id.as_deref(), fp.count),
        (Kind::Pchtxt, Some(BUILD), 2)
    );

    let err = run_job(&job(vec![source(&fa, None)]), &Cancel::new(), &|_, _| {}).unwrap_err();
    assert_eq!(err.code, "convert");
    let r = run(&job(vec![source(&fa, Some(&d))]));
    let row = &r.cheats[0];
    assert_eq!(
        (row.name.as_str(), row.outcome.as_str()),
        ("Made up", "pattern")
    );
    assert_eq!(r.builds[0].checked.as_deref(), Some(BUILD));
    let r = run(&job(vec![source(&fb, Some(&d))]));
    assert_eq!(r.cheats[0].name, "Wide");
    let r = run(&job(vec![source(&fp, Some(&d))]));
    assert_eq!(
        r.cheats.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        vec!["Skip the intro", "Faster"]
    );
    assert!(
        r.cheats[0].why.contains("movz became a value"),
        "{}",
        r.cheats[0].why
    );
    assert!(r.text.contains("asm = {"));
}

#[test]
fn atmosphere_and_patches_make_separate_files() {
    let t = Tmp::new("mixed");
    let c = code(1);
    let a = t.put(&format!("{}.txt", BUILD), cheats(&c).as_bytes());
    let b = t.put(
        &format!("{}.ips", BUILD),
        &ips(&[(0x300, &NOP.to_le_bytes())]),
    );
    let j = job(vec![
        source(&inspect_one(&a).sources[0], None),
        source(&inspect_one(&b).sources[0], None),
    ]);
    assert_eq!(
        run_job(&j, &Cancel::new(), &|_, _| {}).unwrap_err().code,
        "error"
    );
}

#[test]
fn zips_and_packs_are_read_entry_by_entry() {
    let t = Tmp::new("zip");
    let c = code(1);
    let txt = cheats(&c);
    let entry = format!("atmosphere/contents/{}/cheats/{}.txt", GAME, BUILD);
    let zip = mncf::zip::write_stored(&[
        (entry.as_str(), txt.as_bytes()),
        ("readme.md", &b"hello"[..]),
    ]);
    let z = t.put("Lumen cheats 1.0.2.zip", &zip);
    let found = inspect_one(&z);
    assert_eq!(
        (found.container, found.sources.len(), found.others),
        ("zip", 1, 1)
    );
    let s = &found.sources[0];
    assert_eq!(s.entry.as_deref(), Some(entry.as_str()));
    assert_eq!(s.name, format!("Lumen cheats 1.0.2/{}", entry));
    assert_eq!(s.version.as_deref(), Some("1.0.2"));
    let r = run(&job(vec![source(s, None)]));
    assert_eq!(r.builds[0].key, "1.0.2");

    // a pack: each .mncf in it, read as it is
    let manifest = mistel_core::pack::Manifest {
        name: "Made up".into(),
        authors: vec![],
        about: None,
        file_version: None,
        id: None,
        url: None,
        changes: vec![],
    };
    let pack = mistel_core::pack::make_pack(
        &[("lumen.mncf".into(), r.text.clone().into_bytes())],
        &manifest,
        &[],
    )
    .unwrap();
    let p = t.put("favourites.mncp", &pack);
    let found = inspect_one(&p);
    assert_eq!((found.container, found.sources.len()), ("pack", 1));
    let s = &found.sources[0];
    assert_eq!(
        (s.kind, s.entry.as_deref(), s.game_id.as_deref()),
        (Kind::Mncf, Some("lumen.mncf"), Some(GAME))
    );
    let read = run(&job(vec![source(s, None)]));
    assert_eq!(read.text, r.text);
    assert_eq!(read.builds[0].key, "1.0.2");
    let money = read
        .cheats
        .iter()
        .find(|c| c.name == "Money never runs out")
        .unwrap();
    assert_eq!((money.outcome.as_str(), money.build.as_str()), ("raw", ""));
}

#[test]
fn an_mncf_file_is_read_as_it_stands() {
    let t = Tmp::new("mncf");
    let c = code(1);
    let d = dump(&t, BUILD, &c);
    let p = t.put(&format!("{}.txt", BUILD), cheats(&c).as_bytes());
    let mut s = source(&inspect_one(&p).sources[0], Some(&d));
    s.version = Some("1.0.2".into());
    let converted = run(&job(vec![s]));
    let m = t.put("lumen.mncf", converted.text.as_bytes());
    let f = inspect_one(&m).sources[0].clone();
    assert_eq!(
        (f.kind, f.count, f.game_id.as_deref()),
        (Kind::Mncf, 5, Some(GAME))
    );
    let r = run(&job(vec![source(&f, None)]));
    let money = r
        .cheats
        .iter()
        .find(|c| c.name == "Money never runs out")
        .unwrap();
    assert_eq!(money.outcome, "pattern");
    assert!(money.why.starts_with("4-byte pattern in main"));
    let heap = r.cheats.iter().find(|c| c.name == "Heap value").unwrap();
    assert_eq!(
        (heap.outcome.as_str(), heap.why.as_str()),
        ("build", "Writes into heap+0x40, offset for 1.0.2")
    );
    let broken = t.put("broken.mncf", b"format = \"mncf/1\"\n");
    assert_eq!(inspect_one(&broken).skipped.len(), 1);
}

#[test]
fn a_stopped_job_stops() {
    let t = Tmp::new("stop");
    let p = t.put(&format!("{}.txt", BUILD), cheats(&code(1)).as_bytes());
    let cancel = Cancel::new();
    cancel.cancel();
    let err = run_job(
        &job(vec![source(&inspect_one(&p).sources[0], None)]),
        &cancel,
        &|_, _| {},
    )
    .unwrap_err();
    assert_eq!(err, fail("stopped", "Stopped"));
}

#[test]
fn progress_counts_each_source_and_the_conversion() {
    let t = Tmp::new("progress");
    let a = t.put(&format!("{}.txt", BUILD), cheats(&code(1)).as_bytes());
    let b = t.put(&format!("{}.txt", BUILD2), cheats(&code(1)).as_bytes());
    let seen = Mutex::new(Vec::new());
    let j = job(vec![
        source(&inspect_one(&a).sources[0], None),
        source(&inspect_one(&b).sources[0], None),
    ]);
    run_job(&j, &Cancel::new(), &|d, n| {
        seen.lock().unwrap().push((d, n))
    })
    .unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![(1, 3), (2, 3), (3, 3)]);
}

#[test]
fn save_never_replaces_another_file() {
    let t = Tmp::new("save");
    let beside = t.put("lumen.txt", b"x");
    let req = |text: &str, name: &str| SaveRequest {
        text: text.into(),
        beside: Some(beside.clone()),
        folder: None,
        name: name.into(),
    };
    let first = save(&req("one\n", "Lumen: drift?")).unwrap();
    assert_eq!(
        (file_name(&first.path).as_str(), first.written),
        ("Lumen drift.mncf", true)
    );
    let again = save(&req("one\n", "Lumen: drift?")).unwrap();
    assert_eq!(
        (again.path.clone(), again.written),
        (first.path.clone(), false)
    );
    let other = save(&req("two\n", "Lumen: drift?")).unwrap();
    assert_eq!(file_name(&other.path), "Lumen drift (2).mncf");
    assert_eq!(std::fs::read_to_string(&first.path).unwrap(), "one\n");
    assert_eq!(clean_name(" ..\\..// "), "cheats");
    let folder = SaveRequest {
        text: "x".into(),
        beside: None,
        folder: Some(t.0.join("nope")),
        name: "a".into(),
    };
    assert_eq!(save(&folder).unwrap_err().code, "error");
}

#[test]
fn back_to_atmosphere_writes_the_same_code() {
    let t = Tmp::new("back");
    let c = code(1);
    let d = dump(&t, BUILD, &c);
    let p = t.put(&format!("src/{}.txt", BUILD), cheats(&c).as_bytes());
    let mut s = source(&inspect_one(&p).sources[0], Some(&d));
    s.version = Some("1.0.2".into());
    let r = run(&job(vec![s.clone()]));
    let out = t.0.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let req = |replace| BackRequest {
        text: r.text.clone(),
        folder: out.clone(),
        dumps: vec![("1.0.2".into(), d.clone())],
        sources: vec![s.clone()],
        replace,
    };
    let b = back(&req(false)).unwrap();
    assert!(b.conflicts.is_empty());
    let row = &b.rows[0];
    assert_eq!(row.name.as_deref(), Some(format!("{}.txt", BUILD).as_str()));
    assert_eq!((row.written, row.same, row.differ.len()), (5, Some(5), 0));
    // the entry that only put back the original code is not written back
    assert_eq!(row.missing, vec!["Debug off".to_string()]);
    // a file of that name with other text is not replaced unasked
    std::fs::write(out.join(format!("{}.txt", BUILD)), "[Other]\n").unwrap();
    let b = back(&req(false)).unwrap();
    assert_eq!(
        (b.rows.len(), b.conflicts.clone()),
        (0, vec![format!("{}.txt", BUILD)])
    );
    assert_eq!(
        std::fs::read_to_string(out.join(format!("{}.txt", BUILD))).unwrap(),
        "[Other]\n"
    );
    let b = back(&req(true)).unwrap();
    assert_eq!(b.rows[0].same, Some(5));
}

#[test]
fn dumps_name_every_module_and_the_rewritten_list() {
    let t = Tmp::new("dumps");
    let d = dump(&t, BUILD, &code(1));
    std::fs::write(d.join("subsdk0"), nso(BUILD2, &code(3))).unwrap();
    std::fs::write(d.join("main.changed.tsv"), "100\t4\n").unwrap();
    let found = find_dumps(&[t.0.join("dumps")]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].game_id.as_deref(), Some(GAME));
    assert!(found[0].changed);
    let ids: Vec<(&str, &str)> = found[0]
        .modules
        .iter()
        .map(|m| (m.name.as_str(), m.build_id.as_str()))
        .collect();
    assert_eq!(ids, vec![("main", BUILD), ("subsdk0", BUILD2)]);
    assert_eq!(load_module(&d, "../main", false).unwrap_err().code, "error");
}

#[test]
fn back_compares_with_the_source_before_it_replaces_it() {
    // the source is the <build ID>.txt in the folder written to: the comparison must see it as it was
    let t = Tmp::new("back-same-folder");
    let c = code(1);
    let d = dump(&t, BUILD, &c);
    let p = t.put(&format!("sd/{}.txt", BUILD), cheats(&c).as_bytes());
    let mut s = source(&inspect_one(&p).sources[0], Some(&d));
    s.version = Some("1.0.2".into());
    let r = run(&job(vec![s.clone()]));
    let b = back(&BackRequest {
        text: r.text.clone(),
        folder: t.0.join("sd"),
        dumps: vec![("1.0.2".into(), d.clone())],
        sources: vec![s],
        replace: true,
    })
    .unwrap();
    let row = &b.rows[0];
    assert_eq!(row.error, None);
    // against the file it had just written, nothing was ever missing
    assert_eq!(row.missing, vec!["Debug off".to_string()]);
    assert!(!std::fs::read_to_string(&p).unwrap().contains("[Debug off]"));
}

#[test]
fn back_goes_on_when_a_source_does_not_read() {
    let t = Tmp::new("back-missing");
    let (c1, c2) = (code(1), code(1));
    let a = t.put(&format!("a/{}.txt", BUILD), cheats(&c1).as_bytes());
    let b = t.put(&format!("b/{}.txt", BUILD2), cheats(&c2).as_bytes());
    let mut s1 = source(&inspect_one(&a).sources[0], None);
    let mut s2 = source(&inspect_one(&b).sources[0], None);
    s1.version = Some("1.0.2".into());
    s2.version = Some("1.0.0".into());
    let r = run(&job(vec![s1.clone(), s2.clone()]));
    std::fs::remove_file(&b).unwrap();
    let out = t.0.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let back = back(&BackRequest {
        text: r.text,
        folder: out.clone(),
        dumps: vec![],
        sources: vec![s1, s2],
        replace: false,
    })
    .unwrap();
    assert_eq!(back.rows.len(), 2);
    assert!(
        back.rows.iter().all(|row| row.path.is_some()),
        "both files are written"
    );
    assert_eq!(back.rows[0].error, None);
    assert!(back.rows[1]
        .error
        .as_deref()
        .is_some_and(|e| e.starts_with("not compared with its source")));
    assert!(out.join(format!("{}.txt", BUILD2)).is_file());
}

#[test]
fn a_job_reads_each_archive_once() {
    let t = Tmp::new("reader");
    let txt = cheats(&code(1));
    let e1 = format!("atmosphere/contents/{}/cheats/{}.txt", GAME, BUILD);
    let e2 = format!("atmosphere/contents/{}/cheats/{}.txt", GAME, BUILD2);
    let z = t.put(
        "two.zip",
        &mncf::zip::write_stored(&[(e1.as_str(), txt.as_bytes()), (e2.as_str(), txt.as_bytes())]),
    );
    let found = inspect_one(&z);
    assert_eq!(found.sources.len(), 2);
    let mut reader = Reader::new();
    for s in &found.sources {
        assert_eq!(reader.read(s).unwrap(), txt.as_bytes());
    }
    // the file read once, and its central directory parsed once, not again for the second entry
    assert_eq!(reader.opened, 1);
    assert_eq!(reader.parsed, 1);
    assert_eq!(reader.left, READ_BUDGET - 2 * txt.len() as u64);
}

/// The ZIP with its central directory written `copies` times: every entry repeated, pointing at the same data.
fn repeat_directory(zip: &[u8], copies: usize) -> Vec<u8> {
    let end = zip.len() - 22;
    let count = u16::from_le_bytes([zip[end + 10], zip[end + 11]]) as usize;
    let size = u32::from_le_bytes(zip[end + 12..end + 16].try_into().unwrap()) as usize;
    let offset = u32::from_le_bytes(zip[end + 16..end + 20].try_into().unwrap()) as usize;
    let mut out = zip[..offset].to_vec();
    for _ in 0..copies {
        out.extend_from_slice(&zip[offset..offset + size]);
    }
    let mut rec = zip[end..].to_vec();
    rec[8..10].copy_from_slice(&((count * copies) as u16).to_le_bytes());
    rec[10..12].copy_from_slice(&((count * copies) as u16).to_le_bytes());
    rec[12..16].copy_from_slice(&((size * copies) as u32).to_le_bytes());
    out.extend_from_slice(&rec);
    out
}

#[test]
fn a_zip_whose_entries_share_one_place_is_refused() {
    let t = Tmp::new("zip-bomb");
    let txt = cheats(&code(1));
    let entry = format!("{}.txt", BUILD);
    let zip = mncf::zip::write_stored(&[(entry.as_str(), txt.as_bytes())]);
    // the format library reads such entries as Python does: the same data again for each
    let bomb = repeat_directory(&zip, 3);
    assert_eq!(mncf::zip::Archive::open(&bomb).unwrap().entries.len(), 3);
    let found = inspect_one(&t.put("bomb.zip", &bomb));
    assert!(found.sources.is_empty(), "{:?}", found.sources);
    assert!(
        found.skipped[0].why.contains("share one place"),
        "{:?}",
        found.skipped
    );
}

#[test]
fn a_zip_of_too_many_entries_is_refused() {
    let t = Tmp::new("zip-many");
    let names: Vec<String> = (0..=MAX_ENTRIES).map(|k| format!("{}.md", k)).collect();
    let entries: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"x"[..])).collect();
    let found = inspect_one(&t.put("many.zip", &mncf::zip::write_stored(&entries)));
    assert_eq!(found.others, 0);
    assert!(
        found.skipped[0].why.contains("entries"),
        "{:?}",
        found.skipped
    );
}

#[test]
fn a_dropped_thing_is_read_up_to_its_budget() {
    let t = Tmp::new("budget");
    let txt = cheats(&code(1));
    for k in 0..5 {
        t.put(&format!("drop/{:02}/{}.txt", k, BUILD), txt.as_bytes());
    }
    let found = inspect_bounded(&t.0.join("drop"), 2 * txt.len() as u64 + 10, LIMITS);
    assert_eq!(found.sources.len(), 2);
    assert!(
        found.skipped.last().unwrap().why.contains("reads at most"),
        "{:?}",
        found.skipped
    );
    // and so is a ZIP, by the sizes its entries claim
    let e: Vec<String> = (0..5).map(|k| format!("{:02}/{}.txt", k, BUILD)).collect();
    let entries: Vec<(&str, &[u8])> = e.iter().map(|n| (n.as_str(), txt.as_bytes())).collect();
    let z = t.put("five.zip", &mncf::zip::write_stored(&entries));
    assert_eq!(
        inspect_bounded(&z, 3 * txt.len() as u64, LIMITS)
            .sources
            .len(),
        3
    );
}

#[test]
fn a_folder_walk_stops_at_its_folder_limit() {
    let t = Tmp::new("dirs");
    for k in 0..6 {
        t.put(
            &format!("drop/{:02}/{}.txt", k, BUILD),
            cheats(&code(1)).as_bytes(),
        );
    }
    let found = inspect_bounded(
        &t.0.join("drop"),
        READ_BUDGET,
        Limits {
            dirs: 4,
            files: MAX_FILES,
        },
    );
    // the dropped folder and three below it
    assert_eq!(found.sources.len(), 3);
    assert!(
        found
            .skipped
            .iter()
            .any(|s| s.why.contains("more than 4 folders")),
        "{:?}",
        found.skipped
    );
}

#[test]
fn a_folder_walk_names_the_files_past_its_limit() {
    let t = Tmp::new("files");
    for k in 0..5 {
        t.put(
            &format!("drop/{:02}-{}.txt", k, BUILD),
            cheats(&code(1)).as_bytes(),
        );
    }
    let limits = Limits {
        dirs: MAX_DIRS,
        files: 2,
    };
    let found = inspect_bounded(&t.0.join("drop"), READ_BUDGET, limits);
    assert_eq!(found.sources.len(), 2);
    assert!(
        found
            .skipped
            .iter()
            .any(|s| s.why == "more than 2 files: the rest was not looked at"),
        "{:?}",
        found.skipped
    );
}

#[test]
fn a_big_folder_is_read_only_as_far_as_the_limits_allow() {
    let t = Tmp::new("big-folder");
    for k in 0..5 {
        t.put(
            &format!("drop/{:02}-{}.txt", k, BUILD),
            cheats(&code(1)).as_bytes(),
        );
    }
    // room for two files and no folder: three entries are read, the third only to know there is more
    let found = inspect_bounded(&t.0.join("drop"), READ_BUDGET, Limits { dirs: 1, files: 2 });
    assert_eq!(found.sources.len(), 2);
    assert!(
        found
            .skipped
            .iter()
            .any(|s| s.why.starts_with("holds more than Mistel looks at")),
        "{:?}",
        found.skipped
    );
}

#[test]
fn one_budget_holds_for_everything_dropped_at_once() {
    let t = Tmp::new("budget-all");
    let txt = cheats(&code(1));
    for (dir, k) in [("a", 0), ("a", 1), ("b", 2), ("b", 3)] {
        t.put(&format!("{}/{:02}/{}.txt", dir, k, BUILD), txt.as_bytes());
    }
    let paths = [t.0.join("a"), t.0.join("b")];
    let found = inspect_all(&paths, 3 * txt.len() as u64, LIMITS);
    assert_eq!(
        found.iter().map(|f| f.sources.len()).collect::<Vec<_>>(),
        vec![2, 1]
    );
    assert!(
        found[1]
            .skipped
            .iter()
            .any(|s| s.why.contains("of what is dropped at once")),
        "{:?}",
        found[1].skipped
    );
}
