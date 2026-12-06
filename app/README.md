# App

Mistel as a desktop app for Windows and Linux: one window for players and cheat authors, with the library, the editor, import and convert, port, release and sign, tests on a device, packs and Muninn. Under the GNU General Public License v3.0 ([LICENSE](../LICENSE)).

Built with [Tauri 2](https://tauri.app): a Rust backend and the system's web view (WebView2 on Windows, WebKitGTK on Linux), with the interface in Svelte 5 and TypeScript.

| What | Status |
|---|---|
| The window: own title bar with the Ctrl K search and the window buttons, the sidebar with every place, the status bar | Done |
| Tabs for every open thing: cheat files, packs, port runs; reorder, close, reopen, restored on the next start | Done |
| The components of the design system, with motion, and the command palette | Done |
| The editor: every open `.mncf` file in its own tab, the cheat tree, Form and Source views of the same file kept in step, run modes, buttons, tags, values (only the numbers an `fmov` can hold), places per build, and a live check with the listing of the game's code where a dump is there | Done |
| Import and convert: drop or pick cheat files, folders, ZIPs and packs; a queue that converts one after another to `.mncf`, checked against the game's code from the dump folders, and shows for every cheat what it became and why; back to Atmosphère with the same code | Done |
| Library, Packs, Port, Release and sign, Test on a device, Muninn, Settings | Empty frames; each screen comes with its own area |

## Folders

| Folder | What is in it |
|---|---|
| `ui/src/lib/` | The state of the app: the workspace (screen, tabs), the tab kinds, the commands and their shortcuts, the fuzzy search, toasts, motion |
| `ui/src/components/` | The components of the design system: button, segment, row, table head, inspector section, fit grid, tag, field, select, check box, switch, toasts, command palette |
| `ui/src/shell/` | The window around the screens: sidebar, title bar, tab strip, status bar |
| `ui/src/editor/` | The editor tab: the open file's state (`doc.svelte.ts`), the tree, form, source and check views |
| `ui/src/convert/` | Import and convert: the queue (`queue.svelte.ts`), the rules that plan it (`plan.ts`: game code, what a row still needs, which sources make one file) and the result view |
| `ui/src/screens/` | One view per screen; `Gallery.svelte` shows every component in all its states (development builds only) |
| `ui/src/styles/` | The design tokens and the fonts |
| `src-tauri/` | The Tauri shell in Rust: the window and the commands the interface calls; `editor.rs` reads, changes, checks and saves cheat files through the format library; `convert.rs` reads what is dropped, converts it, saves it and writes it back to Atmosphère |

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

## Checks

Every change runs these, as the `app` job of the CI does on Windows and Linux:

```bash
npm run check        # svelte-check, warnings count as errors
npm test             # the workspace (tabs), the fuzzy search, the editor's file state and the import queue
npm run build
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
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
