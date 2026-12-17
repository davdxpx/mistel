# Formats and Kits Overview

Mistel separates universal cheat files, runtime-agnostic project manifests, Peanuts Native kit packages, and standalone content mod archives so every layer stays minimal, verifiable, and free of copyrighted game data.

## Format comparison

| Format / File | Format Version | Extension | License | Purpose |
|---|---|---|---|---|
| Cheat file | `mncf/1` | `.mncf` | MIT (`format/`) | Portable per-game cheats across builds, emulators, compatibility layers, and recompilations |
| Cheat pack | `mncp/1` (`pack.toml`) | `.mncp` | MIT (`format/`) | Signed or unsigned ZIP bundle of `.mncf` files with SHA-256 entry manifest |
| Project manifest | `mistel-project/1` | `mistel.toml` | GPL-3.0-only (`app/`) | Universal Studio workspace manifest targeting `.pnk`, `.mnmf`, or future runtimes |
| Peanuts Native Kit | `pnk/1` | `.pnk` | GPL-3.0-only (`targets/peanuts/`) | Self-contained modular runtime kit for Peanuts Native (profile, patches, shaders, seeds, display, content, compat) |
| Mod archive | `mnmf/1` | `.mnmf` | GPL-3.0-only (`app/`) | Runtime-agnostic declarative content mod archive (`mod.toml`, `files.tsv`, `content/`) |
| Compatibility report | `pnk-compat/1` | `compat.toml` | GPL-3.0-only (`targets/peanuts/`) | Compatibility summary, feature grades, device telemetry reports, and known issues |

Full format specifications live in:

- [`format/spec/mncf-1.md`](../../format/spec/mncf-1.md) for `.mncf` and `.mncp`
- [`targets/peanuts/spec/pnk-1.md`](../../targets/peanuts/spec/pnk-1.md) and [`targets/peanuts/`](../../targets/peanuts/) for `.pnk`, `compat.toml`, `patch-ops/1`, `pnk-runtime/1`, `pnk-display/1`, and `mistel-content-patch/1`

## `.mncf` and `.mncp`

An `.mncf` file is UTF-8 TOML 1.0 (LF-only, no BOM, `format = "mncf/1"` first) defining:

- `[game]` (`platform`, `id`, optional `name`) and `[builds."<ver>"]` module identities (NSO build IDs on Switch, `sha256:` digests on other platforms).
- `[[cheat]]` entries separating **guest memory** writes from **code** patches, using byte patterns (`find`), per-build offsets, pointer paths, and mandatory `expect` byte verification before writing.
- Typed player values (ranges, steps, choices, bit flags), run modes (`on`, frozen, once, action on buttons, timed, monitor), presets, `extensions`, `i18n`, `[update]`, `[[changes]]`, and optional Ed25519 signature lines (`# mncf-signature:`).

An `.mncp` pack wraps one or more `.mncf` files in a deterministic ZIP with a manifest recording each file's SHA-256 and optional pack signature.

## `mistel.toml` (`mistel-project/1`)

A `mistel.toml` file is the source manifest of a Mistel Studio project workspace. It keeps project definitions runtime-agnostic while declaring per-target configuration:

```toml
format = "mistel-project/1"
id = "peanuts/0100000000abc000"
title_id = "0100000000ABC000"
name = "Example Quest"
version = "1.0.0"

[game]
platform = "switch"
program_id = "0100000000ABC000"
engine = "ue4"

[builds."1.0.0"]
main = "A1B2C3D4E5F6071899AABBCCDDEEFF00"
status = "supported"

[capabilities]
runtime_tuning = true
typed_patches = true
raw_code_cuts = false
content_recipes = true
native_screen_fill = true
custom_readers = false
anchors = true

[targets.peanuts]
core_api = 2
min_app = "0.3.0"
profile_schema = 8
shader_chain = 2
engine_baseline = 4

[targets.mnmf]
kinds = ["msbt", "json"]
```

Legacy `kit.toml` (`pnk/1`) folders remain readable across `mistel-core` and Studio Mode.

## `.pnk` (`pnk/1`)

A `.pnk` archive is a strict ZIP container (Store `0` or Deflate `8` only; max `64 MiB` archive, `256 MiB` unpacked, `16 MiB` per manifest/TSV, `4096` entries; zero forbidden game/key extensions):

1. `kit.toml` MUST be the first entry, stored uncompressed (`method 0`) at byte offset `0`.
2. `kit.sig` (when present) MUST be the second entry, stored uncompressed (`method 0`), containing Ed25519 signature lines over `SHA-256(kit.toml)` (plus optional inline `kit.cert`).
3. `compat.toml` SHOULD be third.
4. Recognized payload directories: `profile/` (`game.tsv`, `runtime.toml`, `patches.toml`, `anchors.toml`), `shaders/` (`base/` and per-build `builds/<build_id>/` using `base`, `base+<dir>`, or `standalone:<dir>` resolution), `seeds/` (`index.toml` and `.seed`), `display/` (`screen.toml`, `ui_ue.toml`, `ui_blyt.toml`, `ui_unity.toml`), `presets/`, `ux/`, `content/`, `mods/`, and `readers/`.

### On-screen controller layouts (`ux/controls.pnc`)

A kit can bring the Peanuts app's on-screen controller layouts for its game in `ux/controls.pnc`, a Peanuts controller file (`peanuts-controls`, version 2, a ZIP with `controls.json` and `skins/<folder>/`). It holds only `games.<title ID>` of the kit's game: `layout` is the default layout and `presets` the other layouts, each with its `name`, plus the skin they use (`games.<title ID>.settings.skin`). It has nothing for other games, no settings for all games, no designs and no editor picture. The app reads every `ux/*.pnc` and offers these layouts on the game's page. The `ux` module has impact `play`, so a changed layout needs no rebuild.

A player exports a `.pnc` in Peanuts (Settings, Controls, Export). `mistel kit controls add <project-dir> <file.pnc>` takes from it the layouts of the project's game (its own layout and its named layouts, else the layout for all games) and its skin; `list`, `rename`, `default` and `remove` keep the list. Every `ux/*.pnc` is checked on export with the app's limits: 64 MB a file, 96 MB unpacked, 1024 entries, 4 MB for `controls.json`, 8 MB a picture, 16 skins, no entry name that leaves the file, a version 2 file at most (a later revision reads), title IDs of 16 hexadecimal digits, layouts with screens and names of their own, at most 33 layouts, and no skin that no layout uses. Studio shows the layouts in the project inspector and adds a file from there.

Every module present in `[modules]` stores a canonical SHA-256 digest computed over its sorted `<file_sha256_lower_hex>  <path>\n` lines and an update impact class (`meta < play < content < shaders < code`, plus optional `code_sha256`).

## `.mnmf` (`mnmf/1`)

An `.mnmf` archive packages standalone content mods without runtime-specific `profile/` or `shaders/` payloads:

1. `mod.toml` first (uncompressed, `format = "mnmf/1"`).
2. `files.tsv` second (uncompressed, tab-separated `path`, `sha256`, `expect` format label).
3. `content/` entries (recipes matching layer `""` or `"mod"`) and optional `compat.toml`.

`.mnmf` exports are always unsigned and verified automatically on export.

## `compat.toml` (`pnk-compat/1`)

`compat.toml` documents verified compatibility inside a project, `.pnk`, or `.mnmf`:

- `[overall]`: `status` (`perfect`, `playable`, `ingame`, `menus`, `boots`, `broken`), `confidence` (`device-verified`, `community-tested`, `experimental`), `tested_versions`, `recommended_version`, and `summary`.
- `[features]`: graded support for `native_screen_fill`, `fps_60`, `audio`, `saves`, `dual_screen_companion`, and `online_local`.
- `[[device_reports]]`: hardware/driver evidence (`device`, `soc`, `gpu`, `driver`, `game_version`, `kit_version`, `app_version`, `status`, `fps_avg`, `fps_p1`, `screen_shape`, `tested_on`, `notes`, plus optional thermal/power/frame-time/RAM drift fields).
- `[[known_issues]]`: `id`, `severity` (`blocker`, `major`, `minor`, `cosmetic`), `drivers`, `summary`, and `workaround`.
