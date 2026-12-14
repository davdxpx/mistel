# Mistel v2 Milestones

Roadmap and delivery status for Mistel v2 across the desktop workbench, CLI, format libraries, and runtime ecosystem.

## Milestone overview

| Milestone | Scope | Status |
|---|---|---|
| **M0: Foundation & Kit Ecosystem** | `mncf/1` spec + readers, `pnk/1` spec + Rust/Java readers & conformance, `mistel-core` universal project/targets/recomp/lab/content/display, `kit.cert` PKI, and `mistel` CLI (`mistel-cli`) + MCP | Done on `dev` |
| **M1: Native GPUI Workbench Shell & Motion** | `mistel-runtime` Tauri-free OS layer, `mistel-app` GPUI 0.3 app, 40/60 setup assistant with morph transition, Player/Studio modes, dual themes, Motion system, collapsible rail, resizable panes, `Ctrl+K` palette | Done on `dev` |
| **M2: Projects Workbench & Live Studio** | Project Hub + New Project wizard (Game Files, Empty Project, Decrypted Dump), Live File Watcher + editable buffer (`Ctrl+S`, conflict banner), Profile/Patches/Display/Content/Lab/Export tabs, Live Streaming Console Drawer (`Ctrl+J`), drag-to-reorder Editor tabs | Done on `dev` |
| **M3: `mistel` CLI Overhaul** | ExponetDB-style CLI ergonomics, cohesive command grouping, clean human tables alongside `--json`, and streamlined `recomp` / `lab` / `kit` workflows | Planned |
| **M4: Legacy Tauri Retirement & Native Releases** | Retire `app/src-tauri` (`mistel-tauri-legacy`) + `app/ui` (WebView2 / WebKitGTK), ship native `mistel-app` installers (`.exe`/`.msi`, `.deb`/`.rpm`/`.AppImage`), and wire signed in-app updater delivery | Planned |
| **M5: New Targets, Muninn, Adapters & SDK** | Enable `pc-native` and additional static recompilation targets, plus build out [`muninn/`](../../muninn/), [`adapters/`](../../adapters/), and [`sdk/`](../../sdk/) | Planned |

## Completed on `dev` (M0 to M2)

- **Universal core and CLI**: [`app/core/`](../../app/core/) (`mistel-core`) and [`app/cli/`](../../app/cli/) (package `mistel-cli`, binary `mistel` and `mistel mcp`) implement `mistel-project/1`, `pnk/1`, `mnmf/1`, `patch-ops/1`, `pnk-runtime/1`, `pnk-display/1`, `mistel-content-patch/1`, `kit.cert` 3-tier delegation, allowlisted `DM_SAVE` Device Lab automation, and the 7-stage `recomp` pipeline.
- **Native GPUI desktop workbench**: [`app/runtime/`](../../app/runtime/) and [`app/native/`](../../app/native/) (`mistel-app`) deliver the standalone GPU-accelerated desktop app without WebView2 or WebKitGTK runtime dependencies, covering Player Mode, Studio Mode, Cheat Editor, Tools, Devices, Settings, and the full 3-pane Projects Workbench.

## Upcoming milestones (M3 to M5)

### M3: `mistel` CLI overhaul

Refine `mistel` CLI command structure, help output, diagnostics, and terminal formatting (inspired by ExponetDB-style developer CLIs) while preserving `--json` machine output, strict exit codes, and all MCP safety guardrails.

### M4: Legacy Tauri retirement and native release packaging

Complete the transition away from [`app/src-tauri/`](../../app/src-tauri/) (`mistel-tauri-legacy`) and [`app/ui/`](../../app/ui/) once `mistel-app` covers release packaging, file-association single-instance handoff (`.mncf` / `.mncp`), CI release workflows, and offline-signed updater manifests.

### M5: Multi-target expansion, Muninn, Adapters, and SDK

- Implement additional target adapters beyond `peanuts` (such as `pc-native` and static recompilation backends currently listed as preview placeholders in the Project Hub).
- Build [`muninn/`](../../muninn/) for live memory scanning, pointer paths, call traces, watchpoints, and signature generation.
- Build [`adapters/`](../../adapters/) (starting with Unreal Engine) and [`sdk/`](../../sdk/) C mod/companion guards and mailboxes.
