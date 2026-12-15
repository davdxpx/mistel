# Mistel v2 Milestones

Roadmap and delivery status for Mistel v2 across the desktop workbench, CLI, format libraries, and runtime ecosystem.

## Milestone overview

| Milestone | Scope | Status |
|---|---|---|
| **M0: Foundation & Kit Ecosystem** | `mncf/1` spec + readers, `pnk/1` spec + Rust/Java readers & conformance, `mistel-core` universal project/targets/recomp/lab/content/display, `kit.cert` PKI, and `mistel` CLI (`mistel-cli`) + MCP | Done on `dev` |
| **M1: Native GPUI Workbench Shell & Motion** | `mistel-runtime` Tauri-free OS layer, `mistel-app` GPUI 0.3 app, 40/60 setup assistant with morph transition, Player/Studio modes, dual themes, Motion system, collapsible rail, resizable panes, `Ctrl+K` grouped palette | Done on `dev` |
| **M2: Projects Workbench & Live Studio** | Project Hub + New Project wizard (Game Files with multi-version updates, Empty Project, Decrypted Dump), Live File Watcher + line-numbered code editor (`Ctrl+S`, blinking caret, scrollbars), Profile/Patches/Display/Content/Lab tabs, Release Studio toggle, Live Console Drawer (`Ctrl+J`), drag-to-reorder Editor tabs | Done on `dev` |
| **M3: `mistel` CLI Overhaul & Docs Sync** | ExponetDB-style CLI ergonomics, cohesive command grouping, clean human tables alongside `--json`, streamlined `recomp` / `lab` / `kit` workflows, restructured `mistel-docs/`, and binary naming (`mistel` + `mistel-app`) | Done on `dev` |
| **M4: Native Releases & Legacy Retirement** | Native `mistel-app` packaging (`app/packaging/`), loopback single-instance file handoff + open-tabs persistence, startup update check + live progress + installer launch, CI workflows (`.github/workflows/checks.yml`, `app-release.yml`) switched to GPUI, and version `0.3.0` (`mistel-tauri-legacy` / `app/ui` deletion pending maintainer sign-off) | Ready on `dev` |
| **M5: New Targets, Muninn, Adapters & SDK** | Enable `pc-native` and additional static recompilation targets, plus build out [`muninn/`](../../muninn/), [`adapters/`](../../adapters/), and [`sdk/`](../../sdk/) | Future (post-0.3.0) |

## Completed on `dev` (M0 to M4)

- **Universal core and CLI**: [`app/core/`](../../app/core/) (`mistel-core`) and [`app/cli/`](../../app/cli/) (package `mistel-cli`, binary `mistel` and `mistel mcp`) implement `mistel-project/1`, `pnk/1`, `mnmf/1`, `patch-ops/1`, `pnk-runtime/1`, `pnk-display/1`, `mistel-content-patch/1`, `kit.cert` 3-tier delegation, allowlisted `DM_SAVE` Device Lab automation, and the 7-stage `recomp` pipeline.
- **Native GPUI desktop workbench**: [`app/runtime/`](../../app/runtime/) and [`app/native/`](../../app/native/) (`mistel-app`) deliver the standalone GPU-accelerated desktop app without WebView2 or WebKitGTK runtime dependencies, single-instance `.mncf`/`.mncp`/`.pnk` file handoff, open-tabs persistence, and offline-signed HTTPS update verification and installer launch.
- **Native packaging and CI workflows**: [`app/packaging/`](../../app/packaging/), [`.github/workflows/checks.yml`](../../.github/workflows/checks.yml), and [`.github/workflows/app-release.yml`](../../.github/workflows/app-release.yml) package native Windows NSIS setups/portable zips and Linux `.deb`/tarball archives alongside `mistel` CLI bundles for `app-v0.3.0`.

## Next after M4 (M5)

- Implement additional target adapters beyond `peanuts` (such as `pc-native` and static recompilation backends).
- Build [`muninn/`](../../muninn/) for live memory scanning, pointer paths, call traces, watchpoints, and signature generation.
- Build [`adapters/`](../../adapters/) (starting with Unreal Engine) and [`sdk/`](../../sdk/) C mod/companion guards and mailboxes.
