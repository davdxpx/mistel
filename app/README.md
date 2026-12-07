# App

Mistel as a desktop app for Windows and Linux: one window for players and cheat authors, with the library, the editor, import and convert, port, release and sign, tests on a device, packs and Muninn. Under the GNU General Public License v3.0 ([LICENSE](../LICENSE)).

Built with [Tauri 2](https://tauri.app): a Rust backend and the system's web view (WebView2 on Windows, WebKitGTK on Linux), with the interface in Svelte 5 and TypeScript.

| What | Status |
|---|---|
| The window: own title bar with the Ctrl K search and the window buttons, the sidebar with every place, the status bar | Done |
| Tabs for every open thing: cheat files, packs, port runs; reorder, close, reopen, restored on the next start | Done |
| The components of the design system, with motion, and the command palette | Done |
| The editor: every open `.mncf` file in its own tab, the cheat tree, Form and Source views of the same file kept in step, run modes, buttons, tags, values (only the numbers an `fmov` can hold), places per build, and a live check with the listing of the game's code where a dump is there | Done |
| Test on a device: devices over adb (USB and network), the open file or a pack pushed to Peanuts Native, start and stop of the game, each cheat's state, the live log | Done |
| Library: the games in the folders you choose, the fit of each cheat per game version, where the cheats run; scan with progress, only changed files read again | Done |
| Packs: what each pack holds and whether it checks out, copying its cheats to the places they run | Done |
| Import and convert: drop or pick cheat files, folders, ZIPs and packs; a queue that converts one after another to `.mncf`, checked against the game's code from the dump folders, and shows for every cheat what it became and why; back to Atmosphère with the same code | Done |
| Release and sign: a new version of a cheat file or a pack, with what changed since the version players have, the checks a runtime makes, signed with your keys from the keychain, written whole and read back; new packs; packs that hold the file updated with it | Done |
| Settings: signing keys in the OS keychain (new, import, hand-over, backup and restore, revoke), the authors you trust, folders, devices, places the cheats run, updates, the look | Done |
| Port, Muninn | Empty frames; each screen comes with its own area |
| Installers for Windows and Linux; `.mncf` and `.mncp` files open in Mistel by double click, always in the one open window; a release workflow; in-app updates, signed offline by the maintainer ([RELEASING.md](RELEASING.md)) | Done |

## Install

Every app release on the [releases page](https://github.com/davdxpx/mistel/releases) has these files:

| System | File | How |
|---|---|---|
| Windows 10 and 11 | `Mistel_<version>_x64-setup.exe` | Double click. Installs for your user only, without administrator rights |
| Windows, for every user of the computer | `Mistel_<version>_x64_en-US.msi` | Double click; needs an administrator |
| Ubuntu 22.04 and later, Debian 12 and later | `Mistel_<version>_amd64.deb` | `sudo apt install ./Mistel_<version>_amd64.deb` |
| Fedora, openSUSE | `Mistel-<version>-1.x86_64.rpm` | `sudo dnf install ./Mistel-<version>-1.x86_64.rpm` |
| Any other Linux | `Mistel_<version>_amd64.AppImage` | `chmod +x` it and start it; nothing is installed, so `.mncf` files do not open in it by double click |

`SHA256SUMS` has the checksum of every file: `sha256sum -c SHA256SUMS --ignore-missing` in the download folder. On Linux, Mistel needs WebKitGTK 4.1, which the `.deb` and `.rpm` packages pull in.

The Windows installers are not code-signed yet, so Windows SmartScreen may show "Windows protected your PC" for a new version: "More info", then "Run anyway".

After the install, a double click on a `.mncf` cheat file starts Mistel and opens the file in the editor, and a `.mncp` pack opens in its own tab. While Mistel runs, files opened this way go to the window that is open; a second Mistel never starts.

To remove Mistel: Windows Settings, Apps, Mistel, Uninstall; `sudo apt remove mistel` or `sudo dnf remove mistel`; or delete the AppImage.

## Folders

| Folder | What is in it |
|---|---|
| `ui/src/lib/` | The state of the app: the workspace (screen, tabs), the tab kinds, the commands and their shortcuts, the fuzzy search, toasts, motion; `library/` the library both screens share |
| `ui/src/components/` | The components of the design system: button, segment, row, table head, inspector section, fit grid, tag, field, select, check box, switch, toasts, command palette |
| `ui/src/shell/` | The window around the screens: sidebar, title bar, tab strip, status bar |
| `ui/src/lib/device/` | The Test screen's state: devices, the device's answers, the switches and the live log |
| `ui/src/editor/` | The editor tab: the open file's state (`doc.svelte.ts`), the tree, form, source and check views |
| `ui/src/lib/release/`, `ui/src/lib/settings/` | The Release screen's state (`store.svelte.ts`) and what it works out from the library (`model.ts`: the versions players may have, the packs that hold a file); the Settings screen's state and its rules (key states, the hand-over, the keys a release takes by default); `look.svelte.ts` the look |
| `ui/src/convert/` | Import and convert: the queue (`queue.svelte.ts`), the rules that plan it (`plan.ts`: game code, what a row still needs, which sources make one file) and the result view |
| `ui/src/screens/` | One view per screen; `Gallery.svelte` shows every component in all its states (development builds only) |
| `ui/src/styles/` | The design tokens and the fonts |
| `src-tauri/` | The Tauri shell in Rust: the window and the commands the interface calls; `editor.rs` reads, changes, checks and saves cheat files through the format library; `library.rs` lists folders, scans them, shows pack details and copies cheats; `convert.rs` reads what is dropped, converts it, saves it and writes it back to Atmosphère; `release.rs` makes, checks, signs and writes new versions; `settings.rs` the settings file, the keys and the authors you trust; `launch.rs` takes the files the system hands to Mistel; `update.rs` the in-app updates; `device/` talks to devices over adb |
| `src-tauri/linux/` | The file types for Linux desktops, installed with the `.deb` and `.rpm` packages |
| `src-tauri/windows/` | Hooks of the Windows setup.exe: the uninstaller also removes the `.mncf` and `.mncp` keys |
| `scripts/` | The app's version (`version.py`), the update manifest of a release (`update_manifest.py`), the tag a release's notes start from (`notes-start.sh`), with their tests, and the install checks the release workflow runs on what it built (`install-check.ps1`, `install-check.sh`, which read the open tabs with `in_local_storage.py`) |

The work itself (port, release, keys, check, the library index) is the `mistel-core` crate in `core/`, beside `src-tauri/` in the same Cargo workspace ([core/README.md](core/README.md)).

## Build and run

You need Node.js 20.19 or later and Rust 1.92 or later. On Linux, also the libraries Tauri needs, on Ubuntu 24.04:

```bash
sudo apt install libwebkit2gtk-4.1-dev build-essential libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
```

Then, in `app/`:

```bash
npm ci
npm run icons        # the app icons, made from src-tauri/icons/icon.svg
npm run tauri dev    # the app, reloading on every change
```

`npm run dev` alone serves the interface in a browser on port 1420, without the Rust side; the window buttons and the core version are left out there.

A release build without installers:

```bash
npx tauri build --no-bundle
```

The program is then in `target/release/` (`mistel.exe` on Windows, `mistel` on Linux).

The installers of your system, as a release has them:

```bash
npm run icons
npx tauri build      # Windows: setup.exe and MSI; Linux: AppImage, .deb and .rpm
```

They are in `target/release/bundle/`, one folder per kind. The first run downloads the tools Tauri builds them with (NSIS and WiX on Windows, linuxdeploy on Linux). `npx tauri build --bundles deb` builds one kind only. How a release is made, the version and the open decisions on update keys and Windows code signing: [RELEASING.md](RELEASING.md).

## Checks

Every change runs these, as the `app` job of the CI does on Windows and Linux:

```bash
npm run check        # svelte-check, warnings count as errors
npm test             # the workspace (tabs), the command keys, the fuzzy search, the editor's file state, opened files and the library's rows, tabs and filter, the import queue, the release and settings state, and the look
npm run build
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
python scripts/version.py check                # one version in Cargo.toml, package.json and the lock files
python -m unittest discover -s scripts         # the release scripts
```

## Tabs

Every open thing is a tab: a cheat file, a pack, a port run, later a Muninn session. A kind of tab is registered once, with its icon, the sidebar place it belongs to and the view that shows it:

```ts
// The data of the new kind, plain JSON, since it is saved for the next start.
declare module '$lib/tabs/types' {
  interface TabData { muninn: { game: string } }
}

registerTabType({ kind: 'muninn', label: 'Muninn session', icon: 'find', screen: 'muninn', view: MuninnSession });

workspace.open('muninn', 'lumen-drift 1.0.2', 'Lumen Drift 1.0.2', { game: 'lumen-drift' });
```

Opening the same kind and key again goes to the tab that is already open. A view marks unsaved changes with `workspace.setDirty(tab.id, true)`; `beforeClose` on the kind can keep a tab open until the changes are saved.

| Keys | What they do |
|---|---|
| Ctrl K | The command palette: screens, open tabs and commands |
| Ctrl W, middle click | Close the tab |
| Ctrl Shift T | Bring back the tab closed last, where it was |
| Ctrl Tab, Ctrl Shift Tab | The next or previous tab |
| Drag a tab | Move it in the strip |

## Import and convert

The Import screen takes cheat files by drag and drop on the window, or from the Files and Folder pickers:

| Source | What it becomes |
|---|---|
| Atmosphère `.txt`, alone, in folders (`atmosphere/contents/<title ID>/cheats/`) or in ZIPs, EdiZon sections included | One `.mncf` file per game; the versions of one game become one file with a build for each |
| IPS and IPS32 (`exefs_patches/<set>/<build ID>.ips`), IPSwitch `.pchtxt` | One `.mncf` file per game, one cheat per patch; a patch needs the module it patches, from a dump |
| `.mncf` files, and the files of `.mncp` packs whose hashes match | Read as they are, cheat by cheat |

Each row converts in turn through the format library. With a dump of the build in one of the dump folders, patches get `expect` from the game's code and a pattern wherever one is found; without it, cheats keep their offsets or their Atmosphère code. The places an emulator rewrote (`main.changed.tsv` beside the module) can be left out. The result is saved next to its source, or in a folder you pick, under a name no other file has; a file is never replaced. Back to Atmosphère writes each build as `<build ID>.txt` with every cheat's own code and compares it with the source, and asks before it replaces a file of that name.

| Keys | What they do |
|---|---|
| Ctrl Enter | Convert the waiting rows |
| Esc | Stop after the file that converts |
| Delete | Take the selected row out of the queue |

## Release and sign

The Release screen makes the next version of a cheat file or a pack (spec, section 17), with `mistel-core`'s release and pack code. It opens what Packs hands over (a pack, or a new pack), what Port hands over (a pack, with the ported file in place of the file it came from), what the palette's "Release a cheat file", "Release a new version of a pack" and "New pack" pick, or a file of the library.

- **The version players have.** A new version is compared with the version players have now: one Mistel released before (each release is kept in the app's data folder, `released/`), another copy of the same `id` in the library folders, also inside a pack, the file itself where it was not changed since it was signed, or a file you pick. The newest is taken by default. A pack's version players have is the pack itself.
- **What changed.** Cheats added and removed by their ids, game versions added and removed, a removed and an added cheat with the same name offered as one renamed (so that what players set follows it), cheats marked as working again, and the words players read. For a pack the same by file path, and a file whose copy changed. A pack's files can be taken out, added, and replaced by a newer copy from the library.
- **Checks before release**, as a runtime makes them: the file is valid `mncf/1` and its cheats have no problems; every pattern is found once and every `expect` matches in each game version that has a dump in the dump folders (a version without a dump is named, not checked); runtimes take the version as newer; it is signed by a key of the version players have; the same id and game; a pack holds each file id once. The version players have, the pack a new version replaces and each file a pack takes in must check out: one changed after it was signed, or signed by a key someone else revoked, blocks. One signed by a key you revoked yourself (it must still verify with that key) is said, so that you look at it first; the new version then needs a current key, and runtimes take it only where players add it by hand, unless a current key of yours signed it too and signs the new one as well, which the screen says. Problems block the release; what is only worth knowing is shown beside them.
- **Keys.** The keys that signed the version players have are picked, with the key each hands over to; for a first version, your newest key. The screen says what the keys mean for runtimes: as before, a hand-over to a new key, or a version runtimes will refuse. Signing stays optional: an unsigned version is used like any other.
- **Writing.** Ctrl Enter signs and writes the new version over the file it was made from, so that the file keeps its change entries; "Save to a folder" also writes a copy into a folder (the folder for releases in Settings first). A new pack goes into the folder for releases or one you pick. A file in a folder is replaced only after you say so. Each file is written through a staged file and a rename, read back, and checked again: the bytes, the version and every key's signature; where that fails, the old bytes are put back. Unsaved changes of the file in the editor are saved first, after asking, and the editor reads the new version afterwards.
- **Also update a pack.** Packs of yours in the library folders that hold a copy of the file get the new version in it, as their own next version, signed with the same keys.

## Settings

Settings keep `settings.json` in the app's config folder: the cheat folders, dump folders, places the cheats run, the folder for releases, your name as an author, and the device question. The Library's folders were in `library.json` before; the first start takes them over and leaves that file as it was. A settings file that does not read is said, never written over.

- **Signing keys.** The secret of each key is in the OS keychain (Windows Credential Manager, the Secret Service on Linux) under the service `mistel`; `keys.toml` beside the settings holds only what anyone may know. New key, import of a secret key file of `mistel keygen`, the public key copied or saved, an encrypted backup with a passphrase of at least 8 characters (Argon2id and XChaCha20-Poly1305) and its restore, a hand-over to a new key with the files still to sign with both, finishing the hand-over, and revoking (after a question that says what follows). No secret is shown, logged or written in plain form. Where no keychain answers (a Linux desktop without the Secret Service), the screen says what to start, and the keys are listed but sign nothing.
- **Authors you trust.** Their public keys, from a `.pub` file, a trust list (`mncf-keys/1`) or a key pasted as text, each shown with its key id before it is added, kept in `trusted.toml`, itself a trust list of the spec. A file or pack signed by one of them is verified with their name (Packs, Release); one signed by a key nobody trusts still works, without that mark. With "Ask before cheats from an unknown key go to a device", the Test screen asks before such a file goes to a device.
- **Look.** Light or light with more contrast, comfortable or compact rows, motion as the system says or less, and the text size; applied at once and kept for the next start.
- **Updates.** The version and what the look for a newer one found; the look happens once at every start, and on "Look now".

## Test on a device

The Test screen puts cheats into [Peanuts Native](https://github.com/igawa6/peanuts-native) on an Android device and shows what the game does with them. adb is called from the Rust side only (`src-tauri/src/device/`), never from the interface; on Windows without a console window.

- **adb.** The program the player chose, else `MISTEL_ADB`, `ANDROID_HOME` or `ANDROID_SDK_ROOT` (`platform-tools/`), `PATH`, and the SDK's usual folder. Where none is found, the screen lists where it looked.
- **Devices.** `adb devices -l` every few seconds: ready, unauthorized (the device's screen asks), offline, no USB permissions on Linux. A ready device is asked for its model, Android version, clock and the Peanuts builds installed (`pm`, `dumpsys package`: version and whether it is debuggable). Over the network: `adb connect host:port`, `adb pair` with the six-digit code, and the devices `adb mdns services` finds.
- **Which build.** Only the Peanuts Native test build (`dev.nxnative.android.test.peanuts`) and developer build (`dev.nxnative.android.peanutsdev`), when they are debuggable: Android lets a computer write into an app's folders through `run-as` only there. Every command, `run-as` and push is refused for any other package, the release build (`dev.nxnative.android.peanuts`) above all; other builds are named and left alone.
- **Push.** The open cheat file becomes one Atmosphère cheat file per version of the game (`core`: the file's own meaning; a pack's files are merged into one per version), written as a source of its own beside the player's imports: `files/cheats/<title ID>/sources/mistel-<name>-<six digits of the SHA-256 of the file's path>/<build ID>.txt` (two files of the same name are two sources) and `source.tsv` (name, `from` file, when it was added, on). A push again keeps when it was added and whether the player switched it off in Peanuts. Each file goes into the device's temporary folder with `adb exec-in`, is checked there by SHA-256, and is then copied into place as the app (`adb shell` with input loses the end of it on Windows), and is read back after writing. The screen compares the copy on the device with the file: the same, older (the file changed since) or newer (pushed since), with the device's clock taken into account. A newer copy is replaced only after the player says so; a file a push replaces stays beside the new one as `<build ID>.txt.bak`, which Peanuts does not read. Peanuts merges the sources into the file the game reads at each start; a cheat whose name another source has gets the source's name after it (`Coins (lumen-drift.mncf)`), and the screen follows that name.
- **The game's version** comes from the pack's `pack.tsv` (`build` row `main=`), else from the file the last start wrote. Each cheat is checked against it as the Library does.
- **On a copy of the save.** The test and developer builds play a game on the save that `DM_SAVE` names in their `files/env-<title ID>.txt` (Peanuts counts both as test apps; the last `DM_SAVE` line wins, and an empty one names no folder). A start from Mistel copies the game's save to `files/saves-mistel/<title ID>` and names the copy there in exactly one `DM_SAVE` line (the file's other lines kept, an empty `DM_SAVE` line replaced). While a game runs, no new copy is made and nothing starts. Before that it keeps the env file as it was on this computer (the app's data folder, `device/`). The file is put back only once the game is seen running, Peanuts refused the start, or three minutes passed, also when the start command itself timed out; what could not be put back is said, stays kept, and is put back at the next start or when the screen opens. An env file that names a save already is left as it is, and the game plays on that save. If the copy or the file cannot be made, nothing starts. The copy keeps what the test played until the next start from Mistel; the save in Peanuts is not touched.
- **Start and stop** go through Peanuts' control door (`peanuts/docs/CONTROL.md`): `am start -n <package>/dev.peanuts.ctl.Command -e cmd play -e title_id <title ID>`, and `-e cmd game -e do stop -e confirm true`. The answers and whether a game runs come from `/sdcard/Android/data/<package>/files/ctl/status.json`; the screen sends `-e cmd status` once per device, since Peanuts writes the file only after a command in its process.
- **Switches** show `<build ID>.enabled` of the game's cheats folder: the cheats that are on, as the last start wrote it and the in-game panel changes it. A master code is always on.
- **The live log** is `adb logcat -v time -s nxnative:I peanuts-ctl:I`: the cheat engine's lines (`cheats:`, `cheat "<name>"`, refusals marked `[RED]`) and the control door's answers. A cheat the engine turns off shows as turned off with the engine's words. Bytes that are no UTF-8 do not end the log; when adb's log ends (the device went away), the screen says so, and only for the log it follows now (each start carries its own mark, and a log the screen stopped says nothing more). While the game runs, the screen asks for one `stats` line every ten seconds (`-e cmd game -e do ctl -e line stats`) for the frame rate.

Checked on an AYN Thor with Android 13 and the Peanuts Native test build: the device and its builds, push and read back, the copy of the save and the env file put back around a start (which Peanuts refused for a game its Home could not play), the answer to the cheat switch, and the live log of the control door. A game running with the pushed cheats (the engine's lines, `.enabled`, the frame rate) was checked against a made-up device on Windows and Linux.

What Peanuts Native does not offer a computer yet, and how the screen shows it:

| Board part | Peanuts Native | The screen |
|---|---|---|
| Switching a cheat while the game runs | Only its in-game panel (`nxhost_cheat_set`); the control door has no command for it | Sends `-e cmd game -e do cheat -e key <name> -e value on\|off`. A Peanuts build without the command answers `bad_args` (`not cheat`): the switches then show the game's state and say to use the in-game panel |
| Each cheat's state and reason while it runs | In the game's process only (`nxhost_cheat_status`) | The engine's log lines: what it wrote, what it turned off and why |
| Monitor values | The engine runs the file's writes and patches, not its reads | The monitors' labels with no value, and a line saying why |
| Crash guard | None on Android (the Mac host has one) | Says so |
| Save backup before a cheat that touches the save | None; the test and developer builds play on the save `DM_SAVE` names | A start from Mistel plays on a copy (above) |

## Fonts

[Familjen Grotesk](https://github.com/Familjen-Sthlm/Familjen-Grotesk) and [IBM Plex Mono](https://github.com/IBM/plex) come from the Fontsource packages and are built into the app; nothing is fetched at run time. Both are under the SIL Open Font License 1.1; the license texts ship with the app in `ui/public/fonts/`.
