use super::adb::{Link, Reach};
use super::fake::Fake;
use super::*;

/// Made up: the game, its title and build IDs, offsets, values and names.
const FILE: &str = r#"format = "mncf/1"
name = "Lumen Drift cheats"
file_version = "5"

[game]
platform = "switch"
id = "0100000000ABC000"
name = "Lumen Drift"

[builds."1.0.0"]
modules = { main = "A1B2C3D4E5F60718" }

[builds."1.0.2"]
modules = { main = "1122334455667788" }

[[cheat]]
id = "master"
name = "Master code"
master = true

  [[cheat.write]]
  at = { region = "heap", offset = 0x10 }
  type = "u32"
  value = 1

[[cheat]]
id = "coins"
name = "Coins never run out"

  [cheat.values.coins]
  type = "u32"
  default = 9999

  [[cheat.write]]
  at = { module = "main", offsets = { "1.0.0" = 0x1A2B00, "1.0.2" = 0x1A2B30 } }
  type = "u32"
  value = "$coins"

[[cheat]]
id = "keys"
name = "All keys"
tags = ["touches_save"]

  [[cheat.write]]
  at = { region = "heap", offset = 0x2000 }
  type = "u8"
  value = 255

[[cheat]]
id = "items"
name = "Item counts"

  [[cheat.write]]
  at = { module = "main", offsets = { "1.0.0" = 0x3BC2000 } }
  type = "u16"
  value = 99

[[cheat]]
id = "hp-view"
name = "Health"
run = "monitor"

  [[cheat.read]]
  at = { region = "heap", offset = 0x1300 }
  type = "u16"
  label = "HP"
"#;

const TITLE: &str = "0100000000ABC000";
const B102: &str = "1122334455667788";
const PKG: &str = "dev.nxnative.android.test.peanuts";

fn loaded() -> Loaded {
    let mut l = load_bytes("lumen-drift.mncf", FILE.as_bytes(), false, None).unwrap();
    l.modified = 1_765_000_000;
    l
}

fn target() -> Target {
    Target {
        serial: "THOR0000TEST01".into(),
        package: PKG.into(),
        clock_skew: Some(0),
    }
}

fn request() -> StateRequest {
    StateRequest {
        target: target(),
        source: SourceRef {
            path: "lumen-drift.mncf".into(),
            in_pack: None,
        },
        game: None,
    }
}

/// A journal folder of its own for each test (the tests run side by side).
fn journal() -> save::Journal {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    save::Journal(
        std::env::temp_dir().join(format!("mistel-device-test-{}-{n}", std::process::id())),
    )
}

fn no_wait(_: Duration) {}

fn made_102() -> Made {
    let l = loaded();
    make(&[&l.files[0]])
        .unwrap()
        .into_iter()
        .find(|m| m.build == B102)
        .unwrap()
}

#[test]
fn a_file_becomes_one_peanuts_file_a_build() {
    let l = loaded();
    let made = make(&[&l.files[0]]).unwrap();
    assert_eq!(
        made.iter().map(|m| m.build.as_str()).collect::<Vec<_>>(),
        vec!["A1B2C3D4E5F60718", B102]
    );
    let m = &made[1];
    // the switchable entries, each named for its cheat; the master is one entry of its own
    let names: Vec<(&str, &str)> = m
        .names
        .iter()
        .map(|(_, id, n)| (id.as_str(), n.as_str()))
        .collect();
    assert_eq!(
        names,
        vec![("coins", "Coins never run out"), ("keys", "All keys")]
    );
    assert!(m.text.starts_with("{Master code}"));
    // Item counts has no place in 1.0.2; the monitor is no Atmosphère code
    let left: Vec<&str> = m.left.iter().map(|(_, id, _)| id.as_str()).collect();
    assert!(
        left.contains(&"items") && left.contains(&"hp-view"),
        "{left:?}"
    );
}

const STATUS: &str = r#"{"schema":1,"written":1765000123456,
  "app":{"package":"dev.nxnative.android.test.peanuts","version":"0.1.11-test"},
  "game":{"running":true,"title_id":"0100000000ABC000","name":"Lumen Drift","since":1765000100000},
  "library":[{"title_id":"0100000000ABC000","name":"Lumen Drift","state":"ready","pack":"/sdcard/Peanuts/packs/lumen"}]}"#;

fn listing(ours: &str, ours_mtime: i64) -> String {
    let merged = "{Master code}\n580F0000 00000010\n\n[Coins never run out]\n04000000 001A2B30 0000270F\n\n[All keys (lumen-drift.mncf)]\n01000000 00002000 000000FF\n";
    format!(
        "@@now 1765000200\n\
./{B102}.txt|300|1765000100\n\
./{B102}.enabled|20|1765000150\n\
./sources/Community/source.tsv|50|1764000000\n\
./sources/Community/{B102}.txt|90|1764000000\n\
./sources/mistel-lumen-drift-be365f/source.tsv|60|{ours_mtime}\n\
./sources/mistel-lumen-drift-be365f/{B102}.txt|{}|{ours_mtime}\n\
@@file {B102}.enabled\nCoins never run out\n\n@@end\n\
@@file sources/Community/source.tsv\nname\tCommunity\nadded\t1764000000000\nenabled\t1\n\n@@end\n\
@@file sources/mistel-lumen-drift-be365f/source.tsv\nname\tlumen-drift.mncf\nfrom\tfile\nadded\t1765000000000\nenabled\t1\n\n@@end\n\
@@file {B102}.txt\n{merged}\n@@end\n\
@@file sources/mistel-lumen-drift-be365f/{B102}.txt\n{ours}\n@@end\n",
        ours.len()
    )
}

fn device(listing: &str) -> Fake {
    Fake::new(vec![
        (vec!["status.json"], STATUS),
        (
            vec!["/sdcard/Peanuts/packs/lumen/pack.tsv"],
            "title\t0100000000ABC000\nbuild\tmain=1122334455667788AABBCCDDEEFF0011\n",
        ),
        (vec!["run-as", "files/cheats/0100000000ABC000"], listing),
    ])
}

#[test]
fn the_state_reads_the_device_as_peanuts_has_it() {
    let fake = device(&listing(
        "[Coins never run out]\n04000000 001A2B30 00000001",
        1_764_990_000,
    ));
    let s = state(&fake, &request(), &loaded()).unwrap();
    assert_eq!(s.file.game_id, TITLE);
    assert_eq!(s.file.version.as_deref(), Some("5"));
    assert!(s.status_known && s.game.running);
    let b = s.build.as_ref().unwrap();
    assert_eq!(
        (b.id.as_str(), b.version.as_deref(), b.from),
        (B102, Some("1.0.2"), "pack")
    );
    // coins and keys fit 1.0.2; items has no offset for it
    assert_eq!((s.fits, s.total), (2, 3));

    let row = |id: &str| s.cheats.iter().find(|c| c.id == id).unwrap();
    assert_eq!(row("master").on, Some(true));
    assert_eq!(
        (row("coins").key.as_deref(), row("coins").on),
        (Some("Coins never run out"), Some(true))
    );
    assert_eq!(row("coins").value.as_deref(), Some("9999"));
    // renamed by Peanuts where another source had the name; off in .enabled
    assert_eq!(
        (row("keys").key.as_deref(), row("keys").on),
        (Some("All keys (lumen-drift.mncf)"), Some(false))
    );
    assert!(row("keys").touches_save);
    // offsets for 1.0.0 only: it needs a port to 1.0.2
    assert_eq!(
        (row("items").fit, row("items").key.as_deref()),
        (FitState::NeedsPort, None)
    );
    assert!(row("items").left_out.is_some());

    assert_eq!(s.monitors.len(), 1);
    assert_eq!(s.monitors[0].labels, vec!["HP"]);

    // Mistel's copy differs and was written before the file was last changed
    assert!(s.push.there && s.push.enabled);
    let copies: Vec<(&str, CopyState)> = s
        .push
        .builds
        .iter()
        .map(|c| (c.build.as_str(), c.copy))
        .collect();
    assert_eq!(
        copies,
        vec![
            ("A1B2C3D4E5F60718", CopyState::Missing),
            (B102, CopyState::Older)
        ]
    );
    assert_eq!(s.push.others.len(), 1);
    assert_eq!(s.push.others[0].name, "Community");
    // the listing named the merged file and Mistel's own files
    let lines = fake.lines();
    let last = lines.iter().rev().find(|l| l.contains("run-as")).unwrap();
    assert!(last.contains(&format!("sources/mistel-lumen-drift-be365f/A1B2C3D4E5F60718.txt sources/mistel-lumen-drift-be365f/{B102}.txt {B102}.txt")));
}

#[test]
fn the_copy_is_same_or_newer() {
    let m = made_102();
    let s = state(
        &device(&listing(&m.text, 1_764_000_000)),
        &request(),
        &loaded(),
    )
    .unwrap();
    assert_eq!(s.push.builds[1].copy, CopyState::Same);
    let s = state(
        &device(&listing("[Other]\n04000000 0 1", 1_765_500_000)),
        &request(),
        &loaded(),
    )
    .unwrap();
    assert_eq!(s.push.builds[1].copy, CopyState::Newer);
    // the device's clock is an hour ahead: its file of 1 765 003 000 was written at 1 764 999 400 here, before
    let mut r = request();
    r.target.clock_skew = Some(3600);
    let s = state(
        &device(&listing("[Other]\n04000000 0 1", 1_765_003_000)),
        &r,
        &loaded(),
    )
    .unwrap();
    assert_eq!(s.push.builds[1].copy, CopyState::Older);
}

#[test]
fn the_copy_is_known_before_the_game_ever_started() {
    // no pack, no start yet: the version is not known, Mistel's own copy still is
    let m = made_102();
    let listing = format!(
        "@@now 1765000200\n./sources/mistel-lumen-drift-be365f/{B102}.txt|1|1764000000\n@@file sources/mistel-lumen-drift-be365f/{B102}.txt\n{}\n@@end\n",
        m.text
    );
    let fake = Fake::new(vec![(vec!["status.json"], ""), (vec!["run-as"], &listing)]);
    let s = state(&fake, &request(), &loaded()).unwrap();
    assert!(s.build.is_none());
    assert_eq!(s.push.builds[1].copy, CopyState::Same);
    assert_eq!(
        fake.lines()
            .iter()
            .filter(|l| l.contains("cd files/cheats"))
            .count(),
        1
    );
}

#[test]
fn without_a_pack_the_last_start_names_the_build() {
    let fake = Fake::new(vec![
        (vec!["status.json"], ""),
        (vec!["run-as"], &listing("x", 1)),
    ]);
    let s = state(&fake, &request(), &loaded()).unwrap();
    assert!(!s.status_known);
    assert_eq!(s.build.as_ref().map(|b| b.from), Some("last-start"));
}

#[test]
fn a_build_that_is_not_debuggable_shows_why() {
    let fake = Fake::new(vec![
        (vec!["status.json"], ""),
        (
            vec!["run-as"],
            "run-as: package not debuggable: dev.nxnative.android.peanutsdev\n",
        ),
    ]);
    let mut r = request();
    r.target.package = "dev.nxnative.android.peanutsdev".into();
    let s = state(&fake, &r, &loaded()).unwrap();
    assert!(s.problem.unwrap().contains("not debuggable"));
    assert!(s.build.is_none());
    assert!(s.cheats.iter().all(|c| c.on.is_none()));
}

#[test]
fn push_writes_and_reads_back() {
    let l = loaded();
    let made = make(&[&l.files[0]]).unwrap();
    let mut back = String::from("@@now 1765000200\n");
    for m in &made {
        back.push_str(&format!(
            "./sources/mistel-lumen-drift-be365f/{}.txt|1|1765000200\n",
            m.build
        ));
    }
    for m in &made {
        back.push_str(&format!(
            "@@file sources/mistel-lumen-drift-be365f/{}.txt\n{}\n@@end\n",
            m.build, m.text
        ));
    }
    // source.tsv reads back as it was written last
    back.push_str("./sources/mistel-lumen-drift-be365f/source.tsv|1|1765000200\n@@file sources/mistel-lumen-drift-be365f/source.tsv\n{last_input}\n@@end\n");
    let fake = Fake::device(vec![
        (vec!["run-as", "mistel-lumen-drift-be365f/"], &back),
        (vec!["run-as"], "@@now 1\n"),
    ]);
    assert_eq!(push(&fake, &request(), &l, false).unwrap(), 2);
    let lines = fake.lines();
    assert_eq!(lines.iter().filter(|x| x.contains("exec-in")).count(), 3);
    assert!(lines
        .iter()
        .any(|x| x.contains("sources/mistel-lumen-drift-be365f/A1B2C3D4E5F60718.txt.mistel")));
    let st = fake.inputs()[2].clone();
    assert!(
        st.starts_with("name\tlumen-drift.mncf\nfrom\tfile\nadded\t")
            && st.ends_with("enabled\t1\n"),
        "{st}"
    );

    // a file that did not arrive whole is an error
    let short = Fake::device(vec![(vec!["run-as"], "@@now 1\n")]);
    assert!(push(&short, &request(), &l, false)
        .unwrap_err()
        .contains("did not arrive whole"));
}

#[test]
fn a_pack_is_one_source_with_its_files_merged() {
    let other = FILE
        .replace("Lumen Drift cheats", "Lumen Drift extras")
        .replace("\"coins\"", "\"gems\"")
        .replace("Coins never run out", "Gems");
    let pack = mistel_core::pack::make_pack(
        &[
            ("lumen-drift.mncf".into(), FILE.as_bytes().to_vec()),
            ("extras.mncf".into(), other.into_bytes()),
        ],
        &mistel_core::pack::Manifest {
            name: "Lumen pack".into(),
            ..Default::default()
        },
        &[],
    )
    .unwrap();
    let l = load_bytes("lumen.mncp", &pack, true, None).unwrap();
    assert_eq!(
        (l.is_pack, l.files.len(), l.stem.as_str()),
        (true, 2, "lumen")
    );
    let made = make(&l.files.iter().collect::<Vec<_>>()).unwrap();
    let m = made.iter().find(|m| m.build == B102).unwrap();
    let ids: Vec<(usize, &str)> = m.names.iter().map(|(k, id, _)| (*k, id.as_str())).collect();
    assert!(
        ids.contains(&(0, "coins")) && ids.contains(&(1, "gems")),
        "{ids:?}"
    );
    // one master entry for both files
    assert_eq!(m.text.matches('{').count(), 1);

    let one = load_bytes("lumen.mncp", &pack, true, Some("extras.mncf")).unwrap();
    assert_eq!(
        (one.is_pack, one.files.len(), one.label.as_str()),
        (false, 1, "extras.mncf")
    );
    assert!(load_bytes("lumen.mncp", &pack, true, Some("nope.mncf")).is_err());
    assert!(load_bytes("x.mncf", b"not toml [", false, None).is_err());
}

#[test]
fn discovery_asks_every_ready_device() {
    let fake = Fake::new(vec![
        (vec!["devices", "-l"], "List of devices attached\nTHOR0000TEST01 device usb:1-4 model:AYN_Thor transport_id:3\nPHONE00002 unauthorized usb:1-2 transport_id:5\n"),
        (vec!["-s THOR0000TEST01", "exec-out"], "maker=AYN\nmodel=AYN Thor\nandroid=13\nnow=4102444800\npkg=dev.nxnative.android.test.peanuts\n  versionName=0.1.11\n  pkgFlags=[ DEBUGGABLE ]\n"),
        (vec!["mdns"], "List of discovered mdns services\nadb-PHONE3-Xy\t_adb-tls-connect._tcp\tphone.test:40001\n"),
    ]);
    let seen = Seen::default();
    let d = discover(&fake, Path::new("/sdk/adb"), &seen);
    assert_eq!(d.adb.path.as_deref(), Some("/sdk/adb"));
    assert_eq!(d.devices.len(), 2);
    let thor = &d.devices[0];
    assert_eq!(
        (
            thor.reach,
            thor.link,
            thor.model.as_deref(),
            thor.android.as_deref()
        ),
        (Reach::Ready, Link::Usb, Some("AYN Thor"), Some("13"))
    );
    assert_eq!(thor.peanuts.len(), 1);
    assert!(thor.clock_skew.unwrap() > 0);
    // the unauthorized phone is not asked anything
    assert_eq!(d.devices[1].reach, Reach::Unauthorized);
    assert!(!fake.lines().iter().any(|l| l.contains("-s PHONE00002")));
    assert_eq!(d.found.len(), 1);
    // asked again within the time it is kept: the device is not asked about itself again
    let again = discover(&fake, Path::new("/sdk/adb"), &seen);
    assert_eq!(again.devices[0].peanuts.len(), 1);
    assert_eq!(
        fake.lines()
            .iter()
            .filter(|l| l.contains("getprop"))
            .count(),
        1
    );

    let broken = Fake::new(vec![]).failing(
        vec!["devices"],
        "error: could not install *smartsocket* listener: Address already in use\n",
    );
    let d = discover(&broken, Path::new("adb"), &Seen::default());
    assert!(d.adb.error.unwrap().contains("Address already in use"));
}

#[test]
fn connect_and_pair_say_what_adb_said() {
    let fake = Fake::new(vec![
        (vec!["connect"], "connected to thor.test:40100\n"),
        (
            vec!["pair"],
            "Successfully paired to thor.test:41231 [guid=adb-X]\n",
        ),
    ]);
    assert!(connect(&fake, "thor.test:40100").is_ok());
    assert!(pair(&fake, "thor.test:41231", "123456").is_ok());
    assert!(pair(&fake, "thor.test:41231", "12a").is_err());
    assert!(connect(&fake, "thor.test; reboot").is_err());
    let refused = Fake::new(vec![(
        vec!["connect"],
        "failed to connect to 'other.test:40100': Connection refused\n",
    )]);
    assert!(connect(&refused, "other.test:40100")
        .unwrap_err()
        .contains("Connection refused"));
}

#[test]
fn a_missing_command_is_told_apart() {
    let a = peanuts::Answer {
        ok: Some(false),
        error: Some("bad_args".into()),
        message: Some(
            "do is fps_cap, console_mode, second_screen, controls, amiibo here, not cheat".into(),
        ),
        ..Default::default()
    };
    let s = said(a.clone(), "cheat");
    assert!(!s.ok && s.missing);
    assert!(
        !said(
            peanuts::Answer {
                message: Some("value is on or off".into()),
                ..a.clone()
            },
            "cheat"
        )
        .missing
    );
    let not_running = said(
        peanuts::Answer {
            error: Some("not_running".into()),
            message: None,
            ..a
        },
        "cheat",
    );
    assert!(!not_running.missing);
    assert!(
        said(
            peanuts::Answer {
                ok: Some(true),
                ..Default::default()
            },
            "play"
        )
        .ok
    );
}

#[test]
fn the_pack_names_the_build() {
    assert_eq!(
        pack_build("title\tX\nbuild\tmain=1122334455667788aabb\n").as_deref(),
        Some(B102)
    );
    assert_eq!(pack_build("build\tsubsdk0=1122334455667788\n"), None);
    assert_eq!(pack_build(""), None);
}

const EXT: &str = "/sdcard/Android/data/dev.nxnative.android.test.peanuts/files";

fn save_device(env: &str) -> Fake {
    Fake::device(vec![
        (vec!["cp -r"], "@@copied\n"),
        (vec!["@@there"], env),
        (vec!["echo @@ok"], "@@ok\n"),
        (vec!["am start"], "Starting: Intent { cmp=x }\n"),
        (
            vec!["status.json"],
            r#"{"written":1,"game":{"running":true,"title_id":"0100000000ABC000"},"last_result":{"id":"{id}","ok":true,"pending":false}}"#,
        ),
    ])
}

#[test]
fn a_start_from_mistel_plays_on_a_copy_of_the_save() {
    let fake = save_device("");
    let s = run_game(&fake, &target(), TITLE, true, &journal(), &no_wait).unwrap();
    assert!(s.ok);
    let copy = format!("{EXT}/saves-mistel/{TITLE}");
    assert_eq!(s.save_copy.as_deref(), Some(copy.as_str()));
    let lines = fake.lines();
    let at = |w: &str| {
        lines
            .iter()
            .position(|l| l.contains(w))
            .unwrap_or_else(|| panic!("no call with {w}"))
    };
    // copy, env file, then the start; the env file goes again once the game runs
    assert!(at("cp -r") < at("exec-in") && at("exec-in") < at("am start"));
    assert!(lines[at("cp -r")].contains(&format!("cp -r {EXT}/saves/{TITLE}/. {copy}/")));
    assert_eq!(fake.inputs()[0], format!("DM_SAVE={copy}\n"));
    let gone = format!("rm -f {EXT}/env-{TITLE}.txt");
    assert!(lines.iter().rposition(|l| l.contains(&gone)).unwrap() > at("am start"));
}

#[test]
fn an_env_file_keeps_its_other_lines_and_comes_back() {
    let fake = save_device("@@there\nDM_VK_PACE_LOG=2000\n");
    let j = journal();
    let p = save::prepare(&fake, &target(), TITLE, &j).unwrap();
    assert!(p.made);
    assert_eq!(p.env_before.as_deref(), Some("DM_VK_PACE_LOG=2000\n"));
    assert_eq!(
        fake.inputs()[0],
        format!("DM_VK_PACE_LOG=2000\nDM_SAVE={EXT}/saves-mistel/{TITLE}\n")
    );
    // kept on this computer until it is put back
    assert_eq!(
        j.kept(&target(), TITLE),
        Some(Some("DM_VK_PACE_LOG=2000\n".to_string()))
    );
    save::put_back(&fake, &target(), TITLE, p.env_before.as_deref(), &j).unwrap();
    assert_eq!(fake.inputs().last().unwrap(), "DM_VK_PACE_LOG=2000\n");
    assert!(j.kept(&target(), TITLE).is_none());
}

#[test]
fn no_start_without_the_copy() {
    // the copy fails: nothing is written and nothing starts
    let fake = Fake::new(vec![
        (vec!["@@there"], ""),
        (vec!["cp -r"], "cp: No space left on device\n"),
    ]);
    assert!(
        run_game(&fake, &target(), TITLE, true, &journal(), &no_wait)
            .unwrap_err()
            .contains("could not be copied")
    );
    assert!(!fake
        .lines()
        .iter()
        .any(|l| l.contains("am start") || l.contains("exec-in")));
    // the env file does not take: nothing starts either
    let fake = Fake::new(vec![
        (vec!["cp -r"], "@@copied\n"),
        (vec!["@@there"], ""),
        (vec!["exec-in"], ""),
        (vec!["sha256sum"], "{sha256}  x\n"),
        (vec!["&& mv "], ""),
        (vec!["rm -f "], ""),
        (vec!["[ ! -e"], "@@ok\n"),
        (vec!["echo @@ok"], ""),
    ]);
    assert!(
        run_game(&fake, &target(), TITLE, true, &journal(), &no_wait)
            .unwrap_err()
            .contains("own save")
    );
    assert!(!fake.lines().iter().any(|l| l.contains("am start")));
    // an env file that cannot be read is not overwritten
    let fake = Fake::new(vec![
        (vec!["cp -r"], "@@copied\n"),
        (vec!["@@there"], "@@there\n@@unreadable\n"),
    ]);
    assert!(save::prepare(&fake, &target(), TITLE, &journal()).is_err());
    assert!(!fake.lines().iter().any(|l| l.contains("exec-in")));
}

#[test]
fn review_the_developer_build_plays_on_a_copy_too() {
    // Peanuts' GameActivity.testApp() holds for every -PnxApp=peanuts build: the developer build takes DM_SAVE too
    let mut dev = target();
    dev.package = adb::DEV_BUILD.into();
    let fake = save_device("");
    let s = run_game(&fake, &dev, TITLE, true, &journal(), &no_wait).unwrap();
    assert_eq!(
        s.save_copy,
        Some(format!(
            "/sdcard/Android/data/{}/files/saves-mistel/{TITLE}",
            adb::DEV_BUILD
        ))
    );
    let lines = fake.lines();
    let copy = lines
        .iter()
        .position(|l| l.contains("cp -r") && l.contains(adb::DEV_BUILD))
        .expect("the save is copied");
    let start = lines.iter().position(|l| l.contains("am start")).unwrap();
    assert!(copy < start);
}

#[test]
fn review_no_new_copy_while_a_game_runs() {
    let fake = Fake::device(vec![
        (vec!["pidof"], "4242\n"),
        (vec!["cp -r"], "@@copied\n"),
        (vec!["@@there"], ""),
        (vec!["echo @@ok"], "@@ok\n"),
        (vec!["am start"], "Starting: Intent { cmp=x }\n"),
    ]);
    let e = run_game(&fake, &target(), TITLE, true, &journal(), &no_wait).unwrap_err();
    assert!(e.contains("a game runs"), "{e}");
    assert!(!fake
        .lines()
        .iter()
        .any(|l| l.contains("rm -rf") || l.contains("exec-in") || l.contains("am start")));
}

#[test]
fn review_an_empty_dm_save_line_is_replaced_not_doubled() {
    // as Peanuts reads the file: the last DM_SAVE line wins, and an empty one names no folder
    assert_eq!(save::named_save(Some("DM_SAVE=\n")), None);
    assert_eq!(save::named_save(Some("DM_SAVE=/a\nDM_SAVE=\n")), None);
    assert_eq!(
        save::named_save(Some("DM_SAVE=\nDM_SAVE=/b\n")).as_deref(),
        Some("/b")
    );
    assert_eq!(
        save::with_copy(Some("A=1\n DM_SAVE= \nB=2\n"), "/c"),
        "A=1\nB=2\nDM_SAVE=/c\n"
    );
    // on the device: one DM_SAVE line written, and the write is checked for exactly one
    let fake = save_device("@@there\nA=1\nDM_SAVE=\n");
    run_game(&fake, &target(), TITLE, true, &journal(), &no_wait).unwrap();
    let written = fake
        .inputs()
        .into_iter()
        .find(|i| i.contains("DM_SAVE=/"))
        .expect("the env file is written");
    assert_eq!(written.matches("DM_SAVE=").count(), 1);
    assert!(fake
        .lines()
        .iter()
        .any(|l| l.contains("grep -c") && l.contains("DM_SAVE=")));
}

/// The whole flow against a real device: `MISTEL_PROBE_ADB`, `_SERIAL`, `_PKG`, `_FILE` (a cheat file for a game the
/// device has ready), `_OUT` (a folder for the report) and `_PLAY=1` to start and stop the game. Run by hand or by a
/// device job: `mistel_app-<hash> probe_a_real_device --ignored --nocapture`.
#[test]
#[ignore]
fn probe_a_real_device() {
    use std::fmt::Write as _;
    use std::sync::{Arc, Mutex};
    let env = |k: &str| {
        std::env::var(format!("MISTEL_PROBE_{k}"))
            .unwrap_or_else(|_| panic!("MISTEL_PROBE_{k} is not set"))
    };
    let program = adb::Program(PathBuf::from(env("ADB")));
    let out = PathBuf::from(env("OUT"));
    let probe_journal = save::Journal(out.join("journal"));
    let mut report = String::new();
    let say = |r: &mut String, s: String| {
        println!("{s}");
        let _ = writeln!(r, "{s}");
    };

    let d = discover(&program, &program.0, &Seen::default());
    let dev = d
        .devices
        .iter()
        .find(|x| x.serial == env("SERIAL"))
        .expect("the device is listed");
    say(
        &mut report,
        format!(
            "device: {:?} {:?} Android {:?}, skew {:?} s, peanuts {:?}",
            dev.reach, dev.model, dev.android, dev.clock_skew, dev.peanuts
        ),
    );
    let t = Target {
        serial: dev.serial.clone(),
        package: env("PKG"),
        clock_skew: dev.clock_skew,
    };
    say(
        &mut report,
        format!("hello: {:?}", hello(&program, &t, &probe_journal)),
    );
    let req = StateRequest {
        target: t.clone(),
        source: SourceRef {
            path: PathBuf::from(env("FILE")),
            in_pack: None,
        },
        game: None,
    };
    let loaded = load(&req.source).unwrap();
    let show = |r: &mut String, s: &TestState, label: &str| {
        let rows: Vec<String> = s
            .cheats
            .iter()
            .map(|c| format!("{}={:?}/{:?}/{:?}", c.id, c.fit, c.key, c.on))
            .collect();
        let copies: Vec<String> = s
            .push
            .builds
            .iter()
            .map(|b| format!("{}:{:?}", b.build, b.copy))
            .collect();
        let line = format!(
            "{label}: running {} ({:?}), build {:?}, {} of {} fit, there {} enabled {}, copies {copies:?}, others {:?}, rows {rows:?}, problem {:?}",
            s.game.running, s.game.title_id, s.build, s.fits, s.total, s.push.there, s.push.enabled,
            s.push.others.iter().map(|o| o.name.clone()).collect::<Vec<_>>(), s.problem
        );
        println!("{line}");
        let _ = writeln!(r, "{line}");
    };
    let before = state(&program, &req, &loaded).unwrap();
    show(&mut report, &before, "before");
    say(
        &mut report,
        format!("push: {:?}", push(&program, &req, &loaded, false)),
    );
    let after = state(&program, &req, &loaded).unwrap();
    show(&mut report, &after, "after push");
    let pushed = after.push.builds.iter().any(|b| b.copy == CopyState::Same);

    if std::env::var("MISTEL_PROBE_PLAY").as_deref() == Ok("1") {
        let lines: Arc<Mutex<Vec<log::Line>>> = Arc::default();
        let stream = log::Stream::default();
        let keep = lines.clone();
        stream
            .start(
                &program,
                &t.serial,
                1,
                move |l| keep.lock().unwrap().push(l),
                || {},
            )
            .unwrap();
        let title = before.file.game_id.clone();
        let started = run_game(&program, &t, &title, true, &probe_journal, &sleep);
        say(&mut report, format!("start: {started:?}"));
        let ok = started.as_ref().is_ok_and(|s| s.ok);
        let mut running = None;
        for _ in 0..if ok { 60 } else { 0 } {
            std::thread::sleep(Duration::from_secs(2));
            let s = state(&program, &req, &loaded).unwrap();
            let loaded_line = lines
                .lock()
                .unwrap()
                .iter()
                .any(|l| l.text.contains(": build "));
            if s.game.running && s.game.title_id.as_deref() == Some(title.as_str()) && loaded_line {
                running = Some(s);
                break;
            }
        }
        if ok {
            std::thread::sleep(Duration::from_secs(10));
        }
        let s = running.unwrap_or_else(|| state(&program, &req, &loaded).unwrap());
        show(&mut report, &s, if ok { "running" } else { "not started" });
        let key = s
            .cheats
            .iter()
            .find_map(|c| c.key.clone())
            .unwrap_or_else(|| "Mistel probe A".into());
        say(
            &mut report,
            format!(
                "cheat {key:?} on: {:?}",
                set_cheat(&program, &t, &title, &key, true)
            ),
        );
        say(&mut report, format!("stats: {:?}", ask_stats(&program, &t)));
        std::thread::sleep(Duration::from_secs(4));
        if ok {
            say(
                &mut report,
                format!(
                    "stop: {:?}",
                    run_game(&program, &t, &title, false, &probe_journal, &sleep)
                ),
            );
            for _ in 0..20 {
                std::thread::sleep(Duration::from_secs(2));
                if !state(&program, &req, &loaded).unwrap().game.running {
                    break;
                }
            }
        }
        stream.stop();
        let end = state(&program, &req, &loaded).unwrap();
        show(&mut report, &end, "end");
        for l in lines.lock().unwrap().iter() {
            say(
                &mut report,
                format!(
                    "log {} {:?} show={} fps={:?} cheat={:?} off={} | {}",
                    l.time, l.kind, l.show, l.fps, l.cheat, l.off, l.text
                ),
            );
        }
    }
    std::fs::write(out.join("probe.txt"), &report).unwrap();
    assert!(pushed, "the pushed file did not read back the same");
}

/// The review's fixes against a real device, without starting a game: `MISTEL_PROBE_ADB`, `_SERIAL`, `_PKG`, `_OUT`,
/// `_FILE` and `_FILE_B` (two versions of one cheat file that write differently, for a game whose save the build has)
/// and `_STEPS` (any of `push,newer,release,env`, in that order). Run by a device job:
/// `mistel_app-<hash> probe_the_review_paths --ignored --nocapture`.
#[test]
#[ignore]
fn probe_the_review_paths() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let env = |k: &str| {
        std::env::var(format!("MISTEL_PROBE_{k}"))
            .unwrap_or_else(|_| panic!("MISTEL_PROBE_{k} is not set"))
    };
    let program = adb::Program(PathBuf::from(env("ADB")));
    let out = PathBuf::from(env("OUT"));
    let (serial, pkg, steps) = (env("SERIAL"), env("PKG"), env("STEPS"));
    let step = |s: &str| steps.split(',').any(|x| x == s);
    let journal = save::Journal(out.join("journal"));
    let mut lines: Vec<String> = Vec::new();
    let mut bad = 0;
    macro_rules! say {
        ($($t:tt)*) => {{
            let s = format!($($t)*);
            println!("{s}");
            lines.push(s);
        }};
    }
    macro_rules! check {
        ($ok:expr, $($t:tt)*) => {{
            let ok: bool = $ok;
            say!("{} {}", if ok { "ok  " } else { "FAIL" }, format!($($t)*));
            if !ok {
                bad += 1;
            }
        }};
    }
    // reads as the app on the device, bytes as they are
    let sh = |cmd: &str| -> Vec<u8> {
        let c = format!("run-as {pkg} sh -c '{cmd}'");
        adb::Adb::run(&program, &["-s", &serial, "exec-out", &c], None, adb::SHORT)
            .map(|o| o.stdout)
            .unwrap_or_default()
    };
    let copies = |s: &TestState| -> Vec<String> {
        s.push
            .builds
            .iter()
            .map(|b| format!("{}:{:?}", b.build, b.copy))
            .collect()
    };

    let d = discover(&program, &program.0, &Seen::default());
    let dev = d
        .devices
        .iter()
        .find(|x| x.serial == serial)
        .expect("the device is listed");
    say!(
        "device: {:?} Android {:?}, skew {:?} s",
        dev.model,
        dev.android,
        dev.clock_skew
    );
    let t = Target {
        serial: serial.clone(),
        package: pkg.clone(),
        clock_skew: dev.clock_skew,
    };
    let dir = out.join("review");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(PathBuf::from(env("FILE")).file_name().unwrap());
    if !path.exists() {
        std::fs::copy(env("FILE"), &path).unwrap();
    }
    let req = StateRequest {
        target: t.clone(),
        source: SourceRef {
            path: path.clone(),
            in_pack: None,
        },
        game: None,
    };
    let first = state(&program, &req, &load(&req.source).unwrap()).unwrap();
    let title = first.file.game_id.clone();
    let folder = format!(
        "files/cheats/{}/sources/{}",
        title.to_uppercase(),
        first.push.source_id
    );
    let builds: Vec<String> = first.push.builds.iter().map(|b| b.build.clone()).collect();
    let texts = |ext: &str| -> Vec<Vec<u8>> {
        builds
            .iter()
            .map(|b| sh(&format!("cat {folder}/{b}.{ext}")))
            .collect()
    };

    if step("push") {
        let a = load(&req.source).unwrap();
        let r = push(&program, &req, &a, false);
        check!(r.as_ref().is_ok_and(|n| *n > 0), "push: {r:?}");
        let s = state(&program, &req, &a).unwrap();
        check!(
            s.push.there
                && !builds.is_empty()
                && s.push.builds.iter().all(|b| b.copy == CopyState::Same),
            "the .txt files read back the same: there {}, {:?}",
            s.push.there,
            copies(&s)
        );
        let tsv = String::from_utf8_lossy(&sh(&format!("cat {folder}/source.tsv"))).into_owned();
        check!(
            tsv.lines().any(|l| l.starts_with("name\t"))
                && tsv.lines().any(|l| l.starts_with("enabled\t")),
            "source.tsv reads back: {tsv:?}"
        );
    }

    if step("newer") {
        let on_device = texts("txt");
        // the same file, changed, but older than the device's copy: as if pushed from another computer since
        std::fs::write(&path, std::fs::read(env("FILE_B")).unwrap()).unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let b = load(&req.source).unwrap();
        let s = state(&program, &req, &b).unwrap();
        check!(
            s.push.builds.iter().any(|x| x.copy == CopyState::Newer),
            "the device's copy shows as newer: {:?}",
            copies(&s)
        );
        let r = push(&program, &req, &b, false);
        check!(
            matches!(&r, Err(e) if e.starts_with("newer:")),
            "push without asking: {r:?}"
        );
        check!(texts("txt") == on_device, "the newer copy stays as it was");
        let r = push(&program, &req, &b, true);
        check!(r.is_ok(), "push when asked: {r:?}");
        let s = state(&program, &req, &b).unwrap();
        check!(
            s.push.builds.iter().all(|x| x.copy == CopyState::Same),
            "the file replaced it: {:?}",
            copies(&s)
        );
        check!(
            texts("txt.bak") == on_device,
            "the replaced copy is kept as .bak"
        );
        say!(
            "folder:\n{}",
            String::from_utf8_lossy(&sh(&format!("ls -l {folder}")))
        );
    }

    if step("release") {
        /// Counts what would go to adb and sends none of it: the release build gets nothing, also if this fails.
        struct Nothing(AtomicUsize);
        impl adb::Adb for Nothing {
            fn run(&self, _: &[&str], _: Option<&[u8]>, _: Duration) -> Result<adb::Out, String> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Err("not sent".into())
            }
        }
        let guard = Nothing(AtomicUsize::new(0));
        let mut rt = t.clone();
        rt.package = adb::RELEASE_BUILD.into();
        let mut rreq = req.clone();
        rreq.target = rt.clone();
        let a = load(&req.source).unwrap();
        let no_wait = |_: Duration| {};
        let refused = [
            ("state", state(&guard, &rreq, &a).err()),
            ("push", push(&guard, &rreq, &a, true).err()),
            ("hello", hello(&guard, &rt, &journal).err()),
            (
                "start",
                run_game(&guard, &rt, &title, true, &journal, &no_wait).err(),
            ),
            (
                "stop",
                run_game(&guard, &rt, &title, false, &journal, &no_wait).err(),
            ),
            ("cheat", set_cheat(&guard, &rt, &title, "probe", true).err()),
            ("stats", ask_stats(&guard, &rt).err()),
            (
                "save copy",
                save::prepare(&guard, &rt, &title, &journal).err(),
            ),
        ];
        for (what, e) in &refused {
            check!(
                e.as_deref().is_some_and(|e| e.contains("release build")),
                "release build, {what}: {e:?}"
            );
        }
        let calls = guard.0.load(Ordering::SeqCst);
        check!(calls == 0, "adb calls for the release build: {calls}");
    }

    if step("env") {
        let env_file = save::env_path(&pkg, &title);
        let read = || {
            sh(&format!(
                "[ -f {env_file} ] && cat {env_file} || echo @@none"
            ))
        };
        let before = read();
        say!("env file before: {:?}", String::from_utf8_lossy(&before));
        let p = save::prepare(&program, &t, &title, &journal);
        let during = String::from_utf8_lossy(&read()).into_owned();
        check!(
            p.as_ref().is_ok_and(|p| p.made) && during.contains("DM_SAVE="),
            "save copy: {:?}, env file during: {during:?}",
            p.as_ref().map(|p| &p.copy)
        );
        if let Ok(p) = &p {
            let r = save::put_back(&program, &t, &title, p.env_before.as_deref(), &journal);
            check!(r.is_ok(), "put back: {r:?}");
        }
        let after = read();
        check!(
            after == before,
            "env file byte-identical: {:?}",
            String::from_utf8_lossy(&after)
        );
        check!(
            journal.kept(&t, &title).is_none(),
            "nothing left in the journal"
        );
    }

    let tmp = adb::Adb::run(
        &program,
        &["-s", &serial, "shell", "ls /data/local/tmp"],
        None,
        adb::SHORT,
    )
    .map(|o| o.text())
    .unwrap_or_default();
    let left: Vec<&str> = tmp.lines().filter(|l| l.contains("mistel-")).collect();
    check!(left.is_empty(), "temporary files left: {left:?}");
    std::fs::write(
        out.join(format!("review-{}.txt", steps.replace(',', "-"))),
        lines.join("\n") + "\n",
    )
    .unwrap();
    assert_eq!(bad, 0, "{bad} checks failed");
}

// ---- Review findings (2026-12-06): each test failed on the code before its fix ----

/// The device has Mistel's copy of 1.0.2, written after the file was last changed, with another text.
fn newer_on_device() -> Fake {
    let listing = format!(
        "@@now 1765000200\n./sources/mistel-lumen-drift-be365f/{B102}.txt|20|1765500000\n@@file sources/mistel-lumen-drift-be365f/{B102}.txt\n[Other]\n04000000 0 1\n@@end\n"
    );
    Fake::device(vec![(vec!["status.json"], ""), (vec!["run-as"], &listing)])
}

#[test]
fn review_the_release_build_gets_nothing() {
    assert!(peanuts::check_package("dev.nxnative.android.peanuts").is_err());
    assert!(peanuts::check_package("dev.nxnative.android.manual.peanuts").is_err());
    assert!(peanuts::check_package(PKG).is_ok());
    assert!(peanuts::check_package("dev.nxnative.android.peanutsdev").is_ok());
    let fake = Fake::device(vec![
        (vec!["status.json"], ""),
        (vec!["run-as"], "@@none\n"),
    ]);
    let mut r = request();
    r.target.package = "dev.nxnative.android.peanuts".into();
    assert!(state(&fake, &r, &loaded()).is_err());
    assert!(fake.lines().is_empty());
}

#[test]
fn review_command_tokens_are_unique() {
    let a: Vec<String> = (0..50).map(|_| token()).collect();
    let mut b = a.clone();
    b.dedup();
    assert_eq!(a.len(), b.len());
}

#[test]
fn review_two_files_of_the_same_name_are_two_sources() {
    let a = load_bytes("one/lumen-drift.mncf", FILE.as_bytes(), false, None).unwrap();
    let b = load_bytes("two/lumen-drift.mncf", FILE.as_bytes(), false, None).unwrap();
    let dir = |l: &Loaded| {
        let fake = Fake::device(vec![(vec!["run-as"], "@@now 1\n")]);
        let _ = push(&fake, &request(), l, false);
        let line = fake
            .lines()
            .iter()
            .find(|x| x.contains("@@written"))
            .cloned()
            .unwrap_or_default();
        // the source's folder: sources/<id>/
        line.split("sources/")
            .nth(1)
            .and_then(|r| r.split(['/', ' ']).next())
            .unwrap_or_default()
            .to_string()
    };
    let (da, db) = (dir(&a), dir(&b));
    assert!(!da.is_empty() && !db.is_empty());
    assert_ne!(da, db);
}

#[test]
fn review_push_does_not_replace_a_newer_copy_unasked() {
    let fake = newer_on_device();
    let r = push(&fake, &request(), &loaded(), false);
    assert!(r.unwrap_err().starts_with("newer:"));
    assert!(!fake.lines().iter().any(|l| l.contains("exec-in")));
}

#[test]
fn review_a_failed_send_says_why_and_leaves_no_temporary_file() {
    let fake = Fake::new(vec![(vec!["run-as"], "@@now 1\n"), (vec!["rm -f "], "")])
        .failing(vec!["exec-in"], "error: closed\n");
    let e = push(&fake, &request(), &loaded(), false).unwrap_err();
    assert!(e.contains("error: closed"), "{e}");
    assert!(fake
        .lines()
        .iter()
        .any(|l| l.contains("rm -f /data/local/tmp/mistel-")));
    // adb itself fails: the temporary file is removed all the same
    let broken = Fake::new(vec![(vec!["run-as"], "@@now 1\n"), (vec!["rm -f "], "")]);
    assert!(push(&broken, &request(), &loaded(), false).is_err());
    assert!(broken
        .lines()
        .iter()
        .any(|l| l.contains("rm -f /data/local/tmp/mistel-")));
}

#[test]
fn review_push_reads_back_its_source_tsv() {
    // the build files arrive whole, source.tsv does not
    let l = loaded();
    let made = make(&[&l.files[0]]).unwrap();
    let mut back = String::from("@@now 1765000200\n");
    for m in &made {
        back.push_str(&format!(
            "./sources/mistel-lumen-drift-be365f/{}.txt|1|1765000200\n",
            m.build
        ));
    }
    for m in &made {
        back.push_str(&format!(
            "@@file sources/mistel-lumen-drift-be365f/{}.txt\n{}\n@@end\n",
            m.build, m.text
        ));
    }
    let fake = Fake::device(vec![
        (vec!["run-as", "mistel-lumen-drift-be365f/"], &back),
        (vec!["run-as"], "@@now 1\n"),
    ]);
    assert!(push(&fake, &request(), &l, false)
        .unwrap_err()
        .contains("source.tsv"));
}

#[test]
fn review_adb_that_does_not_read_its_input_still_times_out() {
    // a child that never reads stdin: writing 4 MB would block until it exits
    #[cfg(windows)]
    let (prog, args) = ("cmd", vec!["/c", "ping -n 30 127.0.0.1 >NUL"]);
    #[cfg(not(windows))]
    let (prog, args) = ("sleep", vec!["30"]);
    let started = std::time::Instant::now();
    let r = adb::Program(PathBuf::from(prog)).run(
        &args,
        Some(&vec![0u8; 4 << 20]),
        Duration::from_secs(2),
    );
    assert!(r.is_err());
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "{:?}",
        started.elapsed()
    );
}

const PENDING: &str = r#"{"written":1,"game":{"running":false},"last_result":{"id":"{id}","cmd":"play","ok":null,"pending":true}}"#;
const RUNNING: &str = r#"{"written":1,"game":{"running":true,"title_id":"0100000000ABC000"},"last_result":{"id":"{id}","ok":true,"pending":false}}"#;

/// A device for a start on a copy: the copy, no env file before, the env file written and checked.
fn copy_device(extra: Vec<(Vec<&'static str>, &'static str)>) -> Fake {
    let mut rules = vec![
        (vec!["cp -r"], "@@copied\n"),
        (vec!["@@there"], ""),
        (vec!["grep -qx"], "@@ok\n"),
        (vec!["am start"], "Starting: Intent { cmp=x }\n"),
    ];
    rules.extend(extra);
    rules.push((vec!["[ ! -e"], "@@ok\n"));
    Fake::device(rules)
}

#[test]
fn review_a_start_that_times_out_keeps_the_copy_named_until_the_game_runs() {
    // Peanuts takes the start but answers late: 150 reads pending (the command gives up after 121), then the game runs
    let mut answers: Vec<String> = std::iter::repeat_n(PENDING.to_string(), 150).collect();
    answers.push(RUNNING.to_string());
    let fake = copy_device(vec![]).seq(vec!["status.json"], answers);
    let j = journal();
    let r = run_game(&fake, &target(), TITLE, true, &j, &no_wait);
    assert!(r.unwrap_err().contains("did not answer"));
    let lines = fake.lines();
    let reads: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.contains("status.json"))
        .map(|(i, _)| i)
        .collect();
    let gone = lines
        .iter()
        .position(|l| l.contains(&format!("rm -f {EXT}/env-{TITLE}.txt")))
        .expect("put back");
    // the env file goes only after the read that saw the game run
    assert!(
        reads.len() > 150 && gone > reads[150],
        "{} reads, put back at {gone}",
        reads.len()
    );
    assert!(j.kept(&target(), TITLE).is_none());
}

#[test]
fn review_a_game_that_never_shows_keeps_the_copy_named_for_the_grace() {
    let fake = copy_device(vec![]).seq(vec!["status.json"], vec![PENDING.to_string()]);
    let r = run_game(&fake, &target(), TITLE, true, &journal(), &no_wait);
    assert!(r.is_err());
    let reads = fake
        .lines()
        .iter()
        .filter(|l| l.contains("status.json"))
        .count();
    // the command's own wait, then the whole grace
    assert!(reads > GRACE_POLLS + 100, "{reads}");
}

#[test]
fn review_a_failed_put_back_is_said_kept_and_put_back_later() {
    let fake = Fake::device(vec![
        (vec!["cp -r"], "@@copied\n"),
        (vec!["@@there"], ""),
        (vec!["grep -qx"], "@@ok\n"),
        (vec!["am start"], "Starting\n"),
        (vec!["status.json"], RUNNING),
        (vec!["[ ! -e"], ""),
    ]);
    let j = journal();
    let s = run_game(&fake, &target(), TITLE, true, &j, &no_wait).unwrap();
    assert!(s.ok);
    assert!(
        s.env_left
            .as_deref()
            .is_some_and(|e| e.contains("next start")),
        "{:?}",
        s.env_left
    );
    // the env file as it was is kept on this computer ...
    assert_eq!(j.kept(&target(), TITLE), Some(None));
    // ... and put back at the next chance
    let later = Fake::device(vec![(vec!["[ ! -e"], "@@ok\n")]);
    assert_eq!(save::recover(&later, &target(), TITLE, &j), Ok(true));
    assert!(j.kept(&target(), TITLE).is_none());
    // a start that fails after a failed put back says both
    let both = Fake::device(vec![
        (vec!["cp -r"], "@@copied\n"),
        (vec!["@@there"], ""),
        (vec!["grep -qx"], "@@ok\n"),
        (vec!["[ ! -e"], ""),
    ])
    .failing(vec!["am start"], "error: device offline\n");
    let e = run_game(&both, &target(), TITLE, true, &journal(), &no_wait).unwrap_err();
    assert!(
        e.contains("device offline") && e.contains("could not be put back"),
        "{e}"
    );
}

#[test]
fn review_an_env_file_that_names_a_save_stays_as_it_is() {
    let fake = Fake::device(vec![
        (
            vec!["@@there"],
            "@@there\nDM_VK_PACE_LOG=2000\nDM_SAVE=/sdcard/elsewhere/0100000000ABC000\n",
        ),
        (vec!["am start"], "Starting\n"),
        (vec!["status.json"], RUNNING),
    ]);
    let s = run_game(&fake, &target(), TITLE, true, &journal(), &no_wait).unwrap();
    assert_eq!(
        s.save_copy.as_deref(),
        Some("/sdcard/elsewhere/0100000000ABC000")
    );
    let lines = fake.lines();
    assert!(!lines
        .iter()
        .any(|l| l.contains("cp -r") || l.contains("exec-in") || l.contains("rm -f ")));
}

#[test]
fn review_the_release_build_gets_no_command() {
    let fake = Fake::device(vec![(vec!["am start"], "Starting\n")]);
    let mut t = target();
    t.package = "dev.nxnative.android.peanuts".into();
    assert!(run_game(&fake, &t, TITLE, true, &journal(), &no_wait).is_err());
    assert!(run_game(&fake, &t, TITLE, false, &journal(), &no_wait).is_err());
    assert!(set_cheat(&fake, &t, TITLE, "Coins", true).is_err());
    assert!(ask_stats(&fake, &t).is_err());
    assert!(hello(&fake, &t, &journal()).is_err());
    let mut r = request();
    r.target = t;
    assert!(push(&fake, &r, &loaded(), true).is_err());
    assert!(fake.lines().is_empty(), "{:?}", fake.lines());
}

#[test]
fn review_push_replaces_a_newer_copy_when_asked_and_keeps_it() {
    let fake = newer_on_device();
    let _ = push(&fake, &request(), &loaded(), true);
    let write = fake
        .lines()
        .into_iter()
        .find(|l| l.contains("@@written") && l.contains(B102))
        .expect("written");
    assert!(write.contains(&format!("cp files/cheats/{TITLE}/sources/mistel-lumen-drift-be365f/{B102}.txt files/cheats/{TITLE}/sources/mistel-lumen-drift-be365f/{B102}.txt.bak")), "{write}");
}

#[test]
fn review_an_odd_byte_does_not_end_the_log() {
    use std::cell::RefCell;
    let mut bytes = b"12-06 14:02:11.123 I/nxnative( 4242): [dm] cheat \"Caf".to_vec();
    bytes.extend([0xFF, 0xFE]);
    bytes.extend(b"\": write 4 bytes\n12-06 14:02:12.000 W/nxnative( 4242): [dm] [RED] cheat \"Moon\": turning it off\n");
    let got = RefCell::new(Vec::new());
    let ended = RefCell::new(false);
    log::pump(
        std::io::Cursor::new(bytes),
        |l| got.borrow_mut().push(l),
        || *ended.borrow_mut() = true,
    );
    let got = got.into_inner();
    assert_eq!(got.len(), 2);
    assert!(got[0].text.contains("Caf\u{FFFD}"));
    assert_eq!(got[1].cheat.as_deref(), Some("Moon"));
    assert!(ended.into_inner());
}

#[test]
fn discovery_populates_version_managed_and_retries_daemon() {
    let fake = Fake::new(vec![
        (
            vec!["version"],
            "Android Debug Bridge version 1.0.41\nVersion 35.0.2-12147458\n",
        ),
        (vec!["start-server"], "* daemon started successfully\n"),
        (vec!["mdns"], "List of discovered mdns services\n"),
    ])
    .seq_outs(
        vec!["devices", "-l"],
        vec![
            adb::Out {
                ok: false,
                stdout: Vec::new(),
                stderr: "adb: cannot connect to daemon at tcp:5037\n".into(),
            },
            adb::Out {
                ok: true,
                stdout: b"List of devices attached\n".to_vec(),
                stderr: String::new(),
            },
        ],
    );
    let d = discover_with(
        &fake,
        Path::new("/data/platform-tools/adb"),
        true,
        &Seen::default(),
    );
    assert!(d.adb.error.is_none());
    assert!(d.adb.managed);
    assert_eq!(d.adb.version.as_deref(), Some("35.0.2"));
    assert!(fake.lines().iter().any(|l| l == "start-server"));
    assert_eq!(
        fake.lines().iter().filter(|l| *l == "devices -l").count(),
        2
    );
}

#[test]
fn pair_accepts_separators_and_auto_connects_via_mdns() {
    let fake = Fake::new(vec![
        (
            vec!["pair"],
            "Successfully paired to thor.test:41231 [guid=adb-X]\n",
        ),
        (
            vec!["mdns", "services"],
            "List of discovered mdns services\nadb-THOR-1\t_adb-tls-pairing._tcp\tthor.test:41231\nadb-THOR-1\t_adb-tls-connect._tcp\tthor.test:37155\n",
        ),
        (vec!["connect"], "connected to thor.test:37155\n"),
    ]);
    let res = pair_with_wait(&fake, "thor.test:41231", "123 456", &no_wait).unwrap();
    assert!(res.paired && res.connected);
    assert_eq!(res.address.as_deref(), Some("thor.test:37155"));
    assert!(fake
        .lines()
        .iter()
        .any(|l| l == "pair thor.test:41231 123456"));

    let hyphen = Fake::new(vec![
        (
            vec!["pair"],
            "Successfully paired to thor.test:41231 [guid=adb-X]\n",
        ),
        (
            vec!["mdns", "services"],
            "List of discovered mdns services\n",
        ),
    ]);
    let res2 = pair_with_wait(&hyphen, "thor.test:41231", "654-321", &no_wait).unwrap();
    assert!(res2.paired && !res2.connected);
    assert!(res2.address.is_none());
    assert!(hyphen
        .lines()
        .iter()
        .any(|l| l == "pair thor.test:41231 654321"));
}

#[test]
fn server_management_and_wifi_handoff() {
    let fake = Fake::new(vec![
        (vec!["kill-server"], ""),
        (vec!["start-server"], "* daemon started successfully\n"),
        (vec!["reconnect", "offline"], ""),
        (vec!["disconnect"], "disconnected thor.test:37155\n"),
        (vec!["devices", "-l"], "List of devices attached\n"),
        (vec!["mdns"], "List of discovered mdns services\n"),
        (
            vec!["ip -4 addr show wlan0"],
            "24: wlan0: <UP> mtu 1500\n    inet 198.51.100.42/24 brd 198.51.100.255 scope global wlan0\n",
        ),
        (vec!["tcpip"], "restarting in TCP mode port: 5555\n"),
        (vec!["connect"], "connected to 198.51.100.42\n"),
    ]);
    let seen = Seen::default();
    seen.0
        .lock()
        .unwrap()
        .insert("OLD".into(), (Instant::now(), adb::About::default(), 0));
    let d1 = restart_server(&fake, Path::new("/sdk/adb"), false, &seen).unwrap();
    assert!(d1.adb.error.is_none());
    assert!(seen.0.lock().unwrap().is_empty());

    let _ = reconnect_offline(&fake, Path::new("/sdk/adb"), false, &seen).unwrap();
    let _ = disconnect(
        &fake,
        Path::new("/sdk/adb"),
        false,
        &seen,
        "thor.test:37155",
    )
    .unwrap();
    assert!(fake.lines().iter().any(|l| l == "reconnect offline"));
    assert!(fake
        .lines()
        .iter()
        .any(|l| l == "disconnect thor.test:37155"));

    let wifi = enable_wifi_with_wait(&fake, "THOR0000TEST01", &no_wait).unwrap();
    let expected = format!("198.51.100.42:{}", adb::TCPIP_PORT);
    assert_eq!(wifi, expected);
    assert!(fake
        .lines()
        .iter()
        .any(|l| l == &format!("-s THOR0000TEST01 tcpip {}", adb::TCPIP_PORT)));
}
