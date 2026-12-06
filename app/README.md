# App

Mistel as a desktop app for Windows and Linux: one window for players and cheat authors, with the library, the editor, import and convert, port, release and sign, tests on a device, packs and Muninn. Under the GNU General Public License v3.0 ([LICENSE](../LICENSE)).

Built with [Tauri 2](https://tauri.app): a Rust backend and the system's web view (WebView2 on Windows, WebKitGTK on Linux), with the interface in Svelte 5 and TypeScript.

| What | Status |
|---|---|
| The window: own title bar with the Ctrl K search and the window buttons, the sidebar with every place, the status bar | Done |
| Tabs for every open thing: cheat files, packs, port runs; reorder, close, reopen, restored on the next start | Done |
| The components of the design system, with motion, and the command palette | Done |
| The editor: every open `.mncf` file in its own tab, the cheat tree, Form and Source views of the same file kept in step, run modes, buttons, tags, values (only the numbers an `fmov` can hold), places per build, and a live check with the listing of the game's code where a dump is there | Done |
| Library: the games in the folders you choose, the fit of each cheat per game version, where the cheats run; scan with progress, only changed files read again | Done |
| Packs: what each pack holds and whether it checks out, copying its cheats to the places they run | Done |
| Import and convert: drop or pick cheat files, folders, ZIPs and packs; a queue that converts one after another to `.mncf`, checked against the game's code from the dump folders, and shows for every cheat what it became and why; back to Atmosphère with the same code | Done |
| Port, Release and sign, Test on a device, Muninn, Settings | Empty frames; each screen comes with its own area |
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
| `ui/src/editor/` | The editor tab: the open file's state (`doc.svelte.ts`), the tree, form, source and check views |
| `ui/src/convert/` | Import and convert: the queue (`queue.svelte.ts`), the rules that plan it (`plan.ts`: game code, what a row still needs, which sources make one file) and the result view |
| `ui/src/screens/` | One view per screen; `Gallery.svelte` shows every component in all its states (development builds only) |
| `ui/src/styles/` | The design tokens and the fonts |
| `src-tauri/` | The Tauri shell in Rust: the window and the commands the interface calls; `editor.rs` reads, changes, checks and saves cheat files through the format library; `library.rs` lists folders, scans them, shows pack details and copies cheats; `convert.rs` reads what is dropped, converts it, saves it and writes it back to Atmosphère; `launch.rs` takes the files the system hands to Mistel; `update.rs` the in-app updates |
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
npm test             # the workspace (tabs), the command keys, the fuzzy search, the editor's file state, opened files and the library's rows, tabs and filter, and the import queue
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

## Fonts

[Familjen Grotesk](https://github.com/Familjen-Sthlm/Familjen-Grotesk) and [IBM Plex Mono](https://github.com/IBM/plex) come from the Fontsource packages and are built into the app; nothing is fetched at run time. Both are under the SIL Open Font License 1.1; the license texts ship with the app in `ui/public/fonts/`.
