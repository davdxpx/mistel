//! Releases of made-up cheat files and packs, signed with made-up keys in a key store in memory: what changed, the
//! checks, the keys a runtime wants, and what is written, kept and put back.

use super::*;
use mistel_core::keystore::{MemoryStore, SecretStore};

const GAME: &str = "0100000000ABC000";
// made-up build IDs; one starting with 01 would read as a title ID in a path
const BUILD_A: &str = "A1B2C3D4E5F60718";
const BUILD_B: &str = "1122334455667788";

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!(
            "mistel-release-test-{}-{}",
            tag,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
    fn put(&self, rel: &str, data: impl AsRef<[u8]>) -> PathBuf {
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

/// No-ops, with `str w8, [x19, #0x10]; bl` at 0x10 and `ldr w0, [x1]` at 0x40.
fn code() -> Vec<u8> {
    let mut text: Vec<u8> = [0x1F, 0x20, 0x03, 0xD5].repeat(0x40);
    text[0x10..0x18].copy_from_slice(&[0x68, 0x12, 0x00, 0xB9, 0x40, 0x00, 0x00, 0x94]);
    text[0x40..0x44].copy_from_slice(&[0x20, 0x00, 0x40, 0xB9]);
    text
}

/// An NSO with an uncompressed text segment.
fn nso(text: &[u8], build_id: &str) -> Vec<u8> {
    let mut head = vec![0u8; 0x100];
    head[..4].copy_from_slice(b"NSO0");
    let size = text.len() as u32;
    head[0x10..0x14].copy_from_slice(&0x100u32.to_le_bytes());
    head[0x18..0x1C].copy_from_slice(&size.to_le_bytes());
    for h in [0x20usize, 0x30] {
        head[h..h + 4].copy_from_slice(&(0x100 + size).to_le_bytes());
        head[h + 4..h + 8].copy_from_slice(&size.to_le_bytes());
    }
    for k in 0..8 {
        head[0x40 + k] = u8::from_str_radix(&build_id[2 * k..2 * k + 2], 16).unwrap();
    }
    [head, text.to_vec()].concat()
}

/// A cheat file: `head` goes among the file's own keys, `cheats` are (id, name, place).
fn file(head: &str, cheats: &[(&str, &str, &str)]) -> String {
    let mut s = format!(
        "format = \"mncf/1\"\nname = \"Lumen drift cheats\"\n{head}\n[game]\nplatform = \"switch\"\nid = \"{GAME}\"\n\
         name = \"Lumen Drift\"\n\n[builds.\"1.0.0\"]\nmodules = {{ main = \"{BUILD_A}\" }}\n"
    );
    for (id, name, at) in cheats {
        s += &format!(
            "\n[[cheat]]\nid = \"{id}\"\nname = \"{name}\"\n\n  [[cheat.patch]]\n  at = {at}\n  expect = \"68 12 00 B9\"\n  \
             bytes = \"69 12 00 B9\"\n"
        );
    }
    s
}

const AT_OFFSET: &str = "{ module = \"main\", offsets = { \"1.0.0\" = 0x10 } }";
const AT_FIND: &str = "{ module = \"main\", find = \"68 12 00 B9 40 00 00 94\" }";
const AT_WRONG: &str = "{ module = \"main\", offsets = { \"1.0.0\" = 0x40 } }";
const AT_NOWHERE: &str = "{ module = \"main\", find = \"12 34 56 78 9A\" }";

struct World {
    t: Tmp,
    keys: Keys,
    list: Vec<KeyInfo>,
    state: ReleaseState,
    dumps: Vec<PathBuf>,
}

impl World {
    fn new(tag: &str) -> World {
        let t = Tmp::new(tag);
        let keys = Keys::new(&t.0.join("config"), Box::new(MemoryStore::default()));
        World {
            t,
            keys,
            list: vec![],
            state: ReleaseState::default(),
            dumps: vec![],
        }
    }
    fn key(&mut self, name: &str) -> String {
        let k = self.keys.create(name).unwrap();
        self.list = self.keys.list().unwrap();
        k.key_id
    }
    fn refresh(&mut self) {
        self.list = self.keys.list().unwrap();
    }
    fn trust(&self) -> TrustList {
        self.keys.trust_list().unwrap()
    }
    fn history(&self) -> PathBuf {
        self.t.0.join("data").join("released")
    }
    fn preview(&self, d: &Draft) -> Result<Preview> {
        let trust = self.trust();
        let cx = Context {
            keys: &self.list,
            trust: Some(&trust),
            dump_folders: &self.dumps,
            state: &self.state,
        };
        preview(d, &cx)
    }
    fn write(&self, d: &Draft, folder: Option<&Path>, replace: bool) -> Result<Outcome> {
        let trust = self.trust();
        let cx = Context {
            keys: &self.list,
            trust: Some(&trust),
            dump_folders: &self.dumps,
            state: &self.state,
        };
        write(d, &cx, &self.keys, &self.history(), folder, replace)
    }
    fn written(&self, d: &Draft, folder: Option<&Path>) -> Written {
        match self.write(d, folder, false).unwrap() {
            Outcome::Written(w) => w,
            Outcome::Exists { path, .. } => panic!("{} is there", path.display()),
        }
    }
}

fn draft(path: &Path, keys: &[&str]) -> Draft {
    Draft {
        path: Some(path.to_path_buf()),
        keys: keys.iter().map(|k| k.to_string()).collect(),
        ..Draft::default()
    }
}

fn kinds(p: &Preview) -> Vec<(String, String)> {
    p.changes
        .iter()
        .map(|c| (c.kind.to_string(), c.id.clone()))
        .collect()
}

fn state_of<'a>(p: &'a Preview, label: &str) -> &'a str {
    p.checks
        .iter()
        .find(|c| c.label.starts_with(label))
        .unwrap_or_else(|| panic!("no check {label:?} in {:?}", p.checks))
        .state
}

#[test]
fn a_first_release_then_a_second_with_what_changed() {
    let mut w = World::new("two");
    let mine = w.key("Mine");
    let src = w.t.put(
        "cheats/Lumen Drift (ü) #1.mncf",
        file(
            "",
            &[
                ("money", "Money", AT_OFFSET),
                ("max-item", "Max items", AT_OFFSET),
                ("debug-old", "Old debug menu", AT_OFFSET),
            ],
        ),
    );
    let mut d = draft(&src, &[&mine]);
    d.id = Some("example.org/lumen".into());
    d.url = Some("https://example.org/cheats/lumen-drift.mncf".into());
    d.text = "First version.".into();
    let p = w.preview(&d).unwrap();
    assert_eq!(p.version, "1");
    assert_eq!(p.problems, 0, "{:?}", p.checks);
    assert_eq!(p.id.as_deref(), Some("example.org/lumen"));
    assert!(p.key_note.text.starts_with("Signed with Mine."));
    let out = w.written(&d, None);
    assert_eq!(
        (out.path.as_path(), out.version.as_str()),
        (src.as_path(), "1")
    );
    assert_eq!(out.signed_by, ["Mine"]);
    let f = mncf::load(&std::fs::read(&src).unwrap(), Some(&w.trust())).unwrap();
    assert_eq!(f.signature.result, "verified");
    assert_eq!(f.id.as_deref(), Some("example.org/lumen"));
    assert_eq!(f.changes[0].text.as_deref(), Some("First version."));

    // the history now has v1, which a new open offers as the version players have
    let o = open(&src, Some(&w.trust()), &w.history()).unwrap();
    assert_eq!(o.history.len(), 1);
    assert_eq!(o.history[0].version.as_deref(), Some("1"));
    assert!(o.unchanged, "signed and not changed since");

    // the author changes the cheats: one new, one with a new id and the same name, one gone, one that works again
    let edited = std::fs::read_to_string(&src)
        .unwrap()
        .replace("id = \"max-item\"", "id = \"max-items\"");
    let edited = mncf::signature::split(edited.as_bytes()).0.to_vec();
    let mut edited = String::from_utf8(edited).unwrap();
    edited = edited.replace(
        "[[cheat]]\nid = \"debug-old\"\nname = \"Old debug menu\"",
        "[[cheat]]\nid = \"time-stop\"\nname = \"Time stops\"",
    );
    std::fs::write(&src, &edited).unwrap();
    let mut d = draft(&src, &[&mine]);
    d.previous = Some(o.history[0].source.clone());
    d.fixed = vec!["money".into(), "not-a-cheat".into()];
    d.text = "Fits game version 1.1.0. Moon jump works again.".into();
    let p = w.preview(&d).unwrap();
    assert_eq!(p.version, "2");
    assert_eq!(p.previous_version.as_deref(), Some("1"));
    assert_eq!(
        kinds(&p),
        [
            ("added".to_string(), "max-items".to_string()),
            ("added".into(), "time-stop".into()),
            ("fixed".into(), "money".into()),
            ("removed".into(), "max-item".into()),
            ("removed".into(), "debug-old".into()),
        ]
    );
    assert_eq!(
        p.hints,
        [Hint {
            removed: "max-item".into(),
            added: "max-items".into(),
            name: "Max items".into()
        }]
    );
    assert_eq!(p.key_note.text, "Signed with the key of v1, as before.");
    assert_eq!(state_of(&p, "Runtimes take v2 as newer than v1"), "ok");
    assert_eq!(state_of(&p, "Signed by a key of v1"), "ok");
    assert_eq!(state_of(&p, "Same id as before: example.org/lumen"), "ok");
    // the author marks the rename
    d.renamed = vec![("max-item".into(), "max-items".into())];
    let p = w.preview(&d).unwrap();
    assert!(p.hints.is_empty());
    assert!(p.changes.iter().any(|c| c.kind == "renamed"
        && c.id == "max-items"
        && c.was.as_deref() == Some("max-item")));
    let out = w.written(&d, None);
    assert_eq!(out.version, "2");
    let f = mncf::load(&std::fs::read(&src).unwrap(), Some(&w.trust())).unwrap();
    assert_eq!(f.changes.len(), 2, "the file keeps its entries");
    assert_eq!(
        f.changes[0].renamed,
        [("max-item".to_string(), "max-items".to_string())]
    );
    assert_eq!(f.changes[0].fixed, ["money"]);
    assert_eq!(
        open(&src, None, &w.history()).unwrap().history.len(),
        2,
        "both versions are kept"
    );
}

#[test]
fn a_new_key_alone_is_refused_and_nothing_is_written() {
    let mut w = World::new("keys");
    let old = w.key("Mine");
    let src = w.t.put(
        "cheats/lumen.mncf",
        file(
            "id = \"example.org/lumen\"\nfile_version = \"4\"\n",
            &[("money", "Money", AT_OFFSET)],
        ),
    );
    let released = w.written(&draft(&src, &[&old]), Some(&w.t.0.join("out")));
    assert_eq!(released.version, "5");
    let prev = Source {
        path: released.copy.clone().unwrap(),
        in_pack: None,
    };
    let new = w.keys.rotate(&old, "Mine 2027").unwrap().key_id;
    w.refresh();
    std::fs::write(
        &src,
        file(
            "id = \"example.org/lumen\"\nfile_version = \"5\"\n",
            &[("money", "Money", AT_OFFSET)],
        ),
    )
    .unwrap();

    let mut d = draft(&src, &[&new]);
    d.previous = Some(prev.clone());
    let p = w.preview(&d).unwrap();
    assert_eq!(p.key_note.state, "bad");
    assert!(p.key_note.text.contains("must carry one key of v5"));
    assert_eq!(state_of(&p, "Signed by a key of v5"), "bad");
    let before = std::fs::read(&src).unwrap();
    let e = w.write(&d, None, false).unwrap_err();
    assert_eq!(e.kind(), "release");
    assert_eq!(
        std::fs::read(&src).unwrap(),
        before,
        "a refused release writes nothing"
    );

    // both keys: the hand-over
    let mut d = draft(&src, &[&new, &old]);
    d.previous = Some(prev);
    let p = w.preview(&d).unwrap();
    assert_eq!(
        p.key_note.text,
        "Signed with both, v6 hands over to the new key: v7 may carry Mine 2027 alone."
    );
    let out = w.written(&d, None);
    assert_eq!(
        out.signed_by,
        ["Mine", "Mine 2027"],
        "the old key signs first"
    );
    let f = mncf::load(&std::fs::read(&src).unwrap(), Some(&w.trust())).unwrap();
    assert_eq!(f.signature.key_ids, [old, new]);

    // no keys at all on a signed file
    let mut d = draft(&src, &[]);
    d.previous = Some(Source {
        path: src.clone(),
        in_pack: None,
    });
    let p = w.preview(&d);
    assert!(p.is_err() || p.unwrap().key_note.state == "bad");
}

#[test]
fn a_retired_or_unknown_key_signs_nothing() {
    let mut w = World::new("retired");
    let old = w.key("Mine");
    let new = w.keys.rotate(&old, "Mine 2027").unwrap().key_id;
    w.keys.finish_handover(&old).unwrap();
    w.refresh();
    let src =
        w.t.put("lumen.mncf", file("", &[("money", "Money", AT_OFFSET)]));
    assert_eq!(w.preview(&draft(&src, &[&old])).unwrap_err().kind(), "key");
    assert_eq!(
        w.preview(&draft(&src, &["0123456789abcdef"]))
            .unwrap_err()
            .kind(),
        "key"
    );
    assert!(w.preview(&draft(&src, &[&new])).is_ok());
}

#[test]
fn a_missing_keychain_stops_the_write_not_the_preview() {
    struct Gone;
    impl SecretStore for Gone {
        fn put(&self, _: &str, _: &Seed) -> Result<()> {
            Err(Error::Keychain("no Secret Service".into()))
        }
        fn get(&self, _: &str) -> Result<Option<Seed>> {
            Err(Error::Keychain("no Secret Service".into()))
        }
        fn delete(&self, _: &str) -> Result<()> {
            Ok(())
        }
    }
    let mut w = World::new("gone");
    let mine = w.key("Mine");
    let src =
        w.t.put("lumen.mncf", file("", &[("money", "Money", AT_OFFSET)]));
    w.keys = Keys::new(&w.t.0.join("config"), Box::new(Gone));
    let p = w.preview(&draft(&src, &[&mine])).unwrap();
    assert_eq!(p.problems, 0);
    let before = std::fs::read(&src).unwrap();
    assert_eq!(
        w.write(&draft(&src, &[&mine]), None, false)
            .unwrap_err()
            .kind(),
        "keychain"
    );
    assert_eq!(std::fs::read(&src).unwrap(), before);
}

#[test]
fn patterns_and_expect_are_checked_against_the_dumps() {
    let mut w = World::new("dumps");
    let mine = w.key("Mine");
    w.t.put(
        &format!("dumps/{GAME}/{BUILD_A}/exefs/main"),
        nso(&code(), BUILD_A),
    );
    let src = w.t.put(
        "lumen.mncf",
        file(
            "",
            &[
                ("money", "Money", AT_OFFSET),
                ("jump", "Moon jump", AT_FIND),
                ("wrong", "Wrong place", AT_WRONG),
                ("gone", "Gone pattern", AT_NOWHERE),
            ],
        ),
    );
    let d = draft(&src, &[&mine]);
    // without dump folders, the code checks say so and do not block
    let p = w.preview(&d).unwrap();
    assert_eq!(state_of(&p, "Every pattern found once"), "warn");
    w.dumps = vec![w.t.0.join("dumps")];
    let p = w.preview(&d).unwrap();
    assert_eq!(state_of(&p, "Every pattern found once"), "bad");
    assert_eq!(state_of(&p, "Expect matches"), "bad");
    let detail = |l: &str| {
        p.checks
            .iter()
            .find(|c| c.label.starts_with(l))
            .unwrap()
            .detail
            .join("\n")
    };
    assert!(detail("Every pattern").contains("Gone pattern in 1.0.0: its pattern is not found"));
    assert!(detail("Expect matches").contains("Wrong place in 1.0.0"));
    assert!(
        !detail("Every pattern").contains("Moon jump"),
        "{}",
        detail("Every pattern")
    );
    assert!(
        w.write(&d, None, false).is_err(),
        "problems block the release"
    );

    // a second game version without a dump is named and does not block
    let fine = file(
        "",
        &[
            ("money", "Money", AT_OFFSET),
            ("jump", "Moon jump", AT_FIND),
        ],
    )
    .replace(
        "[builds.\"1.0.0\"]",
        &format!("[builds.\"1.1.0\"]\nmodules = {{ main = \"{BUILD_B}\" }}\n\n[builds.\"1.0.0\"]"),
    );
    std::fs::write(&src, fine).unwrap();
    let p = w.preview(&d).unwrap();
    assert_eq!(state_of(&p, "Every pattern found once"), "warn");
    assert!(p.checks[1]
        .detail
        .iter()
        .any(|l| l.contains("Not checked in 1.1.0")));
    assert!(p
        .notes
        .iter()
        .any(|n| n.contains("Money has no place in 1.1.0 yet")));
    assert_eq!(p.problems, 0);
}

#[test]
fn a_copy_over_a_file_asks_first_and_a_folder_with_odd_names_works() {
    let mut w = World::new("copy");
    let mine = w.key("Mine");
    let src = w.t.put(
        "lumen.mncf",
        file(
            "id = \"example.org/lumen\"\n",
            &[("money", "Money", AT_OFFSET)],
        ),
    );
    let out = w.t.0.join("Released (2) – ü #x");
    let there = w.t.put(
        "Released (2) – ü #x/lumen.mncf",
        file(
            "id = \"example.org/lumen\"\nfile_version = \"9\"\n",
            &[("money", "Money", AT_OFFSET)],
        ),
    );
    let before_src = std::fs::read(&src).unwrap();
    match w.write(&draft(&src, &[&mine]), Some(&out), false).unwrap() {
        Outcome::Exists { path, version } => {
            assert_eq!(path, there);
            assert_eq!(version.as_deref(), Some("9"));
        }
        Outcome::Written(_) => panic!("it replaced a file without asking"),
    }
    assert_eq!(
        std::fs::read(&src).unwrap(),
        before_src,
        "nothing written before the answer"
    );
    let Outcome::Written(wr) = w.write(&draft(&src, &[&mine]), Some(&out), true).unwrap() else {
        panic!("not written");
    };
    assert_eq!(wr.copy.as_deref(), Some(there.as_path()));
    assert_eq!(std::fs::read(&src).unwrap(), std::fs::read(&there).unwrap());
    let left: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, ["lumen.mncf"], "no staged file is left");
}

#[test]
fn a_failed_read_back_puts_the_old_bytes_back() {
    let t = Tmp::new("readback");
    let p = t.put("lumen.mncf", "the old bytes");
    let e = write_checked(&p, b"new bytes", || {
        Err(Error::Io("made-up failure".into()))
    });
    assert!(e.is_err());
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "the old bytes");
    let q = t.0.join("new.mncf");
    assert!(write_checked(&q, b"new", || Err(Error::Io("made-up".into()))).is_err());
    assert!(!q.exists(), "a new file that does not read back is gone");
    assert_eq!(std::fs::read_dir(&t.0).unwrap().count(), 1);
}

fn pack_of(
    w: &World,
    rel: &str,
    name: &str,
    files: &[(&str, String)],
    version: &str,
    keys: &[&str],
) -> PathBuf {
    let files: Vec<(String, Vec<u8>)> = files
        .iter()
        .map(|(p, t)| (p.to_string(), t.as_bytes().to_vec()))
        .collect();
    let seeds: Vec<Seed> = keys
        .iter()
        .map(|k| w.keys.signing_secret(k).unwrap().1)
        .collect();
    let m = mistel_core::pack::Manifest {
        name: name.into(),
        id: Some("example.org/packs/favourites".into()),
        file_version: Some(version.into()),
        ..Default::default()
    };
    w.t.put(
        rel,
        mistel_core::pack::make_pack(&files, &m, &seeds).unwrap(),
    )
}

#[test]
fn a_file_release_also_updates_a_pack() {
    let mut w = World::new("alsopack");
    let mine = w.key("Mine");
    let v4 = file(
        "id = \"example.org/lumen\"\nfile_version = \"4\"\n",
        &[("money", "Money", AT_OFFSET)],
    );
    let other = file(
        "id = \"example.org/atlas\"\n",
        &[("jump", "Jump", AT_OFFSET)],
    )
    .replace("Lumen drift cheats", "Atlas");
    let pack = pack_of(
        &w,
        "packs/favourites.mncp",
        "Favourites",
        &[("lumen.mncf", v4.clone()), ("atlas.mncf", other.clone())],
        "3",
        &[&mine],
    );
    let src = w.t.put("cheats/lumen.mncf", v4);
    let mut d = draft(&src, &[&mine]);
    d.previous = Some(Source {
        path: pack.clone(),
        in_pack: Some("lumen.mncf".into()),
    });
    d.packs = vec![pack.clone()];
    d.text = "Moon jump works again.".into();
    let out = w.written(&d, None);
    assert_eq!(out.version, "5");
    assert_eq!(out.packs, [(pack.clone(), "4".to_string())]);
    assert!(out.pack_errors.is_empty());
    let p = read_pack(&std::fs::read(&pack).unwrap(), Some(&w.trust())).unwrap();
    assert_eq!(p.file_version.as_deref(), Some("4"));
    assert_eq!(p.signature.result, "verified");
    assert_eq!(
        p.changes[0].text.as_deref(),
        Some("Lumen drift cheats v5: Moon jump works again.")
    );
    let lumen = p.files.iter().find(|f| f.path == "lumen.mncf").unwrap();
    assert_eq!(
        lumen.data.as_deref(),
        Some(std::fs::read(&src).unwrap().as_slice())
    );
    let atlas = p.files.iter().find(|f| f.path == "atlas.mncf").unwrap();
    assert_eq!(
        atlas.data.as_deref(),
        Some(other.as_bytes()),
        "the other file stays as it was"
    );

    // a pack that no longer holds the file is said, and the file's release stands
    let empty = pack_of(
        &w,
        "packs/other.mncp",
        "Other",
        &[("atlas.mncf", other)],
        "1",
        &[&mine],
    );
    std::fs::write(
        &src,
        file(
            "id = \"example.org/lumen\"\nfile_version = \"5\"\n",
            &[("money", "Money", AT_OFFSET)],
        ),
    )
    .unwrap();
    let mut d = draft(&src, &[&mine]);
    d.packs = vec![empty];
    let out = w.written(&d, None);
    assert_eq!(out.version, "6");
    assert!(out.pack_errors[0].contains("holds no version of example.org/lumen"));
}

#[test]
fn a_new_pack_and_its_next_version() {
    let mut w = World::new("newpack");
    let mine = w.key("Mine");
    let a = w.t.put(
        "cheats/lumen.mncf",
        file(
            "id = \"example.org/lumen\"\n",
            &[("money", "Money", AT_OFFSET)],
        ),
    );
    let b = w.t.put(
        "cheats/atlas.mncf",
        file(
            "id = \"example.org/atlas\"\n",
            &[("jump", "Jump", AT_OFFSET)],
        ),
    );
    let out_dir = w.t.0.join("out");
    let item = |p: &Path| PackItem {
        path: file_name(p),
        from: Source {
            path: p.to_path_buf(),
            in_pack: None,
        },
    };
    let mut d = Draft {
        pack: true,
        name: "  ".into(),
        files: vec![],
        keys: vec![mine.clone()],
        ..Draft::default()
    };
    let p = w.preview(&d).unwrap();
    assert_eq!(p.problems, 2, "{:?}", p.checks);
    d.name = "Favourites".into();
    d.files = vec![item(&a), item(&a)];
    let p = w.preview(&d).unwrap();
    assert!(p.checks[0]
        .detail
        .iter()
        .any(|l| l.contains("Two files are named lumen.mncf")));
    d.files = vec![item(&a), item(&b)];
    d.id = Some("example.org/packs/favourites".into());
    d.url = Some("https://example.org/favourites.mncp".into());
    d.authors = vec!["Mine".into()];
    let p = w.preview(&d).unwrap();
    assert_eq!(
        (p.problems, p.version.as_str(), p.file_name.as_str()),
        (0, "1", "Favourites.mncp")
    );
    assert!(
        w.write(&d, None, false).is_err(),
        "a new pack needs a folder"
    );
    let Outcome::Written(wr) = w.write(&d, Some(&out_dir), false).unwrap() else {
        panic!()
    };
    assert_eq!(wr.path, out_dir.join("Favourites.mncp"));
    let pk = read_pack(&std::fs::read(&wr.path).unwrap(), Some(&w.trust())).unwrap();
    assert_eq!(
        (pk.signature.result.as_str(), pk.files.len()),
        ("verified", 2)
    );
    // the same new pack again: the folder has it, so it asks
    assert!(
        matches!(w.write(&d, Some(&out_dir), false).unwrap(), Outcome::Exists { version: Some(ref v), .. } if v == "1")
    );

    // its next version: one file out, a newer copy of another in
    std::fs::write(
        &a,
        file(
            "id = \"example.org/lumen\"\nfile_version = \"2\"\n",
            &[("money", "Money", AT_OFFSET)],
        ),
    )
    .unwrap();
    let o = open(&wr.path, Some(&w.trust()), &w.history()).unwrap();
    assert!(o.pack && o.unchanged);
    assert_eq!(o.history.len(), 1);
    let d2 = Draft {
        path: Some(wr.path.clone()),
        pack: true,
        previous: Some(Source {
            path: wr.path.clone(),
            in_pack: None,
        }),
        name: o.name.clone(),
        files: vec![item(&a)],
        keys: vec![mine],
        text: "Atlas is in its own pack now.".into(),
        ..Draft::default()
    };
    let p = w.preview(&d2).unwrap();
    assert_eq!(p.version, "2");
    assert_eq!(
        kinds(&p),
        [
            ("removed".to_string(), "atlas.mncf".to_string()),
            ("changed".into(), "lumen.mncf".into())
        ]
    );
    let out = w.written(&d2, None);
    assert_eq!(out.version, "2");
    let pk = read_pack(&std::fs::read(&wr.path).unwrap(), None).unwrap();
    assert_eq!(pk.changes[0].removed, ["atlas.mncf"]);
    assert_eq!(pk.id.as_deref(), Some("example.org/packs/favourites"));
}

#[test]
fn hostile_sources_and_packs() {
    let mut w = World::new("hostile");
    let mine = w.key("Mine");
    let not_utf8 = w.t.put("bad.mncf", [0xff, 0xfe, 0x00, 0x41]);
    assert!(w.preview(&draft(&not_utf8, &[&mine])).is_err());
    let broken = w.t.put("broken.mncf", "format = \"mncf/1\"\n[[[");
    assert_eq!(
        w.preview(&draft(&broken, &[&mine])).unwrap_err().kind(),
        "mncf"
    );
    assert!(open(&broken, None, &w.history()).is_err());
    let big = w.t.put("big.mncf", vec![b'#'; mncf::MAX_FILE + 1]);
    assert_eq!(w.preview(&draft(&big, &[&mine])).unwrap_err().kind(), "io");
    let zip = w.t.put("bad.mncp", b"PK\x03\x04 not a zip");
    assert!(open(&zip, None, &w.history()).is_err());

    // a pack whose file does not match its hash: its files cannot go into a new version
    let lumen = file(
        "id = \"example.org/lumen\"\n",
        &[("money", "Money", AT_OFFSET)],
    );
    let pack = pack_of(
        &w,
        "packs/tampered.mncp",
        "Tampered",
        &[("lumen.mncf", lumen.clone())],
        "1",
        &[&mine],
    );
    let mut items = mistel_core::pack::entries(&std::fs::read(&pack).unwrap()).unwrap();
    items[1].1 = lumen.replace("Money", "Money!").into_bytes();
    std::fs::write(&pack, mistel_core::pack::zip(&items)).unwrap();
    let o = open(&pack, Some(&w.trust()), &w.history()).unwrap();
    assert_eq!(o.files[0].status, "hash");
    let d = Draft {
        path: Some(pack.clone()),
        pack: true,
        previous: Some(Source {
            path: pack.clone(),
            in_pack: None,
        }),
        name: "Tampered".into(),
        files: vec![PackItem {
            path: "lumen.mncf".into(),
            from: o.files[0].source.clone(),
        }],
        keys: vec![mine.clone()],
        ..Draft::default()
    };
    let p = w.preview(&d).unwrap();
    assert_eq!(p.checks[0].state, "bad");
    assert!(w.write(&d, None, false).is_err());

    // a pack whose manifest was changed after it was signed
    let signed = pack_of(
        &w,
        "packs/signed.mncp",
        "Signed",
        &[("lumen.mncf", lumen)],
        "1",
        &[&mine],
    );
    let mut items = mistel_core::pack::entries(&std::fs::read(&signed).unwrap()).unwrap();
    let text = String::from_utf8(items[0].1.clone())
        .unwrap()
        .replace("name = \"Signed\"", "name = \"Changed\"");
    items[0].1 = text.into_bytes();
    std::fs::write(&signed, mistel_core::pack::zip(&items)).unwrap();
    let o = open(&signed, Some(&w.trust()), &w.history()).unwrap();
    assert_eq!(o.signature, "invalid");
    assert!(!o.unchanged);
    assert_eq!(signature(&signed, Some(&w.trust())).unwrap(), "invalid");

    // pack paths a player's system cannot write when the file is copied out
    let src =
        w.t.put("cheats/x.mncf", file("", &[("money", "Money", AT_OFFSET)]));
    for bad in [
        "../x.mncf",
        "con.mncf",
        "a/COM1.mncf",
        "x.txt",
        "pack.toml",
        "a:b.mncf",
    ] {
        let d = Draft {
            pack: true,
            name: "P".into(),
            files: vec![PackItem {
                path: bad.into(),
                from: Source {
                    path: src.clone(),
                    in_pack: None,
                },
            }],
            ..Draft::default()
        };
        assert_eq!(
            w.preview(&d).unwrap().checks[0].state,
            "bad",
            "{bad} was taken"
        );
    }

    // marks for cheats that are not there, and an id or address a runtime would not take
    let mut d = draft(&src, &[&mine]);
    d.renamed = vec![("ghost".into(), "money".into())];
    d.fixed = vec!["ghost".into()];
    d.id = Some("Not An Id".into());
    d.url = Some("http://example.org/x.mncf".into());
    let p = w.preview(&d).unwrap();
    assert!(p.changes.is_empty());
    assert_eq!(state_of(&p, "The id is one a runtime takes"), "bad");
    assert_eq!(state_of(&p, "The address is one a runtime may use"), "bad");
}

#[test]
fn the_signature_of_what_goes_to_a_device() {
    let mut w = World::new("devicesig");
    let mine = w.key("Mine");
    let lumen = file("", &[("money", "Money", AT_OFFSET)]);
    let plain = w.t.put("plain.mncf", &lumen);
    assert_eq!(signature(&plain, Some(&w.trust())).unwrap(), "unsigned");
    let theirs = Keys::new(&w.t.0.join("theirs"), Box::new(MemoryStore::default()));
    let r = theirs.create("riverbank").unwrap();
    let seed = theirs.signing_secret(&r.key_id).unwrap().1;
    let signed = w.t.put(
        "signed.mncf",
        mistel_core::keys::sign_bytes(lumen.as_bytes(), &seed).unwrap(),
    );
    assert_eq!(signature(&signed, Some(&w.trust())).unwrap(), "unknown-key");
    let pack = pack_of(
        &w,
        "p.mncp",
        "P",
        &[("signed.mncf", std::fs::read_to_string(&signed).unwrap())],
        "1",
        &[&mine],
    );
    assert_eq!(
        signature(&pack, Some(&w.trust())).unwrap(),
        "unknown-key",
        "a file signed by others in my pack"
    );
    let mut t = w.trust();
    t.trust(
        "riverbank",
        mncf::base64::decode_canonical(&r.public)
            .unwrap()
            .try_into()
            .unwrap(),
    );
    assert_eq!(signature(&pack, Some(&t)).unwrap(), "verified");
}

#[test]
fn review_a_copy_that_fails_leaves_the_release_standing_and_said() {
    let mut w = World::new("copyfail");
    let mine = w.key("Mine");
    let src = w.t.put(
        "lumen.mncf",
        file(
            "id = \"example.org/lumen\"\n",
            &[("money", "Money", AT_OFFSET)],
        ),
    );
    // a file where the folder would be: the copy cannot be made
    let blocked = w.t.put("blocked", "a file, not a folder");
    let Outcome::Written(out) = w
        .write(&draft(&src, &[&mine]), Some(&blocked), false)
        .unwrap()
    else {
        panic!()
    };
    assert!(out.copy.is_none());
    assert!(out
        .copy_error
        .as_deref()
        .unwrap_or_default()
        .contains("blocked"));
    assert_eq!(
        mncf::load(&std::fs::read(&src).unwrap(), None)
            .unwrap()
            .file_version
            .as_deref(),
        Some("1")
    );
    assert_eq!(
        open(&src, None, &w.history()).unwrap().history.len(),
        1,
        "the history has it"
    );
}

#[test]
fn review_a_pack_never_goes_back_to_an_older_copy() {
    let mut w = World::new("packnewer");
    let mine = w.key("Mine");
    let v9 = file(
        "id = \"example.org/lumen\"\nfile_version = \"9\"\n",
        &[("money", "Money", AT_OFFSET)],
    );
    let pack = pack_of(
        &w,
        "packs/fav.mncp",
        "Fav",
        &[("lumen.mncf", v9)],
        "2",
        &[&mine],
    );
    let before = std::fs::read(&pack).unwrap();
    let src = w.t.put(
        "lumen.mncf",
        file(
            "id = \"example.org/lumen\"\nfile_version = \"5\"\n",
            &[("money", "Money", AT_OFFSET)],
        ),
    );
    let mut d = draft(&src, &[&mine]);
    d.packs = vec![pack.clone()];
    let out = w.written(&d, None);
    assert_eq!(out.version, "6");
    assert!(
        out.pack_errors[0].contains("holds v9 of example.org/lumen already"),
        "{:?}",
        out.pack_errors
    );
    assert_eq!(
        std::fs::read(&pack).unwrap(),
        before,
        "the pack is as it was"
    );
}

#[test]
fn review_a_history_file_without_a_version_sorts_last() {
    let mut w = World::new("histsort");
    let mine = w.key("Mine");
    let src = w.t.put(
        "lumen.mncf",
        file(
            "id = \"example.org/lumen\"\n",
            &[("money", "Money", AT_OFFSET)],
        ),
    );
    w.written(&draft(&src, &[&mine]), None);
    let dir = history_folder(&w.history(), "example.org/lumen");
    for (n, v) in [("a", "abc"), ("b", "10"), ("c", "x.y"), ("d", "2")] {
        std::fs::write(
            dir.join(format!("{n}.mncf")),
            file(
                &format!("id = \"example.org/lumen\"\nfile_version = \"{v}\"\n"),
                &[("money", "Money", AT_OFFSET)],
            ),
        )
        .unwrap();
    }
    let o = open(&src, None, &w.history()).unwrap();
    let order: Vec<_> = o
        .history
        .iter()
        .map(|c| c.version.clone().unwrap_or_default())
        .collect();
    assert_eq!(&order[..3], ["10", "2", "1"]);
}

#[test]
fn review_an_opened_pack_never_goes_back_or_loses_its_id() {
    let mut w = World::new("packback");
    let mine = w.key("Mine");
    let lumen = file(
        "id = \"example.org/lumen\"\n",
        &[("money", "Money", AT_OFFSET)],
    );
    let v5 = pack_of(
        &w,
        "packs/fav.mncp",
        "Fav",
        &[("lumen.mncf", lumen.clone())],
        "5",
        &[&mine],
    );
    let v3 = pack_of(
        &w,
        "old/fav.mncp",
        "Fav",
        &[("lumen.mncf", lumen.clone())],
        "3",
        &[&mine],
    );
    let before = std::fs::read(&v5).unwrap();
    let item = PackItem {
        path: "lumen.mncf".into(),
        from: Source {
            path: v5.clone(),
            in_pack: Some("lumen.mncf".into()),
        },
    };
    let base = Draft {
        path: Some(v5.clone()),
        pack: true,
        name: "Fav".into(),
        files: vec![item],
        keys: vec![mine.clone()],
        ..Draft::default()
    };
    // no version players have picked: the pack on disk is the base, so v6 with its id
    let p = w.preview(&base).unwrap();
    assert_eq!(
        (p.version.as_str(), p.problems, p.id.as_deref()),
        ("6", 0, Some("example.org/packs/favourites"))
    );
    // an older copy picked as the version players have: v4 would land over v5
    let mut old = base.clone();
    old.previous = Some(Source {
        path: v3.clone(),
        in_pack: None,
    });
    let p = w.preview(&old).unwrap();
    assert_eq!(state_of(&p, "Newer than the pack it replaces"), "bad");
    assert!(w.write(&old, None, false).is_err());
    assert_eq!(std::fs::read(&v5).unwrap(), before, "v5 stays");
    // a cheat file named as the pack to write over
    let src = w.t.put("cheats/lumen.mncf", &lumen);
    let mut wrong = base.clone();
    wrong.path = Some(src.clone());
    assert!(w.preview(&wrong).is_err());
    assert_eq!(std::fs::read_to_string(&src).unwrap(), lumen);
}

#[test]
fn review_a_tampered_pack_is_never_signed_and_damaged_files_never_emptied() {
    let mut w = World::new("tampered");
    let mine = w.key("Mine");
    let lumen = file(
        "id = \"example.org/lumen\"\nfile_version = \"4\"\n",
        &[("money", "Money", AT_OFFSET)],
    );
    let other = file(
        "id = \"example.org/atlas\"\n",
        &[("jump", "Jump", AT_OFFSET)],
    )
    .replace("Lumen drift cheats", "Atlas");
    // a manifest changed after it was signed by my key
    let changed = pack_of(
        &w,
        "packs/changed.mncp",
        "Changed",
        &[("lumen.mncf", lumen.clone())],
        "1",
        &[&mine],
    );
    let mut items = mistel_core::pack::entries(&std::fs::read(&changed).unwrap()).unwrap();
    let text = String::from_utf8(items[0].1.clone())
        .unwrap()
        .replace("name = \"Changed\"", "name = \"Mine now\"");
    items[0].1 = text.into_bytes();
    std::fs::write(&changed, mistel_core::pack::zip(&items)).unwrap();
    // a pack whose second file does not match its hash
    let damaged = pack_of(
        &w,
        "packs/damaged.mncp",
        "Damaged",
        &[("lumen.mncf", lumen.clone()), ("atlas.mncf", other.clone())],
        "1",
        &[&mine],
    );
    let mut items = mistel_core::pack::entries(&std::fs::read(&damaged).unwrap()).unwrap();
    items[2].1 = other.replace("Jump", "Jump!").into_bytes();
    std::fs::write(&damaged, mistel_core::pack::zip(&items)).unwrap();
    // a pack signed by someone else's key
    let theirs = Keys::new(&w.t.0.join("theirs"), Box::new(MemoryStore::default()));
    let r = theirs.create("riverbank").unwrap();
    let seed = theirs.signing_secret(&r.key_id).unwrap().1;
    let m = mistel_core::pack::Manifest {
        name: "Theirs".into(),
        file_version: Some("1".into()),
        ..Default::default()
    };
    let foreign = w.t.put(
        "packs/theirs.mncp",
        mistel_core::pack::make_pack(
            &[("lumen.mncf".into(), lumen.clone().into_bytes())],
            &m,
            &[seed],
        )
        .unwrap(),
    );
    let keep: Vec<Vec<u8>> = [&changed, &damaged, &foreign]
        .iter()
        .map(|p| std::fs::read(p).unwrap())
        .collect();
    let own = vec![mine.clone()];
    let uses = packs_usable(
        &[changed.clone(), damaged.clone(), foreign.clone()],
        Some(&w.trust()),
        &own,
    );
    assert!(uses.iter().all(|u| u.why.is_some()), "{uses:?}");
    assert!(uses[0]
        .why
        .as_deref()
        .unwrap()
        .contains("changed after it was signed"));
    let src = w.t.put(
        "cheats/lumen.mncf",
        lumen.replace("file_version = \"4\"", "file_version = \"5\""),
    );
    let mut d = draft(&src, &[&mine]);
    d.packs = vec![changed.clone(), damaged.clone(), foreign.clone()];
    let out = w.written(&d, None);
    assert_eq!(out.pack_errors.len(), 3, "{:?}", out.pack_errors);
    for (p, b) in [&changed, &damaged, &foreign].iter().zip(&keep) {
        assert_eq!(
            &std::fs::read(p).unwrap(),
            b,
            "{} stays as it was",
            p.display()
        );
    }
    // the screen: a version players have that was changed after signing blocks the release
    let mut d = Draft {
        path: Some(changed.clone()),
        pack: true,
        name: "Changed".into(),
        keys: vec![mine.clone()],
        ..Draft::default()
    };
    d.files = vec![PackItem {
        path: "lumen.mncf".into(),
        from: Source {
            path: changed.clone(),
            in_pack: Some("lumen.mncf".into()),
        },
    }];
    let p = w.preview(&d).unwrap();
    assert_eq!(p.previous_signature.as_deref(), Some("invalid"));
    assert_eq!(state_of(&p, "The version players have checks out"), "bad");
}

#[test]
fn review_pack_paths_differing_only_in_capitals_are_refused() {
    let mut w = World::new("capitals");
    let mine = w.key("Mine");
    let a =
        w.t.put("one/A.mncf", file("", &[("money", "Money", AT_OFFSET)]));
    let b =
        w.t.put("two/a.mncf", file("", &[("money", "Money", AT_OFFSET)]));
    let d = Draft {
        pack: true,
        name: "P".into(),
        keys: vec![mine],
        files: vec![
            PackItem {
                path: "A.mncf".into(),
                from: Source {
                    path: a,
                    in_pack: None,
                },
            },
            PackItem {
                path: "a.mncf".into(),
                from: Source {
                    path: b,
                    in_pack: None,
                },
            },
        ],
        ..Draft::default()
    };
    let p = w.preview(&d).unwrap();
    assert!(
        p.checks[0]
            .detail
            .iter()
            .any(|l| l.contains("A.mncf and a.mncf differ only in capitals")),
        "{:?}",
        p.checks
    );
}

/// A pack draft that takes `lumen.mncf` from the pack at `path` and writes over it.
fn pack_draft(path: &Path, keys: &[&str]) -> Draft {
    Draft {
        path: Some(path.to_path_buf()),
        pack: true,
        name: "Fav".into(),
        keys: keys.iter().map(|k| k.to_string()).collect(),
        files: vec![PackItem {
            path: "lumen.mncf".into(),
            from: Source {
                path: path.to_path_buf(),
                in_pack: Some("lumen.mncf".into()),
            },
        }],
        ..Draft::default()
    }
}

#[test]
fn review2_the_pack_on_disk_checks_out_also_where_an_older_copy_is_picked() {
    let mut w = World::new("ondisk");
    let mine = w.key("Mine");
    let lumen = file(
        "id = \"example.org/lumen\"\n",
        &[("money", "Money", AT_OFFSET)],
    );
    let old = pack_of(
        &w,
        "old/fav.mncp",
        "Fav",
        &[("lumen.mncf", lumen.clone())],
        "3",
        &[&mine],
    );
    let disk = pack_of(
        &w,
        "packs/fav.mncp",
        "Fav",
        &[("lumen.mncf", lumen.clone())],
        "3",
        &[&mine],
    );
    // other bytes in the file and their hash in the manifest: every file reads ok, the signature does not verify
    let evil = lumen.replace("69 12 00 B9", "00 00 00 00");
    let mut items = mistel_core::pack::entries(&std::fs::read(&disk).unwrap()).unwrap();
    let at = |name: &str| items.iter().position(|(p, _)| p == name).unwrap();
    let (m, f) = (at("pack.toml"), at("lumen.mncf"));
    items[m].1 = String::from_utf8(items[m].1.clone())
        .unwrap()
        .replace(&sha256_hex(lumen.as_bytes()), &sha256_hex(evil.as_bytes()))
        .into_bytes();
    items[f].1 = evil.into_bytes();
    std::fs::write(&disk, mistel_core::pack::zip(&items)).unwrap();
    let before = std::fs::read(&disk).unwrap();
    let mut d = pack_draft(&disk, &[&mine]);
    d.previous = Some(Source {
        path: old,
        in_pack: None,
    });
    let p = w.preview(&d).unwrap();
    assert_eq!(
        state_of(&p, "The pack it replaces checks out"),
        "bad",
        "{:?}",
        p.checks
    );
    assert!(w.write(&d, None, false).is_err());
    assert_eq!(std::fs::read(&disk).unwrap(), before, "nothing is signed");
}

#[test]
fn review2_ones_own_revoked_key_warns_where_someone_elses_blocks() {
    let mut w = World::new("ownrevoked");
    let old = w.key("Old");
    let lumen = file(
        "id = \"example.org/lumen\"\n",
        &[("money", "Money", AT_OFFSET)],
    );
    let disk = pack_of(
        &w,
        "packs/fav.mncp",
        "Fav",
        &[("lumen.mncf", lumen.clone())],
        "3",
        &[&old],
    );
    let changed = pack_of(
        &w,
        "packs/changed.mncp",
        "Fav",
        &[("lumen.mncf", lumen.clone())],
        "3",
        &[&old],
    );
    let mut items = mistel_core::pack::entries(&std::fs::read(&changed).unwrap()).unwrap();
    items[0].1 = String::from_utf8(items[0].1.clone())
        .unwrap()
        .replace("name = \"Fav\"", "name = \"Fav now\"")
        .into_bytes();
    std::fs::write(&changed, mistel_core::pack::zip(&items)).unwrap();
    // a cheat file signed by the same key
    let src = w.t.put(
        "cheats/lumen.mncf",
        file(
            "id = \"example.org/lumen\"\nfile_version = \"4\"\n",
            &[("money", "Money", AT_OFFSET)],
        ),
    );
    let released = w.written(&draft(&src, &[&old]), Some(&w.t.0.join("out")));
    let prev = Source {
        path: released.copy.clone().unwrap(),
        in_pack: None,
    };
    w.keys.revoke(&old).unwrap();
    let new = w.key("New");

    // the pack: said, and a new version signed with a current key goes
    let d = pack_draft(&disk, &[&new]);
    let p = w.preview(&d).unwrap();
    assert_eq!(p.previous_signature.as_deref(), Some("revoked"));
    assert_eq!(p.problems, 0, "{:?}", p.checks);
    let whole = p
        .checks
        .iter()
        .find(|c| c.label == "The version players have checks out")
        .unwrap();
    assert_eq!(
        (whole.state, whole.detail[0].as_str()),
        (
            "warn",
            "v3 is signed by your revoked key Old: check what it holds before you sign it again"
        )
    );
    assert_eq!(state_of(&p, "Signed by a key of v3"), "warn");
    assert!(
        p.key_note.text.starts_with("Signed with New."),
        "{:?}",
        p.key_note
    );
    let unsigned = w.preview(&pack_draft(&disk, &[])).unwrap();
    assert_eq!(state_of(&unsigned, "Signed with a current key"), "bad");
    assert_eq!(w.written(&d, None).version, "4");
    let pk = read_pack(&std::fs::read(&disk).unwrap(), Some(&w.trust())).unwrap();
    assert_eq!(
        (
            pk.signature.result.as_str(),
            pk.signature.key_ids.as_slice()
        ),
        ("verified", &[new.clone()][..])
    );

    // the cheat file the same way
    std::fs::write(
        &src,
        file(
            "id = \"example.org/lumen\"\nfile_version = \"5\"\n",
            &[("money", "Money", AT_OFFSET)],
        ),
    )
    .unwrap();
    let mut d = draft(&src, &[&new]);
    d.previous = Some(prev);
    let p = w.preview(&d).unwrap();
    assert_eq!(p.problems, 0, "{:?}", p.checks);
    assert_eq!(state_of(&p, "The version players have checks out"), "warn");
    assert_eq!(w.written(&d, None).version, "6");

    // changed after the key signed it: it does not verify, so it blocks
    let p = w.preview(&pack_draft(&changed, &[&new])).unwrap();
    assert_eq!(state_of(&p, "The version players have checks out"), "bad");
    // a key someone else's list revoked blocks
    let theirs = Keys::new(&w.t.0.join("theirs"), Box::new(MemoryStore::default()));
    let r = theirs.create("riverbank").unwrap();
    let m = mistel_core::pack::Manifest {
        name: "Fav".into(),
        id: Some("example.org/packs/favourites".into()),
        file_version: Some("3".into()),
        ..Default::default()
    };
    let foreign = w.t.put(
        "packs/theirs.mncp",
        mistel_core::pack::make_pack(
            &[("lumen.mncf".into(), lumen.into_bytes())],
            &m,
            &[theirs.signing_secret(&r.key_id).unwrap().1],
        )
        .unwrap(),
    );
    let mut trust = w.trust();
    trust.revoke(&r.key_id);
    let cx = Context {
        keys: &w.list,
        trust: Some(&trust),
        dump_folders: &w.dumps,
        state: &w.state,
    };
    let p = preview(&pack_draft(&foreign, &[&new]), &cx).unwrap();
    assert_eq!(state_of(&p, "The version players have checks out"), "bad");
}

#[test]
fn review2_a_pack_holds_each_file_id_once() {
    let mut w = World::new("sameid");
    let mine = w.key("Mine");
    let lumen = file(
        "id = \"example.org/lumen\"\n",
        &[("money", "Money", AT_OFFSET)],
    );
    let a = w.t.put("one/lumen.mncf", &lumen);
    let b = w.t.put("two/lumen-ported.mncf", &lumen);
    let item = |path: &str, from: &Path| PackItem {
        path: path.into(),
        from: Source {
            path: from.to_path_buf(),
            in_pack: None,
        },
    };
    let d = Draft {
        pack: true,
        name: "P".into(),
        keys: vec![mine],
        files: vec![item("a/lumen.mncf", &a), item("b/lumen-ported.mncf", &b)],
        ..Draft::default()
    };
    let p = w.preview(&d).unwrap();
    assert!(
        p.checks[0]
            .detail
            .iter()
            .any(|l| l
                == "a/lumen.mncf and b/lumen-ported.mncf are both example.org/lumen: keep one"),
        "{:?}",
        p.checks
    );
}

#[test]
fn review2_capitals_beyond_ascii_make_one_name() {
    let mut w = World::new("unicodecase");
    let mine = w.key("Mine");
    let a =
        w.t.put("one/a.mncf", file("", &[("money", "Money", AT_OFFSET)]));
    let b =
        w.t.put("two/b.mncf", file("", &[("jump", "Jump", AT_OFFSET)]));
    let item = |path: &str, from: &Path| PackItem {
        path: path.into(),
        from: Source {
            path: from.to_path_buf(),
            in_pack: None,
        },
    };
    let d = Draft {
        pack: true,
        name: "P".into(),
        keys: vec![mine],
        files: vec![item("Ä.mncf", &a), item("ä.mncf", &b)],
        ..Draft::default()
    };
    let p = w.preview(&d).unwrap();
    assert!(
        p.checks[0]
            .detail
            .iter()
            .any(|l| l.contains("Ä.mncf and ä.mncf differ only in capitals")),
        "{:?}",
        p.checks
    );
}

/// A cheat file with its own id, signed with `seeds`.
fn signed_file(id: &str, seeds: &[Seed]) -> String {
    let text = file(
        &format!("id = \"example.org/{id}\"\n"),
        &[("money", "Money", AT_OFFSET)],
    );
    String::from_utf8(rel::sign(&text, seeds)).unwrap()
}

#[test]
fn review3_a_pack_that_is_its_own_version_players_have_gets_one_row() {
    let mut w = World::new("onerow");
    let mine = w.key("Mine");
    let lumen = file(
        "id = \"example.org/lumen\"\n",
        &[("money", "Money", AT_OFFSET)],
    );
    let disk = pack_of(
        &w,
        "packs/fav.mncp",
        "Fav",
        &[("lumen.mncf", lumen)],
        "3",
        &[&mine],
    );
    let mut items = mistel_core::pack::entries(&std::fs::read(&disk).unwrap()).unwrap();
    items[0].1 = String::from_utf8(items[0].1.clone())
        .unwrap()
        .replace("name = \"Fav\"", "name = \"Fav now\"")
        .into_bytes();
    std::fs::write(&disk, mistel_core::pack::zip(&items)).unwrap();
    // as the screen sends it: the pack opened is the version players have
    let mut d = pack_draft(&disk, &[&mine]);
    d.previous = Some(Source {
        path: disk.clone(),
        in_pack: None,
    });
    let p = w.preview(&d).unwrap();
    let rows: Vec<&str> = p
        .checks
        .iter()
        .filter(|c| c.label.ends_with("checks out"))
        .map(|c| c.label.as_str())
        .collect();
    assert_eq!(rows, ["The version players have checks out"]);
}

#[test]
fn review3_another_trusted_key_with_the_same_id_never_stands_for_ones_own() {
    let mut w = World::new("sameid64");
    let mine = w.key("Mine");
    let theirs = Keys::new(&w.t.0.join("theirs"), Box::new(MemoryStore::default()));
    let r = theirs.create("riverbank").unwrap();
    let lumen = file(
        "id = \"example.org/lumen\"\n",
        &[("money", "Money", AT_OFFSET)],
    );
    let m = mistel_core::pack::Manifest {
        name: "Fav".into(),
        id: Some("example.org/packs/favourites".into()),
        file_version: Some("3".into()),
        ..Default::default()
    };
    let pack = w.t.put(
        "packs/theirs.mncp",
        mistel_core::pack::make_pack(
            &[("lumen.mncf".into(), lumen.into_bytes())],
            &m,
            &[theirs.signing_secret(&r.key_id).unwrap().1],
        )
        .unwrap(),
    );
    // keys.toml names a revoked key of mine with riverbank's key id but another public key; riverbank is trusted
    let mut list = w.list.clone();
    let mut fake = list[0].clone();
    fake.key_id = r.key_id.clone();
    fake.state = "revoked".into();
    list.push(fake);
    let mut trust = w.trust();
    trust.trust("riverbank", {
        let b = mncf::base64::decode_canonical(&r.public).unwrap();
        <[u8; 32]>::try_from(b).unwrap()
    });
    trust.revoke(&r.key_id);
    let cx = Context {
        keys: &list,
        trust: Some(&trust),
        dump_folders: &w.dumps,
        state: &w.state,
    };
    let p = preview(&pack_draft(&pack, &[&mine]), &cx).unwrap();
    assert_eq!(state_of(&p, "The version players have checks out"), "bad");
}

#[test]
fn review3_own_revoked_is_decided_on_the_bytes_read() {
    let mut w = World::new("bytesread");
    let old = w.key("Old");
    let lumen = file(
        "id = \"example.org/lumen\"\n",
        &[("money", "Money", AT_OFFSET)],
    );
    let disk = pack_of(
        &w,
        "packs/fav.mncp",
        "Fav",
        &[("lumen.mncf", lumen)],
        "3",
        &[&old],
    );
    w.keys.revoke(&old).unwrap();
    w.refresh();
    let bytes = std::fs::read(&disk).unwrap();
    let trust = w.trust();
    let p = read_pack(&bytes, Some(&trust)).unwrap();
    // the file is gone by the time the signature is checked again: the bytes read decide
    std::fs::remove_file(&disk).unwrap();
    let cx = Context {
        keys: &w.list,
        trust: Some(&trust),
        dump_folders: &w.dumps,
        state: &w.state,
    };
    let found = pack_revoked(&cx, &p, &bytes);
    assert_eq!(found.keys.len(), 1);
    assert_eq!(found.keys[0].key_id, old);
}

#[test]
fn review3_a_current_key_that_signed_too_is_named() {
    let mut w = World::new("current");
    let old = w.key("Old");
    let current = w.key("Current");
    let lumen = file(
        "id = \"example.org/lumen\"\n",
        &[("money", "Money", AT_OFFSET)],
    );
    let disk = pack_of(
        &w,
        "packs/fav.mncp",
        "Fav",
        &[("lumen.mncf", lumen)],
        "3",
        &[&old, &current],
    );
    w.keys.revoke(&old).unwrap();
    let other = w.key("Other");
    let p = w.preview(&pack_draft(&disk, &[&other])).unwrap();
    let signer = p
        .checks
        .iter()
        .find(|c| c.label == "Signed by a key of v3")
        .unwrap();
    assert_eq!(signer.state, "warn");
    assert_eq!(
        signer.detail[1],
        "Sign with Current too, so players keep getting it automatically"
    );
    assert_eq!(p.problems, 0, "a warning, never a block: {:?}", p.checks);
    let p = w.preview(&pack_draft(&disk, &[&current])).unwrap();
    assert_eq!(state_of(&p, "Signed by a key of v3"), "ok");
    let p = w.preview(&pack_draft(&disk, &[])).unwrap();
    let row = p
        .checks
        .iter()
        .find(|c| c.label == "Signed with a current key")
        .unwrap();
    assert!(
        row.detail[0].ends_with("sign v4 with Current, so players keep getting it automatically")
    );
}

#[test]
fn review3_files_added_to_a_pack_must_check_out() {
    let mut w = World::new("filesigs");
    let mine = w.key("Mine");
    let old = w.key("Old");
    let theirs = Keys::new(&w.t.0.join("theirs"), Box::new(MemoryStore::default()));
    let r = theirs.create("riverbank").unwrap();
    let seed = |k: &Keys, id: &str| k.signing_secret(id).unwrap().1;
    let plain = w.t.put(
        "in/plain.mncf",
        file(
            "id = \"example.org/plain\"\n",
            &[("money", "Money", AT_OFFSET)],
        ),
    );
    let good =
        w.t.put("in/good.mncf", signed_file("good", &[seed(&w.keys, &mine)]));
    let changed = w.t.put(
        "in/changed.mncf",
        signed_file("changed", &[seed(&w.keys, &mine)])
            .replace("name = \"Money\"", "name = \"Money!\""),
    );
    let foreign = w.t.put(
        "in/foreign.mncf",
        signed_file("foreign", &[seed(&theirs, &r.key_id)]),
    );
    let by_old =
        w.t.put("in/old.mncf", signed_file("old", &[seed(&w.keys, &old)]));
    w.keys.revoke(&old).unwrap();
    w.refresh();
    let item = |path: &str, from: &Path| PackItem {
        path: path.into(),
        from: Source {
            path: from.to_path_buf(),
            in_pack: None,
        },
    };
    let mut trust = w.trust();
    trust.revoke(&r.key_id);
    let cx = Context {
        keys: &w.list,
        trust: Some(&trust),
        dump_folders: &w.dumps,
        state: &w.state,
    };
    let draft = |files: Vec<PackItem>| Draft {
        pack: true,
        name: "P".into(),
        keys: vec![mine.clone()],
        files,
        ..Draft::default()
    };
    // unsigned and verified are fine
    let p = preview(
        &draft(vec![item("plain.mncf", &plain), item("good.mncf", &good)]),
        &cx,
    )
    .unwrap();
    assert!(
        !p.checks
            .iter()
            .any(|c| c.label == "Every file's signature checks out"),
        "{:?}",
        p.checks
    );
    // the player's own revoked key: said, not a block
    let p = preview(
        &draft(vec![item("plain.mncf", &plain), item("old.mncf", &by_old)]),
        &cx,
    )
    .unwrap();
    let row = p
        .checks
        .iter()
        .find(|c| c.label == "Every file's signature checks out")
        .unwrap();
    assert_eq!(
        (row.state, row.detail.as_slice()),
        ("warn", &["old.mncf is signed by your revoked key Old: check what it holds before you sign it again".to_string()][..])
    );
    // changed after signing, or revoked by someone else: blocked, each file named
    let p = preview(
        &draft(vec![
            item("changed.mncf", &changed),
            item("foreign.mncf", &foreign),
            item("old.mncf", &by_old),
        ]),
        &cx,
    )
    .unwrap();
    let row = p
        .checks
        .iter()
        .find(|c| c.label == "Every file's signature checks out")
        .unwrap();
    assert_eq!(row.state, "bad");
    assert_eq!(
        row.detail,
        [
            "changed.mncf: it was changed after it was signed: its signature does not verify",
            "foreign.mncf: it is signed by a key that is revoked",
            "old.mncf is signed by your revoked key Old: check what it holds before you sign it again",
        ]
    );
}
