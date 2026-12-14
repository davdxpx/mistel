# App

Mistel as a desktop app for Windows and Linux, plus the standalone `mistel` CLI binary (crate `mistel-cli`) and local MCP server. One workspace for `.mncf` cheats, `.mncp` packs, `.pnk` Peanuts Native kits, `.mnmf` content mods, and local recompilation workflows. Under the GNU General Public License v3.0 ([LICENSE](../LICENSE)).

Docs: [Player & Studio](../mistel-docs/02-desktop-app/player-and-studio.md), [Projects Workbench](../mistel-docs/02-desktop-app/projects-workbench.md), [Architecture](../mistel-docs/01-architecture/overview.md), and [CLI & MCP](../mistel-docs/05-cli-and-mcp/cli.md).

## Workspace Architecture and Transition

The Cargo workspace in `app/Cargo.toml` contains five crates and is actively transitioning from the legacy Tauri 2 + Svelte 5 shell (`src-tauri/` + `ui/`) to a pure-Rust native desktop workbench built on [GPUI](https://www.gpui.rs/) (`native/` + `runtime/`):

| Crate | Folder | Role | Status |
|---|---|---|---|
| `mistel-app` | [`native/`](native/) | Native GPUI desktop workbench (`gpui` 0.3, `gpui_platform` 0.3, `rfd` 0.18), zero WebView or Node.js runtime; **Player Mode** (`Library`, `Packs & Kits`, `Devices`) and **Studio Mode** (`Projects` 3-pane IDE with live file watcher across `File`, `Profile`, `Patches`, `Display`, `Content`, `Lab`, `Export`, plus `Library`, `Cheat Editor`, `Tools`, `Devices`) and `Settings` | Active native frontend |
| `mistel-runtime` | [`runtime/`](runtime/) | Tauri-free OS runtime extracted from `src-tauri`: standard `AppPaths`, `settings.json` / `keys.toml` / `trusted.toml`, Android ADB device management, managed toolchain provisioning, engine registry, native updater (`reqwest` + `rustls` + `minisign-verify`), `convert`, `editor`, `library`, `port`, `release`, `studio`, and `credits` | Active runtime layer |
| `mistel-core` | [`core/`](core/) | Shared domain engine for `.mncf`, `.pnk`/`.mnmf` targets, `patch-ops/1`, `mistel-content-patch/1`, `pnk-display/1`, `lab`, `recomp`, and the JSON tool registry ([core/README.md](core/README.md)) | Shared core |
| `mistel-cli` | [`cli/`](cli/) | Standalone `mistel` CLI and stdio JSON-RPC MCP server (`mistel mcp`, [cli/README.md](cli/README.md)) | Active CLI / MCP |
| `mistel-tauri-legacy` | [`src-tauri/`](src-tauri/) + [`ui/`](ui/) | Legacy Tauri 2 shell (binary `mistel-tauri`, WebView2 / WebKitGTK) and Svelte 5 + TypeScript interface; retained during the cutover to `mistel-app` and still used by the current installer packaging ([RELEASING.md](RELEASING.md)) | Transitional |

Kit verification and `.pnk` parsing use [`pnk`](../targets/peanuts/pnk-rust/) over `pnk-format`, `pnk-profile`, and `pnk-patchops` from [`davdxpx/pnk-crates`](https://github.com/davdxpx/pnk-crates) (all `GPL-3.0-only`), alongside the MIT-licensed `.mncf` library in [`format/lib/rust`](../format/lib/rust/).

| What | Status |
|---|---|
| The window: own title bar with the Ctrl K search and the window buttons, the sidebar with every place, the status bar | Done |
| Tabs for every open thing: cheat files, packs, port runs; reorder, close, reopen, restored on the next start | Done |
| The components of the design system, with motion, and the command palette | Done |
| **Kit Studio: Game and Build (Recomp Workbench)**: connect `peanuts` (official or local checkout), `recomp doctor` environment check, managed toolchain setup, `build-importer`, `probe`, local `ingest` (`.nsp`/`.xci`/`.nsz`/`.xcz`/`.nup` with user's local `prod.keys` and firmware), `survey`, `pack`, `port-update` across ExeFS builds, `diagnose` on run logs, and 7-stage `next` guide | Done |
| **Kit Studio: Kit Project and Runtime/Patches**: read-only Switch dump inspection, `mistel-project/1` (`mistel.toml`) and `pnk/1` (`kit.toml`) scaffolding, `profile/runtime.toml` (`pnk-runtime/1`) and `[abi].engine_baseline` / `engine_holds` editing (compiled into `profile.bin` by the runtime), and `profile/patches.toml` (`patch-ops/1` + gated `[[raw_cut]]`) editing and dump `expect` verification | Done |
| **Kit Studio: Text and Content**: `mistel-content-patch/1` recipe authoring, RomFS and `SARC`/`Yaz0` archive inspection (`MSBT`, `BYML`, `JSON`, `INI`), layered merge preview (`display/` then `content/` then `.mnmf` mods), conflict detection, and `expect_sha256` isolation | Done |
| **Kit Studio: Screen Fill**: live `pnk-display/1` (`display/screen.toml`) viewport and safe-area planning across aspect ratios, handheld/docked modes, and UI panes or Nintendo `FLYT` (`.bflyt`, `.szs`, `.sarc`) layouts | Done |
| **Kit Studio: Device Lab**: save-isolated (`DM_SAVE`) multi-aspect smoke runs, screenshot inspection, SHA-256-verified `.seed`/`.keys` pulling, and `compat.toml` device report authoring on allowlisted test/dev ADB builds (`dev.nxnative.android.test.peanuts`, `dev.nxnative.android.peanutsdev`, never the release app) or desktop-local sandboxes | Done |
| **Kit Studio: Export, Sign, and Verify**: deterministic `.pnk` (`pnk/1`) and `.mnmf` (`mnmf/1`) export, granular update diffs (`meta < play < content < shaders < code` and `code_sha256`), Ed25519 signing from the OS keychain, canonical per-module SHA-256 checks, capability gates, and 3-tier trust (`official`, `trusted_creator`, `local_unsigned`) with `kit.cert` delegation support | Done |
| **CLI and local MCP server (`mistel`)**: command-line interface and stdio JSON-RPC MCP server (`mistel mcp`) exposing safe local inspection, verification, export, content, display, lab, and recomp tools without private-key or release-package access ([cli/README.md](cli/README.md)) | Done |
| The editor: every open `.mncf` file in its own tab, the cheat tree, Form and Source views of the same file kept in step, run modes, buttons, tags, values (only the numbers an `fmov` can hold), places per build, and a live check with the listing of the game's code where a dump is there | Done |
| Test on a device: devices over adb (USB and network), the open `.mncf` file or `.mncp` pack pushed to Peanuts Native, start and stop of the game, each cheat's state, the live log | Done |
| Library: the games in the folders you choose, the fit of each cheat per game version, where the cheats run; scan with progress, only changed files read again | Done |
| Packs: what each pack holds and whether it checks out, copying its cheats to the places they run | Done |
| Import and convert: drop or pick cheat files, folders, ZIPs and packs; a queue that converts one after another to `.mncf`, checked against the game's code from the dump folders, and shows for every cheat what it became and why; back to Atmosphère with the same code | Done |
| Release and sign: a new version of a cheat file or a pack, with what changed since the version players have, the checks a runtime makes, signed with your keys from the keychain, written whole and read back; new packs; packs that hold the file updated with it | Done |
| Settings: signing keys in the OS keychain (new, import, hand-over, backup and restore, revoke), the authors you trust, folders, devices, places the cheats run, updates, recompilation engines & keys, the look | Done |
| Port, Muninn | Empty frames; each screen comes with its own area |
| Installers for Windows and Linux plus `mistel` CLI archives; `.mncf` and `.mncp` files open in Mistel by double click, always in the one open window; a release workflow; in-app updates, signed offline by the maintainer ([RELEASING.md](RELEASING.md)) | Done |

## Install

Every app release on the [releases page](https://github.com/davdxpx/mistel/releases) has these files:

| System | File | How |
|---|---|---|
| Windows 10 and 11 | `Mistel_<version>_x64-setup.exe` | Double click. Installs for your user only, without administrator rights |
| Windows, for every user of the computer | `Mistel_<version>_x64_en-US.msi` | Double click; needs an administrator |
| Ubuntu 22.04 and later, Debian 12 and later | `Mistel_<version>_amd64.deb` | `sudo apt install ./Mistel_<version>_amd64.deb` |
| Fedora, openSUSE | `Mistel-<version>-1.x86_64.rpm` | `sudo dnf install ./Mistel-<version>-1.x86_64.rpm` |
| Any other Linux | `Mistel_<version>_amd64.AppImage` | `chmod +x` it and start it; nothing is installed, so `.mncf` files do not open in it by double click |
| Windows CLI / MCP | `mistel-<version>-windows-x86_64.zip` | Extract `mistel.exe` anywhere on your `PATH` |
| Linux CLI / MCP | `mistel-<version>-linux-x86_64.tar.gz` | Extract `mistel` (`tar -xzf ...`) anywhere on your `PATH` |

`SHA256SUMS` has the checksum of every file above: `sha256sum -c SHA256SUMS --ignore-missing` in the download folder. On Linux, the desktop app needs WebKitGTK 4.1, which the `.deb` and `.rpm` packages pull in.

The Windows installers are not code-signed yet, so Windows SmartScreen may show "Windows protected your PC" for a new version: "More info", then "Run anyway".

After the install, a double click on a `.mncf` cheat file starts Mistel and opens the file in the editor, and a `.mncp` pack opens in its own tab. While Mistel runs, files opened this way go to the window that is open; a second Mistel never starts.

To remove Mistel: Windows Settings, Apps, Mistel, Uninstall; `sudo apt remove mistel` or `sudo dnf remove mistel`; or delete the AppImage or `mistel` binary.

## Folders

| Folder | What is in it |
|---|---|
| `native/` | `mistel-app`: GPUI desktop workbench (`app.rs`, `shell.rs`, `state.rs`, `theme.rs`, `motion.rs`, `components.rs`, `setup.rs`, `streaming.rs`, `text_input.rs`, `assets.rs`, `icons.rs`, and `screens/` including `projects.rs`, `projects_code.rs`, `projects_media.rs`, `projects_lab.rs`, `library.rs`, `packs.rs`, `editor.rs`, `tools.rs`, `devices.rs`, `settings.rs`) |
| `runtime/` | `mistel-runtime`: Tauri-free OS runtime (`paths.rs`, `settings.rs`, `toolchain.rs`, `engines.rs`, `updater.rs`, `studio.rs`, `library.rs`, `editor.rs`, `convert.rs`, `port.rs`, `release.rs`, `credits.rs`, and `device/`) |
| `core/` | `mistel-core`: shared Rust engine behind `mistel-app`, `mistel-runtime`, `mistel-cli`, and `mistel-tauri-legacy` ([core/README.md](core/README.md)) |
| `cli/` | `mistel-cli`: `mistel` command-line tool and local stdio MCP server (`mistel mcp`, [cli/README.md](cli/README.md)) |
| `ui/src/lib/` | Transitional Svelte 5 app state: workspace tabs, commands, fuzzy search, toasts, motion, `library/`, and `studio/` |
| `ui/src/components/` | Transitional Svelte design-system components including `ScreenFillCanvas` |
| `ui/src/shell/` | Transitional window chrome: sidebar, title bar, tab strip, status bar |
| `ui/src/lib/device/` | Transitional Test screen state: devices, switches, and live log |
| `ui/src/editor/` | Transitional cheat editor tab: `doc.svelte.ts`, tree, form, source, and check views |
| `ui/src/lib/release/`, `ui/src/lib/settings/` | Transitional Release and Settings stores |
| `ui/src/convert/` | Transitional Import and convert queue (`queue.svelte.ts`, `plan.ts`) |
| `ui/src/screens/` | Transitional Svelte screen views; `studio/` holds the Kit Studio steps (`RecompStep`, `InitStep`, `ProfileStep`, `ContentStep`, `DisplayStep`, `LabStep`, `ExportStep`, `VerifyStep`, `SetupGate`) |
| `ui/src/styles/` | Design tokens and fonts |
| `src-tauri/` | Transitional Tauri 2 shell (`mistel-tauri-legacy`, binary `mistel-tauri`) in Rust (`editor.rs`, `library.rs`, `convert.rs`, `release.rs`, `settings.rs`, `launch.rs`, `update.rs`, `device/`, `studio.rs`, `toolchain.rs`) |
| `src-tauri/linux/` | The file types for Linux desktops, installed with the `.deb` and `.rpm` packages |
| `src-tauri/windows/` | Hooks of the Windows setup.exe: the uninstaller also removes the `.mncf` and `.mncp` keys |
| `scripts/` | The app's version (`version.py`), the update manifest of a release (`update_manifest.py`), the tag a release's notes start from (`notes-start.sh`), with their tests, and the install checks the release workflow runs on what it built (`install-check.ps1`, `install-check.sh`, which read the open tabs with `in_local_storage.py`) |

The shared domain engine (port, release, keys, check, the library index, Kit Studio, `.pnk`/`.mnmf` targets, recomp workflows, and the agent tool registry) lives in `mistel-core` under `core/`, while OS integration (paths, settings, ADB, toolchains, updater) lives in `mistel-runtime` under `runtime/`, serving `native/`, `cli/`, and the transitional `src-tauri/` shell in the same Cargo workspace ([core/README.md](core/README.md)).

## Build and run

### Native GPUI workbench (`mistel-app`) and CLI (`mistel`)

Workspace crates use Rust 1.92+ (`mistel-app` sets `rust-version = "1.100"` in `native/Cargo.toml`). From `app/`:

```bash
cargo run -p mistel-app
cargo build --release --locked -p mistel-app
```

To build or run the `mistel` CLI (Cargo package `mistel-cli`):

```bash
cargo build --release --locked -p mistel-cli   # writes target/release/mistel(.exe)
cargo run --locked -p mistel-cli -- --help
```

### Transitional Tauri 2 + Svelte 5 desktop shell (`mistel-tauri-legacy`)

You need Node.js 20.19 or later and Rust 1.92 or later. On Linux, also the libraries Tauri needs, on Ubuntu 24.04:

```bash
sudo apt install libwebkit2gtk-4.1-dev build-essential libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
```

Then, in `app/`:

```bash
npm ci
npm run icons        # the app icons, made from src-tauri/icons/icon.svg
npm run tauri dev    # the Tauri app, reloading on every change
```

`npm run dev` alone serves the Svelte interface in a browser on port 1420, without the Rust side; the window buttons and the core version are left out there.

A release build of the Tauri desktop app without installers:

```bash
npx tauri build --no-bundle
```

The program is then in `target/release/` (`mistel-tauri.exe` on Windows, `mistel-tauri` on Linux).

The installers of your system, as a release has them:

```bash
npm run icons
npx tauri build      # Windows: setup.exe and MSI; Linux: AppImage, .deb and .rpm
```

They are in `target/release/bundle/`, one folder per kind. The first run downloads the tools Tauri builds them with (NSIS and WiX on Windows, linuxdeploy on Linux). `npx tauri build --bundles deb` builds one kind only. How a release is made, the version and the open decisions on update keys and Windows code signing: [RELEASING.md](RELEASING.md).

## Checks

Every change runs these across the `app/` workspace (`mistel-app`, `mistel-runtime`, `mistel-core`, `mistel-cli`, and `mistel-tauri-legacy`), as the `app` job of the CI does on Windows and Linux:

```bash
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
npm run check        # svelte-check, warnings count as errors (transitional UI)
npm test             # workspace (tabs), commands, fuzzy search, editor, library, studio, import queue, release, settings, look
npm run build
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

## Kit Studio and Recomp Workbench

The **Kit Studio** screen (`ui/src/screens/Studio.svelte`, `src-tauri/src/studio.rs`) groups eight sub-views across four areas (`Build`, `Editor`, `Lab`, `Release`):

- **Game and Build (Recomp Workbench)**: connects an engine checkout (`peanuts` official or local folder), runs `recomp doctor` and optional managed toolchain setup, builds `nximport_cli`, probes `.nsp`/`.xci`/`.nsz`/`.xcz`/`.nup` inputs, runs local `ingest` (using the player's own local `prod.keys` and firmware without reading or storing key contents), runs `survey` (`insn_census`, `nso_syms`, `loader_census`), invokes `pack` (`peanuts_build.py`), ports patches across old/new ExeFS dumps (`port-update`), diagnoses run logs (`diagnose`), and tracks a 7-stage progress checklist (`next`).
- **Kit Project**: inspects a local Switch dump folder read-only (`title_id`, NSO0 build IDs, RomFS summary, engine hint), creates a `mistel-project/1` (`mistel.toml`) or `pnk/1` (`kit.toml`) project, and stores per-machine dump links outside the project tree.
- **Runtime and Patches**: edits `profile/runtime.toml` (`pnk-runtime/1`) and `[abi].engine_baseline` / `engine_holds`, plus `profile/patches.toml` (`patch-ops/1` typed operations and gated `[[raw_cut]]`) with `expect` verification against the linked dump.
- **Text and Content**: inspects RomFS files and `SARC`/`Yaz0` archives (`MSBT`, `BYML`, `JSON`, `INI`), authors `mistel-content-patch/1` recipes, previews deterministic layered merges (`display/` then `content/` then `.mnmf` mods), and surfaces conflicts and `expect_sha256` guards.
- **Screen Fill**: evaluates `pnk-display/1` (`display/screen.toml`) across aspect ratios (`16:9`, `20:9`, `21:9`, etc.), handheld/docked modes, and safe insets against UI pane definitions or Nintendo `FLYT` (`.bflyt`, `.szs`, `.sarc`) layouts.
- **Device Lab**: stages verified artifacts, pulls `.seed`/`.keys` prewarm files with SHA-256 verification, and runs save-isolated (`DM_SAVE`) multi-aspect smoke passes on allowlisted test/dev Android ADB packages (`dev.nxnative.android.test.peanuts`, `dev.nxnative.android.peanutsdev`, never `dev.nxnative.android.peanuts`) or desktop-local targets, feeding confirmed `[[device_reports]]` back into `compat.toml`.
- **Export, Sign, and Verify**: exports deterministic `.pnk` (`pnk/1`) or `.mnmf` (`mnmf/1`) archives, computes granular update diffs (`meta < play < content < shaders < code` and `code_sha256`), signs `.pnk` manifests with OS keychain keys, verifies canonical per-module SHA-256 digests, enforces `[capabilities]` (`Green` / `Yellow` / `Orange` gates), and evaluates 3-tier trust (`official`, `trusted_creator`, `local_unsigned`) including `kit.cert` delegation.

## CLI and MCP server

The `mistel` CLI (`cli/`, crate `mistel-cli`, [cli/README.md](cli/README.md)) exposes `mistel-core`'s safe local workflow both on the command line and over stdio JSON-RPC 2.0 via `mistel mcp`:

- Kit and mod targets: `init`, `targets list`, `export`, `verify`, `verify-kit`, `diff-kit`, `dump inspect`, `check`, `check-patches`
- Content and display: `content list`, `content preview`, `content apply`, `display plan`
- Device lab (test/dev targets only): `lab targets`, `lab push`, `lab pull-seeds`, `lab pull-logs`, `lab smoke`
- Recomp Workbench: `recomp engines`, `recomp connect-engine`, `recomp doctor`, `recomp build-importer`, `recomp probe`, `recomp ingest`, `recomp survey`, `recomp pack`, `recomp port-update`, `recomp diagnose`, `recomp next`, `toolchain status`, `toolchain install`

`mistel` and `mistel mcp` enforce read-only dump inspection, unsigned kit/mod export, zero OS keychain or private signing-key access, and unconditional refusal of `dev.nxnative.android.peanuts`.

## Fonts

[Familjen Grotesk](https://github.com/Familjen-Sthlm/Familjen-Grotesk) and [IBM Plex Mono](https://github.com/IBM/plex) come from the Fontsource packages and are built into the app; nothing is fetched at run time. Both are under the SIL Open Font License 1.1; the license texts ship with the app in `ui/public/fonts/`.
