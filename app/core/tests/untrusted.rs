//! Property tests where untrusted bytes come in: files, packs and dumps found by a library scan, key backups, the text
//! of a file that a release changes, and the code modules a port reads. Nothing may panic; a broken input is an error
//! or a listed problem.

mod common;

use common::*;
use mistel_core::library::Library;
use mistel_core::{check, keystore, pack, port, text};
use mncf::module::module_from_bytes;
use proptest::prelude::*;

fn valid_pack() -> Vec<u8> {
    pack::make_pack(
        &[("a.mncf".into(), file().into_bytes())],
        &pack::Manifest { name: "P".into(), ..Default::default() },
        &[],
    )
    .unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn a_scan_takes_any_bytes(cheat in proptest::collection::vec(any::<u8>(), 0..2048),
                              packed in proptest::collection::vec(any::<u8>(), 0..2048),
                              main in proptest::collection::vec(any::<u8>(), 0..2048)) {
        let root = folder("fuzz-scan");
        let exefs = root.join("dump").join(GAME_ID).join("exefs");
        std::fs::create_dir_all(&exefs).unwrap();
        std::fs::write(root.join("x.mncf"), &cheat).unwrap();
        std::fs::write(root.join("x.mncp"), &packed).unwrap();
        let mut nso_like = b"NSO0".to_vec();
        nso_like.extend(&main);
        std::fs::write(exefs.join("main"), &nso_like).unwrap();
        std::fs::write(root.join("good.mncf"), file()).unwrap();
        let index = Library::new().scan(std::slice::from_ref(&root), &[root.join("dump")], None, None).unwrap();
        prop_assert!(index.files.iter().any(|f| f.error.is_none()));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_broken_pack_is_an_error(at in 0usize..4096, value in any::<u8>(), cut in 0usize..4096) {
        let mut p = valid_pack();
        let n = p.len();
        p[at % n] = value;
        p.truncate(cut.max(1) % (n + 1));
        let root = folder("fuzz-pack");
        std::fs::write(root.join("p.mncp"), &p).unwrap();
        let index = Library::new().scan(std::slice::from_ref(&root), &[], None, None).unwrap();
        prop_assert_eq!(index.packs.len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_dump_module_of_any_bytes(at in 0usize..0x200, value in any::<u8>()) {
        let mut data = nso(&code(), BUILD_A);
        let n = data.len();
        data[at % n] ^= value;
        if let Ok(m) = module_from_bytes(&data) {
            let f = file();
            let _ = check::check_bytes(f.as_bytes(), &[("main".into(), &m)], None);
            let good = module_from_bytes(&nso(&code(), BUILD_A)).unwrap();
            let _ = port::port(f.as_bytes(), &good, &m, &port::Options::default(), None, None);
        }
    }

    #[test]
    fn port_reads_any_code(text in proptest::collection::vec(any::<u8>(), 64..1024)) {
        let old = module_from_bytes(&nso(&code(), BUILD_A)).unwrap();
        let new = module_from_bytes(&nso(&text, BUILD_B)).unwrap();
        let _ = port::port(file().as_bytes(), &old, &new, &port::Options::default(), None, None);
        let _ = port::port(file().as_bytes(), &new, &old, &port::Options { old_key: Some("1.0.0".into()), ..Default::default() }, None, None);
    }

    #[test]
    fn backups_and_key_lists_of_any_text(s in ".{0,400}") {
        prop_assert!(keystore::open_backup(&s, "passphrase").is_err());
        let mut t = text::Text::new(&s);
        t.set_top("file_version", "\"2\"", &["id", "name"]);
        t.set_in_table("[update]", "url", "\"https://example.org/x\"");
        t.add_entry(vec!["[[changes]]".into(), "version = \"2\"".into()]);
        prop_assert!(t.text().contains("file_version = \"2\""));
        let _ = check::check_bytes(s.as_bytes(), &[], None);
    }
}
