//! The library index on made-up files, packs and dumps.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::*;
use mistel_core::library::{FitState, Library};
use mistel_core::{pack, Cancel, Error};

fn states(fits: &mistel_core::library::VersionFit) -> Vec<(String, FitState, String)> {
    fits.cheats.iter().map(|f| (f.cheat.clone(), f.state, f.reason.clone())).collect()
}

#[test]
fn files_packs_and_dumps_by_game_and_version() {
    let root = folder("library");
    let (cheats, dumps) = (root.join("cheats"), root.join("dumps"));
    std::fs::create_dir_all(cheats.join("more")).unwrap();
    std::fs::write(cheats.join("example.mncf"), file()).unwrap();
    std::fs::write(cheats.join("more").join("broken.mncf"), "format = \"mncf/2\"\n").unwrap();
    std::fs::write(cheats.join("notes.txt"), "not a cheat file").unwrap();
    let packed = pack::make_pack(
        &[("example.mncf".into(), file().into_bytes())],
        &pack::Manifest { name: "Pack".into(), ..Default::default() },
        &[],
    )
    .unwrap();
    std::fs::write(cheats.join("example.mncp"), packed).unwrap();
    for (version, id) in [("1.0.0", BUILD_A), ("1.0.1", BUILD_B)] {
        let exefs = dumps.join(GAME_ID).join(version).join("exefs");
        std::fs::create_dir_all(&exefs).unwrap();
        std::fs::write(exefs.join("main"), nso(&code(), id)).unwrap();
    }

    let mut lib = Library::new();
    let heard = AtomicUsize::new(0);
    let progress = |done: usize, total: usize| {
        assert!(done <= total);
        heard.fetch_add(1, Ordering::Relaxed);
    };
    let index = lib.scan(std::slice::from_ref(&cheats), std::slice::from_ref(&dumps), Some(&progress), None).unwrap();
    assert_eq!(heard.load(Ordering::Relaxed), 3); // two files and a pack
    assert_eq!(index.dumps.len(), 2);
    assert_eq!(index.packs.len(), 1);
    assert_eq!(index.packs[0].files, vec![("example.mncf".to_string(), "ok".to_string())]);
    assert_eq!(index.files.len(), 3); // the file, the broken one, the file in the pack
    let broken = index.files.iter().find(|f| f.path.ends_with("broken.mncf")).unwrap();
    assert!(matches!(&broken.error, Some(Error::Mncf(e)) if e.code == "format"));

    assert_eq!(index.games.len(), 1);
    let game = &index.games[0];
    assert_eq!((game.game_id.as_str(), game.name.as_deref()), (GAME_ID, Some("Made-up game")));
    assert_eq!(game.files.len(), 2);
    let versions: Vec<(&str, Vec<String>, bool)> =
        game.versions.iter().map(|v| (v.build_id.as_str(), v.versions.clone(), v.dump.is_some())).collect();
    assert_eq!(versions, vec![(BUILD_A, vec!["1.0.0".to_string()], true), (BUILD_B, vec![], true)]);

    let f = index.files.iter().find(|f| f.path.ends_with("example.mncf")).unwrap();
    assert_eq!(f.fits.len(), 2);
    assert!(f.fits.iter().all(|v| v.checked));
    let s = |id: &str, st: FitState, r: &str| (id.to_string(), st, r.to_string());
    assert_eq!(
        states(&f.fits[0]),
        vec![s("money", FitState::Fits, ""), s("by-pattern", FitState::Fits, ""), s("raw-only", FitState::Fits, "")]
    );
    assert_eq!(
        states(&f.fits[1]),
        vec![
            s("money", FitState::NeedsPort, "build-unknown"),
            s("by-pattern", FitState::Fits, ""),
            s("raw-only", FitState::NotThere, "build-unknown"),
        ]
    );

    // without the dumps: only what the file says, and the fits are worked out again
    let index = lib.scan(std::slice::from_ref(&cheats), &[], None, None).unwrap();
    let f = index.files.iter().find(|f| f.path.ends_with("example.mncf")).unwrap();
    assert_eq!(f.fits.len(), 1);
    assert!(!f.fits[0].checked);
    assert!(f.fits[0].cheats.iter().all(|c| c.state == FitState::Fits));

    // a changed file is read again; the others are kept
    std::fs::write(cheats.join("example.mncf"), file().replace("Library example", "Changed")).unwrap();
    let index = lib.scan(std::slice::from_ref(&cheats), &[], None, None).unwrap();
    assert!(index.files.iter().any(|f| f.name == "Changed"));
    assert!(index.files.iter().any(|f| f.in_pack.is_some() && f.name == "Library example"));

    let cancel = Cancel::new();
    cancel.cancel();
    assert_eq!(lib.scan(&[cheats], &[], None, Some(&cancel)).unwrap_err(), Error::Cancelled);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn folders_that_are_not_there_are_problems() {
    let mut lib = Library::new();
    let index = lib.scan(&[folder("none").join("missing")], &[], None, None).unwrap();
    assert_eq!(index.problems.len(), 1);
    assert!(index.files.is_empty());
}

#[test]
fn types_serialize_for_the_window() {
    let root = folder("serde");
    std::fs::write(root.join("example.mncf"), file()).unwrap();
    let index = Library::new().scan(std::slice::from_ref(&root), &[], None, None).unwrap();
    let json = serde_json::to_value(&index).unwrap();
    assert_eq!(json["files"][0]["fits"][0]["cheats"][0]["state"], "fits");
    assert_eq!(json["games"][0]["game_id"], GAME_ID);
    let err = serde_json::to_value(Error::Mncf(mncf::MncfError::new("format", "x"))).unwrap();
    assert_eq!(err["kind"], "mncf");
    assert_eq!(err["code"], "format");
    assert_eq!(err["message"], "format: x");
    // Every error also carries the problem the app shows for it, with the message as its detail.
    assert_eq!(err["problem"]["detail"], "format: x");
    assert_eq!(err["problem"]["code"], "format");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_stopped_scan_keeps_what_it_read_and_changed_files_are_read_again() {
    let root = folder("stopped");
    for n in ["a", "b"] {
        std::fs::write(root.join(format!("{n}.mncf")), file()).unwrap();
    }
    let a = root.join("a.mncf");
    let folders = std::slice::from_ref(&root);
    let names = |lib: &mut Library| -> Vec<String> {
        lib.scan(folders, &[], None, None).unwrap().files.into_iter().map(|f| f.name).collect()
    };
    let mut lib = Library::new();
    assert_eq!(names(&mut lib), ["Library example", "Library example"]);

    let cancel = Cancel::new();
    let stop = |done: usize, _: usize| {
        if done == 1 {
            cancel.cancel();
        }
    };
    assert_eq!(lib.scan(folders, &[], Some(&stop), Some(&cancel)).unwrap_err(), Error::Cancelled);

    // other bytes of the same size and time: only a scan that kept its cache shows the old name
    let when = std::fs::metadata(&a).unwrap().modified().unwrap();
    std::fs::write(&a, file().replace("Library example", "Library exampl2")).unwrap();
    std::fs::File::options().write(true).open(&a).unwrap().set_modified(when).unwrap();
    assert_eq!(names(&mut lib), ["Library example", "Library example"], "the stopped scan lost what it had read");

    // a new time, or a new size, is read again
    std::fs::File::options().write(true).open(&a).unwrap().set_modified(when + Duration::from_secs(2)).unwrap();
    assert_eq!(names(&mut lib), ["Library exampl2", "Library example"]);
    std::fs::write(&a, file().replace("Library example", "Changed")).unwrap();
    assert_eq!(names(&mut lib), ["Changed", "Library example"]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_broken_dump_module_is_named_by_every_scan() {
    let root = folder("dump-problems");
    let (cheats, dumps) = (root.join("cheats"), root.join("dumps"));
    std::fs::create_dir_all(&cheats).unwrap();
    std::fs::write(cheats.join("example.mncf"), file()).unwrap();
    let exefs = dumps.join(GAME_ID).join("1.0.0").join("exefs");
    std::fs::create_dir_all(&exefs).unwrap();
    std::fs::write(exefs.join("main"), nso(&code(), BUILD_A)).unwrap();
    std::fs::write(exefs.join("subsdk0"), b"NSO0, cut short").unwrap();
    let mut lib = Library::new();
    let mut broken = || {
        let index = lib.scan(std::slice::from_ref(&cheats), std::slice::from_ref(&dumps), None, None).unwrap();
        index.problems.iter().filter(|(p, _)| p.ends_with("subsdk0")).count()
    };
    assert_eq!(broken(), 1);
    assert_eq!(broken(), 1, "a scan that read nothing again still names the broken module");
    std::fs::remove_dir_all(root).unwrap();
}
