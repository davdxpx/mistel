# Architecture Overview

Mistel v2 is organized as a layered Rust workspace paired with MIT-licensed format specifications, target adapters, and standalone Python authoring tools. The core principle is separation of concerns: runtime-agnostic formats sit apart from target-specific adapters, business logic sits in a UI-free core crate, OS and device side effects sit in a runtime crate, and the native GPUI desktop shell and CLI/MCP server share the exact same underlying operations.

## Repository components

| Component | Path | Responsibility | Status |
|---|---|---|---|
| Native desktop workbench | [`app/native/`](../../app/native/) | GPUI 0.3 desktop app (`mistel-app`) with 40/60 setup, Player/Studio modes, Projects 3-pane IDE, Cheat Editor, Tools, Devices, Settings, Motion system, and Live Console Drawer | Active on `dev` |
| OS runtime layer | [`app/runtime/`](../../app/runtime/) | Tauri-free OS integration (`mistel-runtime`): `AppPaths`, `settings.json`, trust/keychain wrappers, ADB discovery and managed `platform-tools`, managed `micromamba` toolchain, engine registry, and signed self-updater | Active on `dev` |
| Shared Rust engine | [`app/core/`](../../app/core/) | Pure logic (`mistel-core`): `.mncf`/`.mncp` library, editor, port, release, keystore, `mistel-project/1`, `pnk`/`mnmf` target registry, `kit_cert`, `content_patch`, `display_plan`, `lab`, `recomp`, and unified `agent` tool registry | Active on `dev` |
| CLI and MCP server | [`app/cli/`](../../app/cli/) | Standalone `mistel` CLI binary (Cargo package `mistel-cli`) exposing project, kit, content, display, lab, recomp, and local stdio JSON-RPC 2.0 MCP server (`mistel mcp`) | Active on `dev` |
| Legacy Tauri desktop shell | [`app/src-tauri/`](../../app/src-tauri/) and [`app/ui/`](../../app/ui/) | Tauri 2 + Svelte 5 + TypeScript desktop frontend (`mistel-tauri-legacy`, binary `mistel-tauri`) currently being superseded by `app/native` (`mistel-app`) on the road to native release packaging | Transitioning |
| Target adapters | [`targets/`](../../targets/) | Runtime-specific specifications and reference readers/conformances, starting with [`targets/peanuts/`](../../targets/peanuts/) (`pnk/1`, `pnk-rust`, `pnk-java`, `pnk-content`, `pnk-readers`, conformance suite) | Active (`peanuts`) |
| Universal cheat format | [`format/`](../../format/) | MIT-licensed `mncf/1` spec, guide, conformance suite, and dependency-free libraries in Python, Java, C99, and Rust | Version 1 (draft spec) |
| Authoring CLI (Python) | [`tools/`](../../tools/) | Standalone Python `mistel` CLI for `.mncf` checking, Atmosphère/IPS/IPSwitch conversion, pattern finding, porting, packing, and signing | Version 1 |
| Planned modules | [`muninn/`](../../muninn/), [`adapters/`](../../adapters/), [`sdk/`](../../sdk/), [`lab/`](../../lab/) | Memory/trace analysis (`muninn`), shared engine adapters (`adapters/unreal`), C mod/companion SDK (`sdk`), and standalone lab notes (`lab`, currently integrated inside `app/`) | Planned |

## System diagram

```text
+-------------------------------------------------------------------+
|  User & Automation Surfaces                                       |
|  - mistel-app (GPUI 0.3 Desktop App: Player & Studio Mode)        |
|  - mistel (Terminal CLI & --json Automation, crate mistel-cli)    |
|  - mistel mcp (Local Stdio JSON-RPC 2.0 MCP Server)               |
|  - mistel-tauri-legacy (app/src-tauri + app/ui, retiring)         |
+---------------------------------+---------------------------------+
                                  |
          +-----------------------+-----------------------+
          v                                               v
+-------------------------------+       +---------------------------+
| mistel-runtime (app/runtime)  |       | mistel-core (app/core)    |
| - AppPaths & settings.json    |       | - agent tool registry     |
| - Managed toolchain/ADB       +------>+ - project, targets, lab   |
| - Engine catalog & updater    |       | - recomp, content, display|
| - Keyring & device wrappers   |       | - library, port, release  |
+-------------------------------+       +-------------+-------------+
                                                      |
          +-------------------------------------------+
          |                                           |
          v                                           v
+-------------------------------+       +---------------------------+
| format/lib/rust (MIT)         |       | targets/peanuts/ (GPLv3)  |
| - mncf/1 parser, writer       |       | - pnk/1 verifier (pnk)    |
| - .mncp packs, Ed25519, zip   |       | - patch-ops, runtime,     |
| - Atmosphère/IPS converters   |       |   display, content, cert    |
+-------------------------------+       +---------------------------+
```

## End-to-end data flow

1. **Local inputs stay local**: A player or kit author starts from their own Switch containers (`.nsp`, `.xci`, `.nsz`, `.xcz`, `.nup`), local `prod.keys` and firmware, or an already-decrypted dump folder (`exefs/` + `romfs/`). Extracted files stay inside a local `<work-dir>` and are linked per machine outside any shareable project directory.
2. **Project initialization and survey**: `mistel init` or the **New Project** wizard inspects the dump read-only to scaffold a zero-game-data `mistel.toml` (`mistel-project/1`) workspace. `recomp survey` and `nximport_cli` inspect instructions, SDK symbols, and graphics loader patterns.
3. **Authoring in Studio Mode**: Authors tune `profile/runtime.toml` (`pnk-runtime/1`), write and verify `profile/patches.toml` (`patch-ops/1`) against linked ExeFS bytes, plan `display/screen.toml` (`pnk-display/1`) in the Display Viewport Canvas, and write `content/*.toml` (`mistel-content-patch/1`) recipes. Cheat authors edit `.mncf` files in the multi-tab Form/Source Cheat Editor or convert legacy formats in Tools.
4. **Device Lab validation**: Debuggable Android test/dev builds (`dev.nxnative.android.test.peanuts`, `dev.nxnative.android.peanutsdev`) or local desktop sandboxes receive staged builds, run multi-aspect `smoke` checks under `DM_SAVE` isolation, return `.seed` prewarm files and run logs for `recomp diagnose`, and append confirmed telemetry into `compat.toml`.
5. **Deterministic export, signing, and verification**: `mistel-core` exports deterministic `.pnk` or `.mnmf` archives, enforces the zero-game-data and size/path guardrails, optionally signs `.pnk` manifests offline or via the OS keychain (`kit.sig`, plus optional `kit.cert`), and runs immediate post-export verification before distribution.

## Design principles

- **Survive game updates**: Prefer byte patterns, named anchors (`pnk-anchors/1`), and `port-update` symbol/function mapping over brittle hardcoded addresses.
- **Fail safe**: Verify `expect` bytes and `expect_sha256` digests before applying cheats, typed patches, or content recipes. A single failed check disables only that rule with a clear reason.
- **Separate public projects from private dumps**: Projects contain only shareable TOML, TSV, recipes, and metadata; dumps, keys, firmware, and `.nup` files stay in isolated local directories.
- **Single source of core behavior**: Desktop UI, `mistel`, and `mistel mcp` execute the same `mistel-core` logic so CLI previews, MCP checks, and UI preflights agree.
