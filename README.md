<p align="center">
  <img src="mistel-docs/assets/mistel-logo.svg" width="104" height="104" alt="Mistel" />
</p>

<h1 align="center">Mistel</h1>

<p align="center">
  <strong>Universal native workbench for Switch recompilations, game kits, content mods, and portable cheats.</strong>
</p>

<p align="center">
  <a href="mistel-docs/README.md">Docs</a> |
  <a href="mistel-docs/01-architecture/overview.md">Architecture</a> |
  <a href="mistel-docs/02-desktop-app/projects-workbench.md">Projects Workbench</a> |
  <a href="mistel-docs/05-cli-and-mcp/cli.md">CLI &amp; MCP</a> |
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

## Why Mistel

Mistel is an open-source toolkit for modding, tuning, and packaging Switch games that run natively on Android and compatible hosts through compatibility layers built on [nxnative](https://github.com/seedds/nxnative), such as [Peanuts Native](https://github.com/igawa6/peanuts-native).

A mistletoe grows into a host tree and lives from it. Mistel attaches to a game's code and assets in the same way: it never ships game data, never bundles keys, and never replaces the game. Every workflow operates locally on the dump folder a player extracted from their own console, with byte-pattern matching and pre-write `expect` verification so cheats and mods survive game updates and fail safely.

## Two Modes, One Workspace

The native desktop workbench (`app/native`, crate `mistel-app`, built with [GPUI](https://www.gpui.rs/) over `mistel-runtime` and `mistel-core`) adapts to both players and authors without splitting into separate tools:

- **Player Mode** (`Library`, `Packs & Kits`, `Devices`): scans cheat and pack folders, evaluates version fit per build against local dumps, inspects `.mncp` cheat packs and `.pnk` game kits, and deploys verified cheats to allowlisted Android test/dev builds over ADB.
- **Studio Mode** (`Projects`, `Library`, `Cheat Editor`, `Tools`, `Devices`): adds the 3-pane Projects Workbench for full kit, content, display, and recompilation authoring alongside the `.mncf` Cheat Editor and the 4-tab Tool Hub (`Import & Convert`, `Port`, `Release & Sign`, `Verify`).

During the ongoing transition from the legacy Tauri 2 + Svelte 5 shell (`app/src-tauri` + `app/ui`), both frontends share the same `mistel-core` engine.

## Key Capabilities

- **Projects Workbench (`app/native`)**:
  - **Live file watcher & editor**: 3-pane workspace with Project Hub, live external-change tracking, and inline TOML/text editing.
  - **Runtime profiles (`pnk-runtime/1`)**: edit `profile/runtime.toml` (engine family, memory mode, spin budget, `[abi].engine_baseline` / `engine_holds`, driver overrides) and compile deterministic `profile.bin` artifacts.
  - **Patches Studio (`patch-ops/1`)**: author typed binary patch operations and gated `[[raw_cut]]` entries in `profile/patches.toml` with live `expect` checks against the linked dump.
  - **Native Screen Fill Display Canvas (`pnk-display/1`)**: plan `display/screen.toml` viewports across aspect ratios (`16:9`, `19.5:9`, `20:9`, `21:9`, `16:10`, `4:3`, `1:1`), safe cutouts, handheld/docked modes, and UI panes or Nintendo `FLYT` (`.bflyt`, `.szs`, `.sarc`) layouts.
  - **Declarative Content Patch Studio (`mistel-content-patch/1`)**: inspect RomFS and `SARC`/`Yaz0` containers (`MSBT`, `BYML`, `JSON`, `INI`), author layered content recipes with feature flags, detect conflicts, and enforce `expect_sha256` fail-safe guards.
  - **1-click Device Lab & `compat.toml` loop**: run save-isolated (`DM_SAVE`) multi-aspect smoke passes on allowlisted test/dev Android packages (`dev.nxnative.android.test.peanuts`, `dev.nxnative.android.peanutsdev`, never release builds), inspect screenshots and logcat, pull SHA-256-verified `.seed`/`.keys` artifacts, and record verified `[[device_reports]]` in `compat.toml`.
  - **`.pnk` / `.mnmf` Release Studio**: export deterministic, zero-game-data `.pnk` kits and `.mnmf` content mod archives, compute granular impact diffs (`meta < play < content < shaders < code`), sign with Ed25519 keys in the OS keychain, and verify 3-tier trust (`official`, `trusted_creator`, `local_unsigned`) with `kit.cert` delegation.
- **Portable Cheat Format (`.mncf` / `.mncp`)**: one `mncf/1` file per game across versions and hosts, separate guest memory and code address spaces, byte patterns instead of fixed addresses, `expect` checks before every write, typed player values (`arm64-imm/1`), groups, presets, update manifests, and Ed25519 signatures, backed by MIT-licensed reader/writer/converter libraries in Python, Java, C, and Rust.
- **Recompilation Pipeline**: local workflow orchestration across `engines`, `connect-engine`, `doctor`, `build-importer`, `probe`, `ingest`, `survey`, `pack`, `port-update`, `diagnose`, and 7-stage `next` guidance using the player's local dumps, keys, and firmware without reading or storing key contents.
- **CLI & stdio MCP (`mistel`)**: scriptable command-line interface and local stdio JSON-RPC 2.0 MCP server (`mistel mcp`) exposing safe read-only dump inspection, verification, diffing, display planning, content preview, unsigned project export, allowlisted lab smoke runs, and recompilation commands with zero private-key or release-package access.

## Architecture at a Glance

```text
+----------------------------------+    +----------------------------------+
|   app/native (mistel-app)        |    |     app/cli (mistel / mistel-cli)  |
|   GPUI Player & Studio Workbench |    |     CLI + stdio MCP Server       |
+----------------+-----------------+    +----------------+-----------------+
                 |                                       |
                 v                                       |
+----------------------------------+                     |
|   app/runtime (mistel-runtime)   |                     |
|   Paths, Settings, ADB, Updater, |                     |
|   Toolchain, Engines             |                     |
+----------------+-----------------+                     |
                 |                                       |
                 +-------------------+-------------------+
                                     |
                                     v
+--------------------------------------------------------------------------+
|                         app/core (mistel-core)                           |
|  .mncf / .mncp engine, Project Hub, patch-ops, content-patch,            |
|  display-plan, lab, recomp pipeline, signing/trust, JSON tool registry   |
+-------------------+----------------------------------+-------------------+
                    |                                  |
                    v                                  v
+----------------------------------+    +----------------------------------+
|   targets/peanuts (pnk-rust)     |    |   format/ (mncf/1, MIT)          |
|   pnk/1 verifier & pnk-crates    |    |   Spec, conformance, Rust/C/       |
|   (GPL-3.0-only)                 |    |   Java/Python libraries          |
+----------------------------------+    +----------------------------------+

Transitional frontend in app/: app/src-tauri (mistel-tauri-legacy) + app/ui (Svelte 5)
```

## Repository Structure

| Part | Folder | What it does | Status | License |
|---|---|---|---|---|
| Documentation | [`mistel-docs/`](mistel-docs/) | Architecture, desktop Player & Studio guides, Projects Workbench, formats, recompilation pipeline, CLI/MCP, signing keys, and roadmap | Active | GPL-3.0-only |
| Mistel Native Cheat Format (`.mncf`) | [`format/`](format/) | Portable `mncf/1` spec, packs (`.mncp`), conformance suite, and reader/writer/converter libraries in Python, Java, C, and Rust | Spec [`mncf/1`](format/spec/mncf-1.md) (draft); libraries v1 | MIT |
| Target Adapters (`.pnk`) | [`targets/`](targets/) | Runtime-specific target specs and verifiers kept separate from `format/`. [`targets/peanuts/`](targets/peanuts/) holds `pnk/1`, `pnk-rust` (over `pnk-format`, `pnk-profile`, `pnk-patchops` from [pnk-crates](https://github.com/davdxpx/pnk-crates), plus `pnk-content` and `pnk-readers`), `pnk-java`, and conformance tests | Draft `pnk/1`, 3-tier trust + `kit.cert`, conformance suite | GPL-3.0-only |
| Native GPUI Desktop App | [`app/native/`](app/native/) | `mistel-app`: native Windows/Linux GPUI workbench (Player Mode, Studio Mode, Projects Workbench, Cheat Editor, Tools, Devices, Settings) | Active ([app/README.md](app/README.md)) | GPL-3.0-only |
| OS Runtime | [`app/runtime/`](app/runtime/) | `mistel-runtime`: Tauri-free runtime for paths, settings, ADB devices, managed toolchains, engines, and native updates | Active ([app/README.md](app/README.md)) | GPL-3.0-only |
| App Core | [`app/core/`](app/core/) | `mistel-core`: shared Rust domain engine for `.mncf`, `.pnk`/`.mnmf` targets, content patches, display planning, recomp workflows, and agent tools | Active ([app/core/README.md](app/core/README.md)) | GPL-3.0-only |
| CLI & MCP Server | [`app/cli/`](app/cli/) | `mistel` CLI (Cargo package `mistel-cli`): command-line tool and local stdio JSON-RPC MCP server (`mistel mcp`) | Active ([app/cli/README.md](app/cli/README.md)) | GPL-3.0-only |
| Legacy Desktop Shell | [`app/src-tauri/`](app/src-tauri/), [`app/ui/`](app/ui/) | `mistel-tauri-legacy` (binary `mistel-tauri`): Tauri 2 + Svelte 5 desktop shell retained during the cutover to `mistel-app` and current installer builds | Transitional ([app/README.md](app/README.md)) | GPL-3.0-only |
| Python Authoring Tools | [`tools/`](tools/) | Python `mistel` CLI for `.mncf` authors: check, convert, pattern, port, sign, pack, release, and update-check | [Version 1](tools/README.md) | GPL-3.0-only |
| Muninn | [`muninn/`](muninn/) | Analysis: memory scans, pointer paths, call traces, and watchpoints for cheats, signatures, and adapters | [Planned](muninn/README.md) | GPL-3.0-only |
| Adapters | [`adapters/`](adapters/) | Engine-level findings shared across games on the same engine (Unreal Engine 4.23+ first) | [Planned](adapters/README.md) | GPL-3.0-only |
| SDK | [`sdk/`](sdk/) | Helper code in C for companions and code mods: hooks, launcher mailbox, and safety guards | [Planned](sdk/README.md) | GPL-3.0-only |
| Lab | [`lab/`](lab/) | Android handheld test loop specification (Device Lab smoke runs currently live in `app/`) | [Integrated in `app/`](lab/README.md) | GPL-3.0-only |

## Quickstart (Build from Source)

Prerequisites: Rust toolchain (1.92+ for workspace crates; 1.100+ for `mistel-app` on Windows or Linux).

Run the native GPUI desktop workbench:

```bash
cd app
cargo run -p mistel-app
```

Build release binaries for `mistel-app` and `mistel` (package `mistel-cli`):

```bash
cd app
cargo build --release --locked -p mistel-app
cargo build --release --locked -p mistel-cli
```

Run the CLI or start the local stdio MCP server:

```bash
cd app
cargo run --locked -p mistel-cli -- --help
cargo run --locked -p mistel-cli -- mcp
```

See [app/README.md](app/README.md) for workspace checks, transitional Tauri/Svelte build instructions, and prebuilt installer details.

## Documentation

- [Documentation Index](mistel-docs/README.md)
- [Vision and Scope](mistel-docs/00-overview/vision-and-scope.md)
- [Architecture Overview](mistel-docs/01-architecture/overview.md)
- [Player and Studio](mistel-docs/02-desktop-app/player-and-studio.md)
- [Projects Workbench](mistel-docs/02-desktop-app/projects-workbench.md)
- [Formats and Kits Overview](mistel-docs/03-formats-and-kits/formats-overview.md)
- [Recompilation Pipeline](mistel-docs/04-recompilation/pipeline.md)
- [CLI Reference](mistel-docs/05-cli-and-mcp/cli.md)
- [MCP Server Reference](mistel-docs/05-cli-and-mcp/mcp.md)
- [Signing Keys](mistel-docs/06-security-and-signing/keys.md) and [Trust List (`keys.toml`)](mistel-docs/06-security-and-signing/keys.toml)
- [Roadmap and Milestones](mistel-docs/07-roadmap/milestones.md)

## What Mistel Never Does

- No game files, keys, firmware, or anything extracted from a game in this repository or in any issue. Mistel works on the dump folder that a player made from their own console and keeps extracted outputs there.
- Nothing that asks for keys or explains how to obtain games.
- No cheats or kits for real games in this repository. Signed packs and kits are published separately; an emulator or runtime only loads what the player brings.

## Used By

- **[Peanuts Native](https://github.com/igawa6/peanuts-native)**, since version 0.1.10, using the Java `.mncf` library from [`format/lib/java/`](format/lib/java/). For each cheat file a player adds, it keeps check data and re-locates and verifies original bytes after a game update before any cheat writes.

Other projects are welcome to read `.mncf` too. That is why [`format/`](format/) and its reader libraries are MIT.

## License

Two licenses, by folder:

- [`format/`](format/): the `.mncf` specification and its reader/converter libraries under the [MIT License](format/LICENSE), so any emulator or port can read `.mncf` files regardless of its own license.
- [`app/`](app/), [`targets/`](targets/), [`tools/`](tools/), and everything else: the [GNU General Public License v3.0](LICENSE) (`GPL-3.0-only`).

## Contributing and Security

Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request (and [AGENTS.md](AGENTS.md) for automated tool rules). [SECURITY.md](SECURITY.md) explains how to privately report vulnerabilities such as parser crashes, bypasses, or signature verification issues.
