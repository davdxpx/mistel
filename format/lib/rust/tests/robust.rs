//! Broken input never makes the library panic: the files of the conformance suite, changed byte by byte in many
//! ways, go through every reader. The changes come from a fixed seed, so a failure always comes back the same; the
//! fuzz targets in fuzz/ search far more widely.

use std::path::Path;
use std::sync::Arc;

use mncf::convert::{self, Options, PatchSource, Source};
use mncf::evaluate::{Module, Runtime};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const INTERESTING: [&[u8]; 12] =
    [b"[", b"]", b"{", b"\"", b"=", b"\n", b".", b"0xFFFFFFFFFFFFFFFF", b"-1", b"[[cheat]]", b"\\u0000", b"\xFF"];

fn mutate(rng: &mut Rng, data: &[u8]) -> Vec<u8> {
    let mut out = data.to_vec();
    for _ in 0..1 + rng.below(4) {
        let at = rng.below(out.len() + 1);
        match rng.below(5) {
            0 if !out.is_empty() => {
                let i = at.min(out.len() - 1);
                out[i] = rng.next() as u8;
            }
            1 if !out.is_empty() => {
                let n = rng.below(16).min(out.len() - at.min(out.len()));
                out.drain(at.min(out.len())..at.min(out.len()) + n);
            }
            2 => {
                let piece = INTERESTING[rng.below(INTERESTING.len())];
                out.splice(at..at, piece.iter().copied());
            }
            3 if !out.is_empty() => {
                let i = at.min(out.len() - 1);
                let n = rng.below(32).min(out.len() - i);
                let copy = out[i..i + n].to_vec();
                out.splice(at..at, copy);
            }
            _ => out.truncate(at),
        }
    }
    out
}

fn files(dir: &Path, ext: &str) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == ext) {
            out.push((p.clone(), std::fs::read(&p).unwrap()));
        }
    }
    // the same order on every system, so the same broken inputs everywhere
    out.sort();
    out.into_iter().map(|(_, d)| d).collect()
}

fn suite() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests")
}

/// The text of every file case: its `text`, from the case file.
fn case_texts() -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for kind in ["cases", "passes"] {
        for raw in files(&suite().join(kind), "toml") {
            let case = mncf::toml::parse(std::str::from_utf8(&raw).unwrap()).unwrap();
            if let Some(t) = case.get("text").and_then(|v| v.as_str()) {
                out.push(t.as_bytes().to_vec());
            }
        }
    }
    out.extend(files(&suite().join("cases"), "mncf"));
    out
}

fn runtime(platform: &str) -> Runtime {
    let mut rt = Runtime::new(platform);
    let image: Vec<u8> = (0..0x3000u32).map(|i| (i * 13 % 256) as u8).collect();
    rt.modules
        .push(("main".into(), Module::new(Some("A1B2C3D4E5F60718"), 0x8000000, Some(Arc::new(image)), None, None)));
    rt.regions.push(("heap".into(), (0x10000000, 0x10000)));
    rt.memory =
        Some(Box::new(
            |a, n| {
                if (0x10000000..0x10010000).contains(&a) && n <= 0x100 {
                    Some(vec![0x10; n])
                } else {
                    None
                }
            },
        ));
    rt
}

#[test]
fn broken_files_load_or_fail_cleanly() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for text in case_texts() {
        for _ in 0..60 {
            let data = mutate(&mut rng, &text);
            let Ok(f) = mncf::load(&data, None) else { continue };
            let rt = runtime(f.platform.name);
            let _ = mncf::evaluate(&f, &rt, &mncf::Choices::default());
            let written = mncf::write::write_file(&f);
            assert!(mncf::load(written.as_bytes(), None).is_ok(), "the writer's text of a loaded file does not load");
            let ids: Vec<String> = f.cheats.iter().map(|c| c.id.clone()).collect();
            let mut eng = mncf::Engine::new(Arc::new(f), rt, &mncf::Choices::default(), 60.0).unwrap();
            for id in &ids {
                let _ = eng.switch(id, true);
            }
            eng.tick(None, None);
            eng.tick(None, Some(10.0));
            eng.stop();
        }
    }
}

#[test]
fn broken_packs_read_or_fail_cleanly() {
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let dir = suite().join("packs/files");
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        entries.push((p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap()));
    }
    entries.sort();
    let pick = |n: &str| entries.iter().find(|(x, _)| x == n).map(|(_, d)| d.clone()).unwrap();
    let zip = mncf::zip::write_stored(&[("pack.toml", &pick("pack.toml")), ("example.mncf", &pick("example.mncf"))]);
    for _ in 0..3000 {
        let data = mutate(&mut rng, &zip);
        let _ = mncf::pack::read_pack(&data, None);
    }
}

#[test]
fn broken_modules_and_blocks_fail_cleanly() {
    let mut rng = Rng(0x0123_4567_89AB_CDEF);
    let mut nso = vec![0u8; 0x100];
    nso[..4].copy_from_slice(b"NSO0");
    nso[0x0C] = 1; // the code segment is compressed
    let block = [0x35u8, b'a', b'b', b'c', 3, 0];
    for (i, v) in [
        (0x10, 0x100u32),
        (0x14, 0),
        (0x18, 12),
        (0x20, 0x106),
        (0x24, 0x1000),
        (0x30, 0x106),
        (0x34, 0x2000),
        (0x60, 6),
    ] {
        nso[i..i + 4].copy_from_slice(&v.to_le_bytes());
    }
    nso.extend_from_slice(&block);
    assert_eq!(&mncf::module::parse_nso(&nso).unwrap().image[..12], b"abcabcabcabc");
    for _ in 0..3000 {
        let data = mutate(&mut rng, &nso);
        if let Ok(m) = mncf::module::module_from_bytes(&data) {
            if !m.image.is_empty() && m.image.len() < 1 << 16 {
                let _ = mncf::pattern::make_pattern(&m, m.image.len() / 2, 4, 64, 1000);
            }
        }
        let _ = mncf::lz4::decompress(&data, 1 << 12);
    }
}

#[test]
fn broken_sources_convert_or_fail_cleanly() {
    let mut rng = Rng(0xDEAD_BEEF_CAFE_F00D);
    let options = Options::new("0100000000ABC000");
    let mut sources: Vec<(bool, Vec<u8>)> = Vec::new();
    for raw in files(&suite().join("convert"), "toml") {
        let case = mncf::toml::parse(std::str::from_utf8(&raw).unwrap()).unwrap();
        let patches = case.get("from").and_then(|v| v.as_str()) == Some("patches");
        for s in case.get("source").and_then(|v| v.as_array()).into_iter().flatten() {
            let t = s.as_table().unwrap();
            if let Some(text) = t.get("text").and_then(|v| v.as_str()) {
                sources.push((patches, text.as_bytes().to_vec()));
            }
        }
    }
    assert!(!sources.is_empty());
    let image: Vec<u8> = (0..0x800u32).map(|i| (i * 31 % 256) as u8).collect();
    let module = mncf::module::module_from_bytes(&image).unwrap();
    for (patches, text) in &sources {
        for _ in 0..80 {
            let data = mutate(&mut rng, text);
            if *patches {
                let src = PatchSource {
                    data: data.clone(),
                    module: Some(module.clone()),
                    file_name: Some("0123456789ABCDEF.pchtxt".into()),
                    set_name: None,
                    module_name: "main".into(),
                    build_id: None,
                    version: None,
                    build_key: None,
                };
                if let Ok(conv) = convert::from_patches(&[src], &options) {
                    assert!(mncf::load(conv.text.as_bytes(), None).is_ok(), "converted patches do not load");
                }
                continue;
            }
            let Ok(text) = String::from_utf8(data) else { continue };
            for m in [None, Some(module.clone())] {
                let src = Source {
                    build_id: "0123456789ABCDEF".into(),
                    text: text.clone(),
                    version: None,
                    module: m,
                    build_key: None,
                };
                if let Ok(conv) = convert::from_atmosphere(&[src], &options) {
                    let f = mncf::load(conv.text.as_bytes(), None).expect("converted cheats load");
                    for prefer in ["raw", "core"] {
                        let _ = convert::to_atmosphere(
                            &f,
                            "0123456789ABCDEF",
                            Some(&module),
                            prefer,
                            None,
                            None,
                            &convert::ATMOSPHERE_LIMITS,
                        );
                    }
                }
            }
        }
    }
}
