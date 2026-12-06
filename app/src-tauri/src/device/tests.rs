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
./sources/mistel-lumen-drift/source.tsv|60|{ours_mtime}\n\
./sources/mistel-lumen-drift/{B102}.txt|{}|{ours_mtime}\n\
@@file {B102}.enabled\nCoins never run out\n\n@@end\n\
@@file sources/Community/source.tsv\nname\tCommunity\nadded\t1764000000000\nenabled\t1\n\n@@end\n\
@@file sources/mistel-lumen-drift/source.tsv\nname\tlumen-drift.mncf\nfrom\tfile\nadded\t1765000000000\nenabled\t1\n\n@@end\n\
@@file {B102}.txt\n{merged}\n@@end\n\
@@file sources/mistel-lumen-drift/{B102}.txt\n{ours}\n@@end\n",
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
    assert!(last.contains(&format!("sources/mistel-lumen-drift/A1B2C3D4E5F60718.txt sources/mistel-lumen-drift/{B102}.txt {B102}.txt")));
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
        "@@now 1765000200\n./sources/mistel-lumen-drift/{B102}.txt|1|1764000000\n@@file sources/mistel-lumen-drift/{B102}.txt\n{}\n@@end\n",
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
fn a_release_build_shows_why() {
    let fake = Fake::new(vec![
        (vec!["status.json"], ""),
        (
            vec!["run-as"],
            "run-as: package not debuggable: dev.nxnative.android.peanuts\n",
        ),
    ]);
    let mut r = request();
    r.target.package = "dev.nxnative.android.peanuts".into();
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
            "./sources/mistel-lumen-drift/{}.txt|1|1765000200\n",
            m.build
        ));
    }
    for m in &made {
        back.push_str(&format!(
            "@@file sources/mistel-lumen-drift/{}.txt\n{}\n@@end\n",
            m.build, m.text
        ));
    }
    let fake = Fake::new(vec![
        (vec!["shell -T"], "@@written\n"),
        (vec!["run-as", "mistel-lumen-drift/"], &back),
        (vec!["run-as"], "@@now 1\n"),
    ]);
    assert_eq!(push(&fake, &request(), &l).unwrap(), 2);
    let lines = fake.lines();
    assert_eq!(lines.iter().filter(|x| x.contains("shell -T")).count(), 3);
    assert!(lines[1].contains("sources/mistel-lumen-drift/A1B2C3D4E5F60718.txt.mistel"));
    let st = fake.input(3);
    assert!(
        st.starts_with("name\tlumen-drift.mncf\nfrom\tfile\nadded\t")
            && st.ends_with("enabled\t1\n"),
        "{st}"
    );

    // a file that did not arrive whole is an error
    let short = Fake::new(vec![
        (vec!["shell -T"], "@@written\n"),
        (vec!["run-as"], "@@now 1\n"),
    ]);
    assert!(push(&short, &request(), &l)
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
        (vec!["mdns"], "List of discovered mdns services\nadb-PHONE3-Xy\t_adb-tls-connect._tcp\t192.0.2.30:40001\n"),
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
        (vec!["connect"], "connected to 192.0.2.20:5555\n"),
        (
            vec!["pair"],
            "Successfully paired to 192.0.2.20:41231 [guid=adb-X]\n",
        ),
    ]);
    assert!(connect(&fake, "192.0.2.20:5555").is_ok());
    assert!(pair(&fake, "192.0.2.20:41231", "123456").is_ok());
    assert!(pair(&fake, "192.0.2.20:41231", "12a").is_err());
    assert!(connect(&fake, "192.0.2.20; reboot").is_err());
    let refused = Fake::new(vec![(
        vec!["connect"],
        "failed to connect to '192.0.2.21:5555': Connection refused\n",
    )]);
    assert!(connect(&refused, "192.0.2.21:5555")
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
    Fake::new(vec![
        (vec!["cp -r"], "@@copied\n"),
        (vec!["@@there"], env),
        (vec!["shell -T"], ""),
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
    let s = run_game(&fake, &target(), TITLE, true).unwrap();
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
    assert!(at("cp -r") < at("shell -T") && at("shell -T") < at("am start"));
    assert!(lines[at("cp -r")].contains(&format!("cp -r {EXT}/saves/{TITLE}/. {copy}/")));
    let env = lines.iter().position(|l| l.contains("shell -T")).unwrap();
    assert_eq!(fake.input(env), format!("DM_SAVE={copy}\n"));
    let last = lines.iter().rposition(|l| l.contains("shell -T")).unwrap();
    assert!(last > at("am start") && lines[last].contains(&format!("rm -f {EXT}/env-{TITLE}.txt")));
}

#[test]
fn an_env_file_keeps_its_other_lines_and_comes_back() {
    let fake = save_device("@@there\nDM_VK_PACE_LOG=2000\nDM_SAVE=/elsewhere\n");
    let p = save::prepare(&fake, &target(), TITLE).unwrap();
    assert_eq!(
        p.env_before.as_deref(),
        Some("DM_VK_PACE_LOG=2000\nDM_SAVE=/elsewhere\n")
    );
    let env = fake
        .lines()
        .iter()
        .position(|l| l.contains("shell -T"))
        .unwrap();
    assert_eq!(
        fake.input(env),
        format!("DM_VK_PACE_LOG=2000\nDM_SAVE={EXT}/saves-mistel/{TITLE}\n")
    );
    save::put_back(&fake, &target(), TITLE, p.env_before.as_deref()).unwrap();
    let last = fake
        .lines()
        .iter()
        .rposition(|l| l.contains("shell -T"))
        .unwrap();
    assert_eq!(
        fake.input(last),
        "DM_VK_PACE_LOG=2000\nDM_SAVE=/elsewhere\n"
    );
}

#[test]
fn no_start_without_the_copy() {
    // the copy fails: nothing is written and nothing starts
    let fake = Fake::new(vec![(vec!["cp -r"], "cp: No space left on device\n")]);
    assert!(run_game(&fake, &target(), TITLE, true)
        .unwrap_err()
        .contains("could not be copied"));
    assert!(!fake
        .lines()
        .iter()
        .any(|l| l.contains("am start") || l.contains("shell -T")));
    // the env file does not take: nothing starts either
    let fake = Fake::new(vec![
        (vec!["cp -r"], "@@copied\n"),
        (vec!["@@there"], ""),
        (vec!["shell -T"], ""),
        (vec!["echo @@ok"], ""),
    ]);
    assert!(run_game(&fake, &target(), TITLE, true)
        .unwrap_err()
        .contains("own save"));
    assert!(!fake.lines().iter().any(|l| l.contains("am start")));
    // an env file that cannot be read is not overwritten
    let fake = Fake::new(vec![
        (vec!["cp -r"], "@@copied\n"),
        (vec!["@@there"], "@@there\n@@unreadable\n"),
    ]);
    assert!(save::prepare(&fake, &target(), TITLE).is_err());
    assert!(!fake.lines().iter().any(|l| l.contains("shell -T")));
    // another build than the test build starts on its own save, as Peanuts does
    let mut dev = target();
    dev.package = "dev.nxnative.android.peanutsdev".into();
    let fake = save_device("");
    assert_eq!(run_game(&fake, &dev, TITLE, true).unwrap().save_copy, None);
    assert!(!fake.lines().iter().any(|l| l.contains("cp -r")));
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
    say(&mut report, format!("hello: {:?}", hello(&program, &t)));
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
        format!("push: {:?}", push(&program, &req, &loaded)),
    );
    let after = state(&program, &req, &loaded).unwrap();
    show(&mut report, &after, "after push");
    let pushed = after.push.builds.iter().any(|b| b.copy == CopyState::Same);

    if std::env::var("MISTEL_PROBE_PLAY").as_deref() == Ok("1") {
        let lines: Arc<Mutex<Vec<log::Line>>> = Arc::default();
        let stream = log::Stream::default();
        let keep = lines.clone();
        stream
            .start(&program, &t.serial, 1, move |l| {
                keep.lock().unwrap().push(l)
            })
            .unwrap();
        let title = before.file.game_id.clone();
        let started = run_game(&program, &t, &title, true);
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
                format!("stop: {:?}", run_game(&program, &t, &title, false)),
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
