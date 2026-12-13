# Mistel

Mistel is an open-source toolkit for modding, tuning, and packaging Switch games that run natively on Android and compatible hosts through compatibility layers built on [nxnative](https://github.com/seedds/nxnative), such as [Peanuts Native](https://github.com/igawa6/peanuts-native). It covers portable `.mncf` cheats, modular `.pnk` game kits, `.mnmf` content mod archives, and local recompilation tooling, built to survive game updates and fail safely.

A mistletoe grows into a host tree and lives from it. Mistel attaches to a game's code and assets in the same way: it never ships game data and never replaces the game.

## Parts

| Part | Folder | What it does | Status | License |
|---|---|---|---|---|
| Mistel Native Cheat Format (`.mncf`) | [`format/`](format/) | One cheat file per game across versions and hosts: guest memory and native code as separate address spaces, byte patterns instead of fixed addresses, original-byte `expect` checks before every write, typed values, groups, presets, extensions, packs (`.mncp`), and Ed25519 signatures | Spec [`mncf/1`](format/spec/mncf-1.md) (draft); reader/writer/converter libraries in Python, Java, C, and Rust; cross-language conformance suite | MIT |
| Target adapters (`.pnk`) | [`targets/`](targets/) | Runtime-specific target specs, verifiers, and integration crates kept separate from `format/`. [`targets/peanuts/`](targets/peanuts/) holds the Peanuts Native Kit (`pnk/1`) spec, `pnk-rust` (built on `pnk-format`, `pnk-profile`, and `pnk-patchops` from [pnk-crates](https://github.com/davdxpx/pnk-crates), plus `pnk-content` and `pnk-readers`), `pnk-java` (Java 8 / Android API 33), and a Rust/Java conformance suite | Draft `pnk/1` spec, 3-tier trust + `kit.cert` delegation, `patch-ops/1`, `pnk-runtime/1`, `pnk-display/1`, `mistel-content-patch/1`, conformance suite | GPL-3.0-only |
| App and CLI (`mistel`, `mistel-cli`) | [`app/`](app/) | Desktop app for Windows and Linux (`mistel`, Tauri 2 + Svelte 5 + Rust `mistel-core`) and standalone CLI / local stdio MCP server (`mistel-cli`, `mistel-cli mcp`): `.mncf` library, packs, editor, import/convert, release/sign, ADB device cheat testing, and **Kit Studio** (Recomp Workbench, `.pnk`/`.mnmf` kit authoring, runtime & patch editing, content recipe merging, Native Screen Fill planning, and save-isolated Device Lab smoke runs) | Version 0.2.0 ([app/README.md](app/README.md), [app/cli/README.md](app/cli/README.md)) | GPL-3.0-only |
| Tools | [`tools/`](tools/) | The Python `mistel` CLI for `.mncf` authors: check a file, convert cheats from other formats, make patterns, port cheats to a new version, sign and pack, release new versions | [Version 1](tools/README.md) | GPL-3.0-only |
| Muninn | [`muninn/`](muninn/) | Analysis: memory scans, pointer paths, call traces and watchpoints, the ground work for cheats, signatures and adapters | Planned | GPL-3.0-only |
| Adapters | [`adapters/`](adapters/) | Engine-level findings shared across games on the same engine (Unreal Engine 4.23+ first) | Planned | GPL-3.0-only |
| SDK | [`sdk/`](sdk/) | Helper code in C for companions and code mods: hooks, a mailbox to the launcher, and guards | Planned | GPL-3.0-only |
| Lab | [`lab/`](lab/) | Standalone test loop on a real Android handheld (device cheat testing and Kit Studio Device Lab smoke runs currently live in [`app/`](app/)) | Integrated in `app/` | GPL-3.0-only |

How the parts fit together: [docs/architecture.md](docs/architecture.md).

## What Mistel never does

- No game files, keys, firmware or anything extracted from a game, in this repository or in an issue. Mistel works on the dump folder that a player made from their own console and keeps everything it extracts there.
- Nothing that asks for keys or explains how to obtain games.
- No cheats or kits for real games in this repository. Signed packs and kits are published separately; an emulator or runtime only loads what the player brings.

## Used by

- **[Peanuts Native](https://github.com/igawa6/peanuts-native)**, since version 0.1.10, with the Java `.mncf` library from [`format/lib/java/`](format/lib/java/). For each cheat file a player adds, it keeps check data: the file as Mistel's converter writes it with the game's own main module. After a game update it finds each cheat's place again and checks the code there before the cheat writes. The player's own files stay as they are.

Other projects are welcome to read `.mncf` too. That is why [`format/`](format/) and its reader libraries are MIT.

## License

Two licenses, by folder:

- [`format/`](format/): the `.mncf` spec and its reader/converter libraries, under the [MIT License](format/LICENSE), so any emulator can read `.mncf` files regardless of its own license.
- [`targets/peanuts/`](targets/peanuts/), [`app/`](app/), and everything else: the [GNU General Public License v3.0](LICENSE) (`GPL-3.0-only`).

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) before you open a pull request. [SECURITY.md](SECURITY.md) says how to report a security problem, such as a signature check that can be fooled.
