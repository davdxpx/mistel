# Glossary

Concise reference for file formats, manifests, specifications, and workbench concepts used across Mistel.

## Formats and archives

- **`.mncf` (`mncf/1`)**: Mistel Native Cheat Format. A UTF-8 TOML 1.0 cheat file describing cheats for one game across multiple builds and runtimes, with separate guest-memory and native-code address spaces, byte patterns, `expect` byte checks, typed player values, presets, extensions, and optional Ed25519 signatures. Defined in [`format/spec/mncf-1.md`](../../format/spec/mncf-1.md).
- **`.mncp`**: Mistel Native Cheat Pack. A ZIP archive bundling one or more `.mncf` files with a pack manifest and optional Ed25519 signature for distribution and library scanning.
- **`.pnk` (`pnk/1`)**: Peanuts Native Kit. A deterministic ZIP archive (with uncompressed `kit.toml` at offset `0` and optional uncompressed `kit.sig` second) containing runtime profiles, `patch-ops/1` operations, anchors, layered shader tables, prewarm seeds, `pnk-display/1` screen-fill rules, `mistel-content-patch/1` recipes, and `compat.toml`. Defined in [`targets/peanuts/spec/pnk-1.md`](../../targets/peanuts/spec/pnk-1.md).
- **`.mnmf` (`mnmf/1`)**: Mistel Native Mod Format. A runtime-agnostic ZIP archive (uncompressed `mod.toml` at offset `0`, `files.tsv` second with per-entry SHA-256 and `expect` labels, followed by `content/` entries) for distributing declarative content mods without target-specific `profile/` or `shaders/` payloads.

## Manifests and schemas

- **`mistel.toml` (`mistel-project/1`)**: The universal, runtime-agnostic project manifest for a Mistel Studio project workspace. Declares game metadata, known `[builds]`, upfront `[capabilities]`, and per-target sections such as `[targets.peanuts]` and `[targets.mnmf]`.
- **`kit.toml` (`pnk/1`)**: The root manifest of a `.pnk` kit archive (and legacy project manifest). Stores kit identity, `[abi]` requirements (`core_api`, `min_app`, `profile_schema`, `shader_chain`, optional `engine_baseline` and `engine_holds`), `[game]`, `[builds]`, `[capabilities]`, and canonical per-module SHA-256 digests (`[modules]`).
- **`compat.toml` (`pnk-compat/1`)**: Compatibility matrix and device-report document inside a project or kit. Records `[overall]` status and confidence, `[features]` support grades, `[[device_reports]]` telemetry (device, SoC, GPU, driver, FPS, thermals, RAM drift), and `[[known_issues]]`.
- **`kit.cert` (`pnk-cert/1`)**: An offline root-signed delegation certificate binding a subject Ed25519 public key to a delegation role (`official_catalog`, `trusted_ci`, or `maintainer`), optional Title ID scope, and validity window (`valid_from` to `expires_at`), enabling 3-tier trust without exposing root keys.
- **`patch-ops/1` (`profile/patches.toml`)**: Declarative typed binary patch specification with a closed vocabulary of 11 operations (`nop`, `ret_const`, `mov_imm`, `fmov_const`, `branch_skip`, `fps_interval`, `fps_step`, `aspect_float`, `drs_bound`, `obs_anchor`, `engine_rule`) plus capability-gated `[[raw_cut]]` entries, all verified via `expect` bytes and compiled on device into `profile.bin`.
- **`pnk-runtime/1` (`profile/runtime.toml`)**: Typed runtime configuration specifying `[engine]` family/preset, `[memory]` mode (`standard`, `large_pool`, `sparse_heavy`) and pool sizes, `[policies.*]` subsystem tuning, `[driver_overrides.<backend>]`, and tracked `[legacy_env]` escapes.
- **`pnk-display/1` (`display/screen.toml`)**: Parameterized Native Screen Fill contract defining supported aspect bounds, Hor+/Vert+ base handheld and docked resolutions, camera FOV behavior, movie placement (`aspect_fit`), safe-area UI re-anchoring, and shader replay rules.
- **`mistel-content-patch/1` (`content/*.toml`)**: Declarative, conflict-free structured content recipe format applied on device against the player's own RomFS files (`MSBT`, `BYML`, `SARC`/`Yaz0`, `JSON`, `INI`, and related formats) with feature flags (`when`), deterministic layering, and `expect_sha256` fail-safe checks.

## Workbench and runtime concepts

- **`DM_SAVE`**: Environment variable read by Peanuts Native test/developer builds (`files/env-<title_id>.txt`) and desktop test targets to redirect saves to an isolated directory (`files/saves-mistel/<title_id>` on Android), keeping the player's primary save untouched during smoke tests and cheat runs.
- **Player Mode**: The streamlined desktop app mode showing **Library**, **Packs & Kits**, and **Devices** (plus **Settings**), focused on checking cheat fit, inspecting packs, and pushing verified cheats to test devices.
- **Studio Mode**: The full desktop workbench mode adding **Projects** (the 3-pane kit/recomp IDE), **Cheat Editor**, and **Tools** (Convert, Port, Release, Verify) alongside **Library** and **Devices**.
