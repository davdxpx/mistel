//! Tests of the Port commands, with made-up mains: code of 64-bit ADDs that never repeat (a RET after every 63), an
//! ADRP and LDR that load a pointer from main's data, and a new build whose code and data moved by whole pages.

use super::*;

const GAME: &str = "0100000000ABC000";
const OLD_ID: &str = "0123456789ABCDEF";
const NEW_ID: &str = "FEDCBA9876543210";
const OTHER_ID: &str = "1111111111111111";

/// Where things lie in the old main: code at 0, read-only data at 0x2000, data at 0x3000.
const MOVES: usize = 0x400;
const FIXED: usize = 0x600;
const PATTERN: usize = 0x800;
const LOADS: usize = 0x300;
const POINTER: usize = 0x31A8;
const POOL: usize = 0x4800;
/// How far the new build moved code and data.
const CODE_SHIFT: usize = 0x1000;
const DATA_SHIFT: usize = 0x2000;

fn words(seed: u32, n: usize) -> Vec<u32> {
    let mut s = seed;
    (0..n)
        .map(|i| {
            if i % 64 == 63 {
                return 0xD65F_03C0; // ret
            }
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let r = s >> 8;
            0x8B00_0000
                | ((r & 0x1F) << 16)
                | (((r >> 5) & 0x3F) << 10)
                | (((r >> 11) & 0x1F) << 5)
                | ((r >> 16) & 0x1F)
        })
        .collect()
}

fn adrp(rd: u32, pc: usize, target: usize) -> u32 {
    let imm = ((target >> 12) as i64 - (pc >> 12) as i64) as u32 & 0x1F_FFFF;
    0x9000_0000 | ((imm & 3) << 29) | ((imm >> 2) << 5) | rd
}

fn ldr64(rt: u32, rn: u32, off: usize) -> u32 {
    0xF940_0000 | (((off / 8) as u32) << 10) | (rn << 5) | rt
}

fn bytes(ws: &[u32]) -> Vec<u8> {
    ws.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// An NSO file with uncompressed segments at page-aligned memory offsets.
fn nso(text: &[u8], ro: &[u8], data: &[u8], build_id: &str) -> Vec<u8> {
    let page = |n: usize| (n + 0xFFF) & !0xFFF;
    let mems = [0, page(text.len()), page(text.len()) + page(ro.len())];
    let mut head = vec![0u8; 0x100];
    head[..4].copy_from_slice(b"NSO0");
    let mut pos = 0x100u32;
    for (i, (mem, seg)) in mems.iter().zip([text, ro, data]).enumerate() {
        let at = 0x10 + 0x10 * i;
        head[at..at + 4].copy_from_slice(&pos.to_le_bytes());
        head[at + 4..at + 8].copy_from_slice(&(*mem as u32).to_le_bytes());
        head[at + 8..at + 12].copy_from_slice(&(seg.len() as u32).to_le_bytes());
        pos += seg.len() as u32;
    }
    for (k, b) in (0..build_id.len()).step_by(2).enumerate() {
        head[0x40 + k] = u8::from_str_radix(&build_id[b..b + 2], 16).unwrap();
    }
    [head, text.to_vec(), ro.to_vec(), data.to_vec()].concat()
}

/// The old build's code, and the code of a new build that put a page of other code before it.
fn old_code() -> Vec<u32> {
    let mut ws = words(1, 0x2000 / 4);
    ws[LOADS / 4] = adrp(8, LOADS, POINTER);
    ws[LOADS / 4 + 1] = ldr64(9, 8, POINTER & 0xFFF);
    ws
}

fn new_code() -> Vec<u32> {
    let mut ws = words(2, CODE_SHIFT / 4);
    let mut old = old_code();
    old[LOADS / 4] = adrp(8, LOADS + CODE_SHIFT, POINTER + DATA_SHIFT);
    ws.extend(old);
    ws
}

fn ro() -> Vec<u8> {
    (0..0x1000u32).map(|i| (i * 7 % 251) as u8).collect()
}

fn old_main(id: &str) -> Vec<u8> {
    nso(&bytes(&old_code()), &ro(), &vec![0u8; 0x2000], id)
}

fn new_main() -> Vec<u8> {
    nso(&bytes(&new_code()), &ro(), &vec![0u8; 0x3000], NEW_ID)
}

/// The new build with the instruction a cheat expects changed and the code around it as it was.
fn changed_main() -> Vec<u8> {
    let mut ws = new_code();
    ws[(MOVES + CODE_SHIFT) / 4] = 0x8B03_0041; // add x1, x2, x3
    nso(&bytes(&ws), &ro(), &vec![0u8; 0x3000], NEW_ID)
}

fn hexs(b: &[u8]) -> String {
    b.iter()
        .map(|x| format!("{:02X}", x))
        .collect::<Vec<_>>()
        .join(" ")
}

fn file() -> String {
    let code = bytes(&old_code());
    format!(
        r#"format = "mncf/1"
name = "Port example"

[game]
platform = "switch"
id = "{GAME}"
name = "Made-up game"

[builds."1.0.0"]
modules = {{ main = "{OLD_ID}" }}

[[cheat]]
id = "moves"
name = "Moves"

  [[cheat.patch]]
  at = {{ module = "main", offsets = {{ "1.0.0" = {MOVES:#x} }} }}
  expect = "{moves}"
  bytes = "1F 20 03 D5"

[[cheat]]
id = "pattern"
name = "By pattern"

  [[cheat.patch]]
  at = {{ module = "main", find = "{pattern}" }}
  expect = "{pattern_expect}"
  bytes = "1F 20 03 D5"

[[cheat]]
id = "pointer"
name = "Through a pointer"
group = "Items"

  [[cheat.write]]
  at = {{ module = "main", offsets = {{ "1.0.0" = {POINTER:#x} }}, path = [0x18] }}
  type = "u32"
  value = 99

[[cheat]]
id = "pool"
name = "In a pool"

  [[cheat.write]]
  at = {{ module = "main", offsets = {{ "1.0.0" = {POOL:#x} }} }}
  type = "u32"
  value = 1

[[cheat]]
id = "fixed"
name = "Fixed offset"

  [[cheat.patch]]
  at = {{ module = "main", offset = {FIXED:#x} }}
  expect = "{fixed}"
  bytes = "1F 20 03 D5"
"#,
        moves = hexs(&code[MOVES..MOVES + 4]),
        pattern = hexs(&code[PATTERN..PATTERN + 16]),
        pattern_expect = hexs(&code[PATTERN..PATTERN + 4]),
        fixed = hexs(&code[FIXED..FIXED + 4]),
    )
}

/// A new, empty folder of its own, with spaces and letters beyond ASCII in its name.
fn folder(name: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!(
        "mistel-port {} ü 字 #{} ({})",
        name,
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A folder with the cheat file and three dumps: old (exefs/main), new and changed (main in the folder).
fn setup(name: &str) -> PathBuf {
    let d = folder(name);
    std::fs::write(d.join("lumen drift; copy & more.mncf"), file()).unwrap();
    for (dir, data) in [
        ("old/exefs", old_main(OLD_ID)),
        ("new", new_main()),
        ("changed", changed_main()),
        ("other", old_main(OTHER_ID)),
    ] {
        std::fs::create_dir_all(d.join(dir)).unwrap();
        std::fs::write(d.join(dir).join("main"), data).unwrap();
    }
    d
}

fn source(d: &Path) -> Source {
    Source {
        path: d.join("lumen drift; copy & more.mncf"),
        in_pack: None,
    }
}

fn request(d: &Path, new: &str) -> RunRequest {
    RunRequest {
        run: "t1".into(),
        source: source(d),
        old: d.join("old"),
        new: d.join(new),
        from: None,
        version: Some("1.1.0".into()),
        attempt: 0,
    }
}

fn quiet(_: &'static str, _: usize, _: usize) {}

fn files_in(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn a_port_finds_places_in_code_by_pattern_and_in_data() {
    let d = setup("kinds");
    let stages = Mutex::new(vec![]);
    let (v, fin) = run(
        &request(&d, "new"),
        &|s, done, total| stages.lock().unwrap().push((s, done, total)),
        &Cancel::new(),
    )
    .unwrap();
    assert_eq!(
        v.old,
        Side {
            key: "1.0.0".into(),
            version: "1.0.0".into(),
            build_id: OLD_ID.into()
        }
    );
    assert_eq!(
        v.new,
        Side {
            key: "1.1.0".into(),
            version: "1.1.0".into(),
            build_id: NEW_ID.into()
        }
    );
    assert!(v.added && !v.signed);
    assert_eq!(v.file, "lumen drift; copy & more.mncf");
    let outcomes: Vec<&str> = v.cheats.iter().map(|c| c.outcome.as_str()).collect();
    assert_eq!(
        outcomes,
        ["ported", "fits", "ported", "data-unused", "ported"]
    );
    let by: Vec<&str> = v
        .cheats
        .iter()
        .map(|c| c.places[0].how.by.as_str())
        .collect();
    assert_eq!(by, ["code", "pattern", "uses", "", "code"]);
    let changes: Vec<bool> = v.cheats.iter().map(|c| c.changes).collect();
    assert_eq!(changes, [true, false, true, false, true]);
    assert_eq!(
        (v.before, v.fit, v.total),
        (1, 4, 5),
        "only the pattern fits before the port"
    );
    assert!(v.cheats[1].fit_before && !v.cheats[0].fit_before);
    assert_eq!(v.cheats[3].reason, "build-unknown");
    assert_eq!(v.cheats[2].group.as_deref(), Some("Items"));

    // code: two instructions before and after, the place marked, in both builds
    let moves = &v.cheats[0].places[0];
    assert_eq!(
        (moves.old.as_deref(), moves.new.as_deref()),
        (Some("0x400"), Some("0x1400"))
    );
    assert_eq!(moves.listed, "place");
    assert!(moves.how.alike.unwrap() >= 7);
    let marked: Vec<&str> = moves
        .old_listing
        .iter()
        .filter(|l| l.mark)
        .map(|l| l.addr.as_str())
        .collect();
    assert_eq!(marked, ["000400"]);
    assert_eq!(moves.new_listing.len(), 5);
    assert_eq!(moves.new_listing[2].addr, "001400");
    assert_eq!(
        moves.old_listing[2].text, moves.new_listing[2].text,
        "the same instruction"
    );
    assert_eq!(moves.old_bytes, moves.new_bytes);
    assert_eq!(moves.expect, moves.old_bytes);
    assert_eq!(moves.section.as_deref(), Some("code"));

    // a pattern's place is found in both builds for the listing
    let pattern = &v.cheats[1].places[0];
    assert_eq!(
        (pattern.old.as_deref(), pattern.new.as_deref()),
        (Some("0x800"), Some("0x1800"))
    );

    // data: the code that uses it, the load marked
    let pointer = &v.cheats[2].places[0];
    assert_eq!(
        (pointer.old.as_deref(), pointer.new.as_deref()),
        (Some("0x31A8"), Some("0x51A8"))
    );
    assert_eq!(pointer.listed, "uses");
    assert!(pointer.path);
    assert_eq!(pointer.how.via, Some(("0x300".into(), "0x1300".into())));
    assert_eq!(pointer.how.agree, Some((1, 1)));
    let load = pointer.new_listing.iter().find(|l| l.mark).unwrap();
    assert!(load.text.starts_with("ldr"), "{}", load.text);
    assert_eq!(
        pointer.old_listing[0].text, "adrp x8, 0x3000",
        "an ADRP shows its page"
    );
    assert_eq!(pointer.new_listing[0].text, "adrp x8, 0x5000");

    // no code uses the place in the pool: no listing, its bytes only
    let pool = &v.cheats[3].places[0];
    assert!(pool.listed.is_empty() && pool.new.is_none());
    assert_eq!(pool.section.as_deref(), Some("data"));

    let seen = stages.lock().unwrap();
    assert_eq!(seen.first(), Some(&("read", 0, 2)));
    assert!(seen.contains(&("places", 5, 5)));
    assert_eq!(seen.last(), Some(&("check", 1, 1)));
    assert_eq!(fin.new_key, "1.1.0");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn changed_code_is_found_and_stays_off() {
    let d = setup("changed");
    let (v, _) = run(&request(&d, "changed"), &quiet, &Cancel::new()).unwrap();
    let moves = &v.cheats[0];
    assert_eq!(moves.outcome, "changed");
    assert!(!moves.good && !moves.fit_after);
    assert_eq!(moves.places[0].how.by, "around");
    assert_eq!(moves.places[0].new.as_deref(), Some("0x1400"));
    assert_ne!(moves.places[0].old_bytes, moves.places[0].new_bytes);
    assert_eq!(moves.words, core_port::words("changed"));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn writing_takes_what_the_player_accepts_and_checks_the_file() {
    let d = setup("write");
    let (v, fin) = run(&request(&d, "new"), &quiet, &Cancel::new()).unwrap();
    let to = d.join("ported ü.mncf");
    // pointer left out, pool kept as it was
    let take = vec![true, true, false, false, true];
    let req = WriteRequest {
        run: "t1".into(),
        take,
        to: to.clone(),
        replace: false,
    };
    let w = write(&fin, &req).unwrap();
    assert_eq!((w.fit, w.total, w.taken), (3, 5, 3));
    assert_eq!((w.build.as_str(), w.version.as_str()), ("1.1.0", "1.1.0"));
    let f = mncf::load(&std::fs::read(&to).unwrap(), None).unwrap();
    assert!(f.build("1.1.0").is_some());
    let offsets = |id: &str| {
        let c = f.cheat(id).unwrap();
        c.ops[0]
            .at()
            .offsets
            .iter()
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(offsets("moves"), ["1.0.0", "1.1.0"]);
    assert_eq!(
        offsets("pointer"),
        ["1.0.0"],
        "a cheat left out keeps its places as they were"
    );
    assert_eq!(offsets("fixed"), ["1.0.0", "1.1.0"]);
    assert!(
        v.cheats.iter().all(|c| f.cheat(&c.id).is_some()),
        "every cheat keeps its id"
    );
    assert!(
        !files_in(&d).iter().any(|n| n.ends_with(".porting")),
        "no staged file stays"
    );

    // a file there is replaced only when the player said so
    let again = write(&fin, &req).unwrap_err();
    assert_eq!(again.kind(), "value");
    assert!(again.to_string().contains("there already"));
    let w = write(
        &fin,
        &WriteRequest {
            take: vec![true; 5],
            replace: true,
            ..req.clone()
        },
    )
    .unwrap();
    assert_eq!(w.fit, 4);
    // and the file on its own is replaced in place, also with the new build
    let src = source(&d).path;
    let w = write(
        &fin,
        &WriteRequest {
            to: src.clone(),
            replace: true,
            ..req.clone()
        },
    )
    .unwrap();
    assert_eq!(w.path, src);
    assert!(mncf::load(&std::fs::read(&src).unwrap(), None)
        .unwrap()
        .build("1.1.0")
        .is_some());
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn every_cheat_taken_is_the_ported_text_and_none_taken_keeps_them() {
    let d = setup("merged");
    let (_, fin) = run(&request(&d, "new"), &quiet, &Cancel::new()).unwrap();
    assert_eq!(merged(&fin, &[true; 5]).unwrap(), fin.text);
    let none = mncf::load(merged(&fin, &[false; 5]).unwrap().as_bytes(), None).unwrap();
    let orig = mncf::load(file().as_bytes(), None).unwrap();
    assert!(
        none.build("1.1.0").is_some(),
        "the new build is in the file either way"
    );
    for (a, b) in orig.cheats.iter().zip(&none.cheats) {
        assert!(
            repr_eq(
                &Value::Table(a.table.clone()),
                &Value::Table(b.table.clone())
            ),
            "{}",
            a.id
        );
    }
    assert_eq!(merged(&fin, &[true; 4]).unwrap_err().kind(), "value");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_file_in_a_pack_is_written_beside_it_never_into_it() {
    let d = setup("pack");
    let m = mistel_core::pack::Manifest {
        name: "Made-up pack".into(),
        id: Some("example.org/packs/made-up".into()),
        file_version: Some("2".into()),
        ..Default::default()
    };
    let pack =
        mistel_core::pack::make_pack(&[("games/port.mncf".into(), file().into_bytes())], &m, &[])
            .unwrap();
    let pack_path = d.join("set.mncp");
    std::fs::write(&pack_path, &pack).unwrap();
    let src = Source {
        path: pack_path.clone(),
        in_pack: Some("games/port.mncf".into()),
    };
    assert_eq!(file_facts(&src).unwrap().file, "port.mncf");
    let req = RunRequest {
        source: src,
        ..request(&d, "new")
    };
    let (v, fin) = run(&req, &quiet, &Cancel::new()).unwrap();
    assert_eq!(v.file, "port.mncf");
    let t = target(&fin).unwrap();
    assert_eq!(
        t,
        Target {
            path: d.join("port.mncf"),
            exists: false,
            in_pack: true
        }
    );
    for into in [pack_path.clone(), d.join("other.MNCP")] {
        let req = WriteRequest {
            run: "t1".into(),
            take: vec![true; 5],
            to: into,
            replace: true,
        };
        assert!(write(&fin, &req)
            .unwrap_err()
            .to_string()
            .contains("never writes into a pack"));
    }
    let w = write(
        &fin,
        &WriteRequest {
            run: "t1".into(),
            take: vec![true; 5],
            to: t.path.clone(),
            replace: false,
        },
    )
    .unwrap();
    assert_eq!(w.fit, 4);
    assert_eq!(
        std::fs::read(&pack_path).unwrap(),
        pack,
        "the pack is as it was"
    );
    assert!(target(&fin).unwrap().exists);
    // a file in a pack whose bytes are not the manifest's is refused
    let bad = Source {
        path: pack_path,
        in_pack: Some("games/none.mncf".into()),
    };
    assert!(read_source(&bad)
        .unwrap_err()
        .to_string()
        .contains("has no file"));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn odd_and_hostile_inputs_are_refused_in_words() {
    let d = setup("hostile");
    let fails = |req: &RunRequest| run(req, &quiet, &Cancel::new()).expect_err("refused");

    // a broken cheat file
    std::fs::write(d.join("broken.mncf"), "format = \"mncf/1\"\n[game\n").unwrap();
    let broken = RunRequest {
        source: Source {
            path: d.join("broken.mncf"),
            in_pack: None,
        },
        ..request(&d, "new")
    };
    assert_eq!(fails(&broken).kind(), "mncf");
    // a file that is not there
    let gone = RunRequest {
        source: Source {
            path: d.join("gone.mncf"),
            in_pack: None,
        },
        ..request(&d, "new")
    };
    assert_eq!(fails(&gone).kind(), "io");

    // a truncated dump
    std::fs::create_dir_all(d.join("cut")).unwrap();
    std::fs::write(d.join("cut/main"), &new_main()[..0x180]).unwrap();
    let e = fails(&request(&d, "cut"));
    assert_eq!(e.kind(), "module");
    assert!(e.to_string().contains("past the end"), "{e}");
    // a main larger than a port reads is refused before it is read
    assert!(read_main_within(&d.join("new"), 0x100, MAX_UNPACKED)
        .unwrap_err()
        .to_string()
        .contains("larger than"));

    // the wrong build: an old main the file has no build for
    let e = fails(&RunRequest {
        old: d.join("other"),
        ..request(&d, "new")
    });
    assert!(
        e.to_string()
            .contains("no build for the old main (build 1111111111111111)"),
        "{e}"
    );
    // or not the build the player picked
    let e = fails(&RunRequest {
        old: d.join("other"),
        from: Some("1.0.0".into()),
        ..request(&d, "new")
    });
    assert!(
        e.to_string()
            .contains("but 1.0.0 in the file is build 0123456789ABCDEF"),
        "{e}"
    );
    let e = fails(&RunRequest {
        from: Some("9.9.9".into()),
        ..request(&d, "new")
    });
    assert!(e.to_string().contains("no build 9.9.9"), "{e}");

    // the same build on both sides: one file, or two copies of it
    let e = fails(&RunRequest {
        new: d.join("old/exefs/main"),
        ..request(&d, "new")
    });
    assert!(e.to_string().contains("the same file"), "{e}");
    std::fs::create_dir_all(d.join("copy")).unwrap();
    std::fs::write(d.join("copy/main"), old_main(OLD_ID)).unwrap();
    let e = fails(&request(&d, "copy"));
    assert!(
        e.to_string()
            .contains("Both mains are build 0123456789ABCDEF"),
        "{e}"
    );

    // a new main without a build ID
    std::fs::create_dir_all(d.join("plain")).unwrap();
    std::fs::write(d.join("plain/main"), bytes(&new_code())).unwrap();
    assert_eq!(fails(&request(&d, "plain")).kind(), "port");

    // a version name the file has for another main already
    let e = fails(&RunRequest {
        version: Some("1.0.0".into()),
        ..request(&d, "new")
    });
    assert!(
        e.to_string().contains("has a build 1.0.0 for another main"),
        "{e}"
    );
    assert_eq!(files_in(&d).len(), 9, "nothing was written");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_stopped_port_ends_cancelled_and_keeps_nothing() {
    let d = setup("stop");
    let state = PortState::default();
    let st = &state;
    let stop = |stage: &'static str, done: usize, _: usize| {
        if stage == "places" && done == 1 {
            assert!(st.stop("t1"), "the port runs while it reports");
        }
    };
    let before = files_in(&d);
    assert_eq!(
        state.run(&request(&d, "new"), &stop).unwrap_err(),
        Error::Cancelled
    );
    assert_eq!(files_in(&d), before, "nothing was written");
    assert!(!state.stop("t1"), "the stopped port is gone");
    assert!(state
        .target("t1")
        .unwrap_err()
        .to_string()
        .contains("run it again"));
    // a stop before the mains are read ends there too
    let cancel = Cancel::new();
    cancel.cancel();
    assert_eq!(
        run(&request(&d, "new"), &quiet, &cancel).unwrap_err(),
        Error::Cancelled
    );
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn one_port_of_a_name_at_a_time_and_a_result_until_forgotten() {
    let d = setup("state");
    let state = PortState::default();
    let first = state.start("t1").unwrap();
    assert!(state.start("t1").is_err(), "the same run twice is refused");
    assert!(state.start("t2").is_ok(), "another tab runs its own port");
    drop(first);
    assert!(
        state.start("t1").is_ok(),
        "a run that ended without a result is gone"
    );
    let v = state.run(&request(&d, "new"), &quiet).unwrap();
    assert_eq!(v.cheats.len(), 5);
    let t = state.target("t1").unwrap();
    assert!(t.exists && !t.in_pack);
    let req = WriteRequest {
        run: "t1".into(),
        take: vec![true; 5],
        to: d.join("out.mncf"),
        replace: false,
    };
    assert_eq!(state.write(&req).unwrap().fit, 4);
    state.forget("t1");
    assert!(state
        .write(&req)
        .unwrap_err()
        .to_string()
        .contains("run it again"));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_file_changed_since_the_port_is_never_written_over() {
    let d = setup("edited");
    let (_, fin) = run(&request(&d, "new"), &quiet, &Cancel::new()).unwrap();
    let src = source(&d).path;
    let edited = file().replace("name = \"Moves\"", "name = \"Moves, edited\"");
    std::fs::write(&src, &edited).unwrap();
    let req = WriteRequest {
        run: "t1".into(),
        take: vec![true; 5],
        to: src.clone(),
        replace: true,
    };
    let e = write(&fin, &req).unwrap_err();
    assert!(
        e.to_string().contains("changed since the port read it"),
        "{e}"
    );
    assert_eq!(std::fs::read_to_string(&src).unwrap(), edited);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn main_facts_read_the_header_and_find_main_in_a_dump() {
    let d = setup("facts");
    let m = main_facts(&d.join("old")).unwrap();
    assert_eq!(m.path, d.join("old").join("exefs").join("main"));
    assert_eq!(m.build_id.as_deref(), Some(OLD_ID));
    assert_eq!(
        main_facts(&d.join("new")).unwrap().build_id.as_deref(),
        Some(NEW_ID)
    );
    std::fs::write(d.join("plain.bin"), [0u8; 8]).unwrap();
    assert_eq!(main_facts(&d.join("plain.bin")).unwrap().build_id, None);
    assert_eq!(main_facts(&d.join("nothing")).unwrap_err().kind(), "io");
    let facts = file_facts(&source(&d)).unwrap();
    assert_eq!((facts.game_id.as_str(), facts.cheats), (GAME, 5));
    assert_eq!(
        facts.builds,
        [BuildFacts {
            key: "1.0.0".into(),
            version: "1.0.0".into(),
            main: Some(OLD_ID.into())
        }]
    );
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn types_serialize_for_the_window() {
    let d = setup("json");
    let (v, _) = run(&request(&d, "new"), &quiet, &Cancel::new()).unwrap();
    let j = serde_json::to_value(&v).unwrap();
    assert_eq!(j["new"]["buildId"], NEW_ID);
    assert_eq!(j["cheats"][0]["fitAfter"], true);
    assert_eq!(
        j["cheats"][2]["places"][0]["how"]["agree"],
        serde_json::json!([1, 1])
    );
    assert_eq!(j["cheats"][0]["places"][0]["oldListing"][2]["mark"], true);
    let e = serde_json::to_value(Error::Cancelled).unwrap();
    assert_eq!(e["kind"], "cancelled");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_port_forgotten_while_it_lists_keeps_no_result() {
    let d = setup("forgotten");
    let state = PortState::default();
    let st = &state;
    // the tab closes after the port found every place, while the view is made
    let forget = |stage: &'static str, done: usize, _: usize| {
        if stage == "check" && done == 1 {
            st.forget("t1");
        }
    };
    assert_eq!(
        state.run(&request(&d, "new"), &forget).unwrap_err(),
        Error::Cancelled
    );
    assert!(
        state
            .target("t1")
            .unwrap_err()
            .to_string()
            .contains("run it again"),
        "nothing stays in memory"
    );
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_forgotten_run_makes_room_for_the_next_of_its_name() {
    let state = PortState::default();
    let old = state.start("t1").unwrap();
    state.forget("t1");
    let new = state
        .start("t1")
        .expect("the tab opened again while the old run ends");
    drop(old);
    assert!(
        state.stop("t1"),
        "the old run's end leaves the new one alone"
    );
    assert!(new.cancel.is_cancelled());
}

/// The made-up file with a cheat that breaks the spec and a patch far longer than a listing shows.
fn odd_file() -> String {
    let code = bytes(&old_code());
    format!(
        "{}\n[[cheat]]\nid = \"broken\"\nname = \"Broken\"\n\n  [[cheat.patch]]\n  at = {{ module = \"main\", offsets = {{ \"1.0.0\" = 0x400 }} }}\n  bytes = \"1F 20 03 D5\"\n\n\
         [[cheat]]\nid = \"long\"\nname = \"Long patch\"\n\n  [[cheat.patch]]\n  at = {{ module = \"main\", offsets = {{ \"1.0.0\" = 0x400 }} }}\n  expect = \"{}\"\n  bytes = \"{}\"\n",
        file(),
        hexs(&code[0x400..0x400 + 400]),
        hexs(&[0x1F, 0x20, 0x03, 0xD5].repeat(100)),
    )
}

#[test]
fn an_invalid_cheat_shows_no_place_and_a_long_patch_a_short_listing() {
    let d = setup("odd");
    std::fs::write(source(&d).path, odd_file()).unwrap();
    let (v, _) = run(&request(&d, "new"), &quiet, &Cancel::new()).unwrap();
    let broken = v.cheats.iter().find(|c| c.id == "broken").unwrap();
    assert_eq!(broken.outcome, "invalid");
    let p = &broken.places[0];
    assert_eq!(
        (p.op.as_str(), p.old.as_deref(), p.listed.as_str()),
        ("cheat", None, "")
    );
    assert!(
        p.old_listing.is_empty() && p.expect.is_none(),
        "no other operation's place"
    );
    let long = &v.cheats.iter().find(|c| c.id == "long").unwrap().places[0];
    assert!(
        long.old_listing.len() <= 20,
        "{} lines",
        long.old_listing.len()
    );
    assert!(long.old_bytes.as_deref().unwrap().ends_with(" ..."));
    assert_eq!(long.old_bytes.as_deref().unwrap().len(), 64 * 3 - 1 + 4);
    std::fs::remove_dir_all(&d).unwrap();
}

/// A port of the made-up file in a pack named `name`, done, with the pack's path.
fn pack_port(d: &Path, name: &str) -> (Finished, PathBuf, Vec<u8>) {
    let m = mistel_core::pack::Manifest {
        name: "Made-up pack".into(),
        ..Default::default()
    };
    let pack = mistel_core::pack::make_pack(&[("port.mncf".into(), file().into_bytes())], &m, &[])
        .unwrap();
    let pack_path = d.join(name);
    std::fs::write(&pack_path, &pack).unwrap();
    let src = Source {
        path: pack_path.clone(),
        in_pack: Some("port.mncf".into()),
    };
    let (_, fin) = run(
        &RunRequest {
            source: src,
            ..request(d, "new")
        },
        &quiet,
        &Cancel::new(),
    )
    .unwrap();
    (fin, pack_path, pack)
}

fn replace_at(p: PathBuf) -> WriteRequest {
    WriteRequest {
        run: "t1".into(),
        take: vec![true; 5],
        to: p,
        replace: true,
    }
}

#[test]
fn no_name_trick_writes_over_a_pack() {
    let d = setup("tricks");
    let (fin, pack_path, pack) = pack_port(&d, "set.mncp");
    std::fs::write(d.join("set.bin"), &pack).unwrap();
    let refused = |t: PathBuf, why: &str| {
        let e =
            write(&fin, &replace_at(t.clone())).expect_err(&format!("{} was written", t.display()));
        assert_eq!(e.kind(), "value", "{t:?}: {e}");
        assert!(e.to_string().contains(why), "{t:?}: {e}");
    };
    // each rule on its own, with a name that no other rule refuses
    refused(d.join("set.bin"), "a ZIP file"); // a pack under another name
    refused(d.join("sub").join("..").join("out.mncf"), "`..`"); // a way out of the folder
    refused(d.join("SET.MNCP"), "never writes into a pack"); // the pack's kind of name, in other letters
    if cfg!(windows) {
        let s = pack_path.to_string_lossy().into_owned();
        refused(PathBuf::from(format!("{s}.")), "a dot or a space"); // Windows drops a trailing dot: the pack
        refused(PathBuf::from(format!("{s} ")), "a dot or a space"); // and a trailing space
        refused(PathBuf::from(format!("{s}:$DATA")), "stream"); // the pack's data stream
        refused(d.join("out.mncf:hidden"), "stream"); // a stream of another file
        let fresh = d.join("fresh.mncf").to_string_lossy().into_owned();
        refused(PathBuf::from(format!(r"\\?\{fresh}")), "device path"); // a device path
    }
    assert_eq!(
        std::fs::read(&pack_path).unwrap(),
        pack,
        "the pack is as it was"
    );
    assert_eq!(std::fs::read(d.join("set.bin")).unwrap(), pack);
    assert!(!d.join("fresh.mncf").exists() && !d.join("out.mncf").exists());
    assert!(
        write(&fin, &replace_at(d.join("port.mncf"))).is_ok(),
        "beside the pack is fine"
    );
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn the_pack_the_file_is_in_is_refused_by_its_real_path() {
    let d = setup("same pack");
    // a pack under a name that is no pack's: only the comparison with the source finds it
    let (fin, pack_path, pack) = pack_port(&d, "set.pak");
    let s = pack_path.to_string_lossy().into_owned();
    let other = if cfg!(windows) {
        // the same file in other letters and slashes
        PathBuf::from(s.to_uppercase().replace('\\', "/"))
    } else {
        // the same file through a link
        let link = d.join("link.pak");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&pack_path, &link).unwrap();
        link
    };
    let e = write(&fin, &replace_at(other)).unwrap_err();
    assert!(e.to_string().contains("the pack the file is in"), "{e}");
    assert_eq!(std::fs::read(&pack_path).unwrap(), pack);
    std::fs::remove_dir_all(&d).unwrap();
}

#[cfg(not(windows))]
#[test]
fn names_that_are_plain_on_linux_are_written() {
    let d = setup("linux names");
    let (_, fin) = run(&request(&d, "new"), &quiet, &Cancel::new()).unwrap();
    // a GVFS share and a file name with a colon, a trailing dot and a trailing space are all plain names here
    let share = d.join("smb-share:server=nas,share=games");
    std::fs::create_dir_all(&share).unwrap();
    for name in ["Lumen: Drift.mncf", "lumen drift.", "lumen drift "] {
        let w = write(&fin, &replace_at(share.join(name))).unwrap();
        assert_eq!(w.fit, 4, "{name}");
        assert!(share.join(name).is_file(), "{name}");
    }
    std::fs::remove_dir_all(&d).unwrap();
}

/// An NSO header's four sizes: code (0x18), read-only data (0x28), data (0x38), zeroed memory (0x3C).
fn claim(at: usize, size: u32, compressed: bool) -> Vec<u8> {
    let mut nso = new_main();
    nso[at..at + 4].copy_from_slice(&size.to_le_bytes());
    if compressed {
        // the code segment compressed into 16 bytes: a reader unpacks it to the size the header claims
        nso[0x0C] |= 1;
        nso[0x60..0x64].copy_from_slice(&16u32.to_le_bytes());
    }
    nso
}

#[test]
fn a_main_too_large_or_unpacking_too_far_is_refused_before_it_is_read() {
    let d = setup("huge");
    // a file of more than MAX_MAIN bytes, sparse where the system allows it
    let big = d.join("big.nso");
    std::fs::File::create(&big)
        .unwrap()
        .set_len(MAX_MAIN + 1)
        .unwrap();
    let e = read_main(&big).unwrap_err();
    assert!(e.to_string().contains("larger than"), "{e}");
    // small NSOs whose header claims more than any game's main: zeroed memory, code, read-only data
    for (name, at, compressed) in [
        ("bss", 0x3C, false),
        ("code", 0x18, true),
        ("rodata", 0x28, false),
    ] {
        std::fs::write(d.join(name), claim(at, 0x3FFF_FFFF, compressed)).unwrap();
        let e = read_main(&d.join(name)).unwrap_err();
        assert!(
            e.to_string().contains("more than a main module"),
            "{name}: {e}"
        );
    }
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_write_checks_everything_before_the_file_is_replaced() {
    let d = setup("before");
    let (_, fin) = run(&request(&d, "new"), &quiet, &Cancel::new()).unwrap();
    let src = source(&d).path;
    let original = std::fs::read(&src).unwrap();
    // the new dump changed since the port: nothing is written, the file stays as it was
    std::fs::write(d.join("new/main"), old_main(OTHER_ID)).unwrap();
    let req = WriteRequest {
        run: "t1".into(),
        take: vec![true; 5],
        to: src.clone(),
        replace: true,
    };
    let e = write(&fin, &req).unwrap_err();
    assert!(
        e.to_string().contains("changed since the port read it"),
        "{e}"
    );
    assert_eq!(std::fs::read(&src).unwrap(), original);
    // a text past the size a reader takes, or one that does not read, never reaches the disk
    assert!(ready(&fin, &"#".repeat(mncf::MAX_FILE + 1))
        .unwrap_err()
        .to_string()
        .contains("more than a cheat file"));
    assert_eq!(
        ready(&fin, "format = \"mncf/1\"\n[game\n")
            .unwrap_err()
            .kind(),
        "mncf"
    );
    assert!(ready(&fin, &file())
        .unwrap_err()
        .to_string()
        .contains("no build 1.1.0"));
    assert!(ready(&fin, &fin.text).is_ok());
    std::fs::remove_dir_all(&d).unwrap();
}
