# The Peanuts Native Kit Format, version 1

Version line: `format = "pnk/1"`. File extension: `.pnk`. Status: **draft**. Until it is marked final, the format can still change.

## 1. Purpose

A `.pnk` file (Peanuts Native Kit) is a self-contained, modular package that tells a runtime how to build, tune, display, integrate, and run one Switch game natively on Android or another compatible host.

It replaces flat positional profile tables with typed manifests, independent per-module digests, layered multi-version shader tables, typed patch operations, declarative content recipes, named game anchors, and parameterized native screen fill.

A runtime that opens a `.pnk` file knows from the container itself:

- which game and which game builds the kit covers,
- which runtime ABI and unified shader chain version it requires,
- which capabilities the kit requests (and which require explicit trust or opt-in),
- whether every module matches its declared SHA-256 digest and who signed the manifest,
- how to resolve shader tables, typed patches, anchors, content recipes, and display rules for the player's own dumped build.

A `.pnk` file contains zero copyrighted game code, firmware, keys, or extracted game assets. Everything operates on the player's own dump on the device.

## 2. Conventions

- The key words MUST, MUST NOT, SHOULD, SHOULD NOT, and MAY are used as in RFC 2119.
- A **reader** is a program that parses and verifies a `.pnk` archive. A **runtime** is a program that prepares and runs a game using a `.pnk` archive.
- All text files in a `.pnk` (`kit.toml`, `kit.sig`, `compat.toml`, `profile/patches.toml`, `profile/anchors.toml`, `display/*.toml`, `content/*.toml`, `*.tsv`) MUST be UTF-8 without a byte order mark, with LF (`0x0A`) line endings only. Any CR (`0x0D`) byte in a manifest or TOML document MUST be refused.
- Every TOML file follows [TOML 1.0](https://toml.io/en/v1.0.0) with `format` as its first key, no TOML date or time values (calendar dates are strings in `"YYYY-MM-DD"` format), and at most 128 levels of nesting (the document root is level 0).
- **Hexadecimal digests** (`sha256`) are 64 lower-case ASCII hexadecimal digits. **Build IDs** are 1 to 64 ASCII hexadecimal digits (matched without regard to case). **Title IDs** (`title_id`, `program_id`) are 16 ASCII hexadecimal digits.
- **Byte strings** are pairs of hexadecimal digits separated by single ASCII spaces (`"1F 20 03 D5"`), or compact even-length hex pairs where explicitly noted. **Byte patterns** follow `mncf/1`: at least 4 bytes, using `??` for wildcards, and neither starting nor ending with `??`.
- An **id** is lower-case ASCII letters, digits, and `-`, starting with a lower-case ASCII letter.

## 3. Container layout

A `.pnk` file is a standard ZIP archive (PKWARE APPNOTE 6.3.10) designed so a reader can inspect the manifest, signature, and compatibility summary from the start of the file without unpacking the archive.

1. `kit.toml` MUST be the first entry in the archive, stored uncompressed (`method 0`), with its local file header at byte offset `0`.
2. `kit.sig`, when present, MUST be the second entry in the archive, stored uncompressed (`method 0`).
3. `compat.toml`, when present, SHOULD be the third entry in the archive, stored uncompressed (`method 0`) or deflated (`method 8`).
4. All other entries MUST use Store (`method 0`) or Deflate (`method 8`). (Zstandard `method 93` is reserved for a future revision; a reader that supports only `0` and `8` MUST refuse unsupported methods cleanly.)
5. Encrypted entries (flag bit 0, patched data flag bit 5, or strong encryption flag bit 6), multi-disk archives, overlapping entry byte ranges, and ZIP extraction versions above 6.3 (`63`) MUST be refused.
6. Duplicate entry names (excluding directory entries ending in `/`) MUST be refused.
7. Path rules for every entry name:
   - UTF-8 encoded, non-empty, at most 512 bytes.
   - Forward slashes (`/`) only; backslashes (`\`), leading `/`, trailing `/` on non-directory entries, empty segments (`//`), `.`, and `..` MUST be refused.
   - Control characters (`< 0x20`, including NUL, `\r`, `\n`) and `0x7F` MUST be refused.
8. Default size limits (readers MAY allow higher bounds only through explicit configuration):
   - Maximum compressed `.pnk` archive size: **64 MiB** (67,108,864 bytes).
   - Maximum total unpacked bytes across all entries: **256 MiB** (268,435,456 bytes).
   - Maximum unpacked size for any single manifest, TOML, signature, or TSV file: **16 MiB** (16,777,216 bytes).
   - Maximum entry count: **4096** non-directory entries.

### Directory layout

Every directory except `kit.toml` and `profile/` is optional.

```text
<title_id>.pnk (ZIP)
├── kit.toml                  # Required: format, identity, ABI, builds, capabilities, modules
├── kit.sig                   # Optional: Ed25519 signature lines over SHA-256(kit.toml)
├── compat.toml               # Recommended: compatibility matrix, device reports, known issues
├── profile/                  # Required: core runtime and build profile data
│   ├── game.tsv              # Memory layout, heap, flags, engine metadata
│   ├── patches.toml          # Typed patch-ops/1 operations (and gated raw cuts)
│   └── anchors.toml          # Optional: named game anchors for mods and companions
├── shaders/                  # Optional: layered multi-version shader and PSO tables
│   ├── base/                 # Shared tables across game versions
│   │   ├── shader_map.tsv
│   │   ├── shader_facts.tsv
│   │   ├── shader_pairs.tsv
│   │   ├── pso_pairs.tsv
│   │   ├── shader_files.tsv
│   │   ├── vk_delta.tsv
│   │   ├── pso_manifest.tsv
│   │   ├── shader_edits.bin          # Optional: non-empty binary shader edit rules
│   │   ├── shader_edits_optional.bin # Optional: non-empty optional binary shader edit rules
│   │   └── shader_first.tsv          # Optional: LF-only hex shader keys prioritized at startup
│   └── builds/               # Per-version delta or standalone shader/PSO tables
│       └── <build_id>/
├── seeds/                    # Optional: per-GPU/driver pipeline prewarm seeds
│   ├── index.toml            # Maps driver family / GPU vendor / Vulkan version to .seed files
│   └── *.seed
├── display/                  # Optional: parameterized native screen-fill rules
│   ├── screen.toml           # Window sizing, camera projection, movie fit, safe areas
│   ├── ui_ue.toml            # Unreal Engine UMG re-anchoring rules
│   ├── ui_blyt.toml          # Nintendo BLYT/BFAN pane anchor rules
│   └── ui_unity.toml         # Unity CanvasScaler rules
├── presets/                  # Optional: curated device and play-mode presets
│   └── presets.toml
├── ux/                       # Optional: player experience bundle
│   ├── controls.pnc          # Peanuts on-screen controller layouts for this game (every *.pnc is read)
│   ├── cheats/*.mncf
│   ├── companion.toml
│   └── saves.toml
├── content/                  # Optional: declarative zero-game-data integration recipes
│   └── *.toml
├── mods/                     # Optional: game-specific mod compatibility metadata
│   ├── mod_ports.tsv
│   └── catalog.toml
└── readers/                  # Optional: declarative archive/container reader specs
    └── *.toml
```

Recognized module names in `[modules]` are: `profile`, `shaders`, `seeds`, `display`, `presets`, `ux`, `content`, `compat`, `mods`, and `readers`.

## 4. Manifest schema (`kit.toml`)

`kit.toml` is UTF-8 TOML 1.0 with LF line endings and `format = "pnk/1"` as its first key.

```toml
format = "pnk/1"
id = "peanuts/0100000000abc000"
title_id = "0100000000ABC000"
name = "Example Quest"
version = "1.4.2"
released = "2026-12-15"
authors = ["someone"]
license = "MIT"
source = "https://example.org/kits/example-quest"
summary = "Native profile, prewarm seeds, and 20:9 native screen fill."

[abi]
core_api = 2
min_app = "0.3.0"
profile_schema = 8
shader_chain = 2
engine_baseline = 4

[game]
program_id = "0100000000ABC000"
engine = "ue4"
category = "action"
romfs_marker = "Example/Content/Paks/Example-Switch.pak"

[builds."1.0.2"]
main = "A1B2C3D4E5F6071899AABBCCDDEEFF00"
sdk = "11223344556677889900AABBCCDDEEFF"
status = "verified"
shaders = "base+builds/A1B2C3D4E5F6071899AABBCCDDEEFF00"
seeds = "seeds/index.toml"

[builds."1.0.1"]
main = "00FFEEDDCCBBAA998877665544332211"
status = "supported"
shaders = "base+builds/00FFEEDDCCBBAA998877665544332211"

[builds."1.0.0"]
main = "99887766554433221100FFEEDDCCBBAA"
status = "supported"
shaders = "standalone:builds/99887766554433221100FFEEDDCCBBAA"

[capabilities]
runtime_tuning = true
typed_patches = true
raw_code_cuts = false
content_recipes = true
native_screen_fill = true
custom_readers = false
anchors = true

[modules]
profile = { sha256 = "0000000000000000000000000000000000000000000000000000000000000000", impact = "code" }
compat  = { sha256 = "1111111111111111111111111111111111111111111111111111111111111111", impact = "meta" }
```

### 4.1 Top-level keys

| Key | Type | Required | Meaning |
|---|---|---|---|
| `format` | string | yes | Must be `"pnk/1"`, the first key of `kit.toml` |
| `id` | string | yes | Canonical kit identifier, `"<namespace>/<title_id_lower>"` |
| `title_id` | string | yes | 16 hexadecimal digits |
| `name` | string | yes | Human-readable game/kit title |
| `version` | string | yes | Kit version string |
| `released` | string | no | Release date as `"YYYY-MM-DD"` |
| `authors` | array of strings | no | Kit authors |
| `license` | string | no | SPDX identifier or license string |
| `source` | string | no | Source repository or homepage URL |
| `summary` | string | no | Short summary shown to players |
| `signers` | array of strings | no | Optional 32-byte Ed25519 public keys in standard base64 (as in `mncf/1`) |
| `abi` | table | yes | Loader and shader ABI requirements |
| `game` | table | yes | Target game metadata |
| `builds` | table | no | Map of game version keys to build descriptors |
| `capabilities` | table | yes | Declared capability flags |
| `modules` | table | yes | Canonical SHA-256 digests and update impacts per module |

### 4.2 `[abi]` and `[game]`

`[abi]` requires:

- `core_api`: positive integer (minimum kit loader ABI).
- `min_app`: non-empty string (minimum host application version).
- `profile_schema`: positive integer (on-device `profile.bin` compiler schema).
- `shader_chain`: positive integer (unified shader chain version).

Optional Core v2 baseline fields in `[abi]`:

- `engine_baseline`: optional positive integer (monotonic Core behavior epoch pinned across runtime and packer subsystems within the host app epoch window `[F .. E]`). The Peanuts app 0.3 has `F = 0` and `E = 4`; a kit above `E` gets only the gates up to `E`.
- `engine_holds`: optional array of `{ gate = "...", reason = "..." }` tables pinning specific gates while staying on an updated `engine_baseline`.
- `needs`: optional list of up to 32 unique feature names (`[a-z0-9]` segments joined by `.`, `-`, or `_`, max 64 bytes) required from the host runtime. Active 0.3.0+ feature names include `nvn2.mesh`, `nvn2.dlss`, `kit.code_word`, `kit.ram_saver`, `arch.arm32`, and `kit.guest_vulkan` (see `catalog/features.tsv` in `peanuts-kits`).

`[game]` requires:

- `program_id`: 16 hexadecimal digits (matching `title_id` without regard to case).
- `engine`: one of `"nintendo"`, `"ue4"`, `"ue5"`, `"unity"`, `"custom"`, or `"unknown"`.
- `category`: optional string.
- `romfs_marker`: optional relative path string used to verify a matching dump.

### 4.3 `[builds."<ver>"]`

Each entry in `[builds]` maps a version label (`"1.0.2"`) to:

- `main` (required): hexadecimal build ID of the `main` NSO module.
- `sdk` (optional): hexadecimal build ID of the `sdk` module.
- `status` (required): one of `"verified"`, `"supported"`, `"experimental"`, or `"untested"`.
- `shaders` (optional, default `"base"`): shader resolution mode (section 5).
- `seeds` (optional): relative archive path to a seed index (for example `"seeds/index.toml"`).

### 4.4 `[capabilities]`

All seven boolean capability flags SHOULD be declared explicitly (default `false` when omitted):

- `runtime_tuning`: memory pools, environment flags, presets.
- `typed_patches`: `patch-ops/1` typed operations in `profile/patches.toml`.
- `raw_code_cuts`: `[[raw_cut]]` arbitrary machine-code cuts in `profile/patches.toml`.
- `content_recipes`: declarative recipes in `content/*.toml`.
- `native_screen_fill`: rules in `display/`.
- `custom_readers`: container specs in `readers/`.
- `anchors`: named anchors in `profile/anchors.toml`.

Readers MUST enforce `[capabilities]` strictly against the archive payload:

- If `typed_patches` is `false`, any `[[op]]` or `[[patch]]` in `profile/patches.toml` MUST cause the loader to reject the kit.
- If `raw_code_cuts` is `false`, any `[[raw_cut]]` in `profile/patches.toml` MUST cause the loader to reject the kit.
- If `anchors` is `false`, `profile/anchors.toml` MUST NOT contain any `[[anchor]]`.
- If `content_recipes` is `false`, `content/` MUST NOT be present.
- If `native_screen_fill` is `false`, `display/` MUST NOT be present.
- If `custom_readers` is `false`, `readers/` MUST NOT be present.

### 4.5 `[modules]` and canonical per-module verification

`[modules]` maps each present module name (`profile`, `shaders`, `seeds`, `display`, `presets`, `ux`, `content`, `compat`, `mods`, `readers`) to an inline table:

- `sha256`: 64 lower-case hexadecimal digits.
- `impact`: one of `"meta"`, `"play"`, `"content"`, `"shaders"`, `"code"`.
- `code_sha256` (optional): 64 lower-case hexadecimal digits. The digest of the part of the module whose change needs the rewriter. For `display` it covers the `[resolution]` and `[camera]` tables of `display/screen.toml` in canonical form (keys sorted, typed values; comments, spacing and key order do not count); for `profile` (when `profile/runtime.toml` is present) it covers `profile/patches.toml` and `profile/game.tsv` so policy-only edits stay `play`. Readers that do not know the key ignore it. A malformed value is a `schema:modules.code_sha256` error.

How a module's canonical SHA-256 digest is computed:

1. Collect all non-directory entries belonging to the module:
   - For `"compat"`: the single entry `"compat.toml"`.
   - For any other module `<name>`: all entries whose path starts with `"<name>/"`.
2. Sort the entries lexicographically by their UTF-8 archive path (raw byte order).
3. Build a canonical byte stream by concatenating, for each sorted entry:
   `<file_sha256_lower_hex>  <path>\n`
   (64 lower-case hex digits of the unpacked entry's SHA-256, two ASCII spaces `0x20 0x20`, the UTF-8 archive path, and a single LF `0x0A`).
4. Compute the SHA-256 digest of that byte stream.

Verification rules:

- `profile` MUST be present in `[modules]`.
- Every non-directory archive entry other than `kit.toml` and `kit.sig` MUST belong to a recognized module, and that module MUST be listed in `[modules]`. Unlisted module files MUST be rejected so unsigned payloads cannot be injected into a signed kit.
- Every module listed in `[modules]` MUST have at least one matching entry in the archive, and its computed canonical SHA-256 MUST equal `sha256`. Any mismatch MUST fail loading.

## 5. Layered multi-version shader and build resolution

Minor Switch game updates commonly share 85% to 99% of their shaders while adding or shifting a small set of entries. `.pnk` avoids duplicating shared tables across builds by separating `shaders/base/` from per-build directories under `shaders/builds/<build_id>/`.

The `shaders` field in `[builds."<ver>"]` uses one of three forms:

1. `"base"`: use only files under `shaders/base/`.
2. `"base+<dir>"`: load `shaders/base/` first, then overlay and merge files from `shaders/<dir>/` (typically `"base+builds/<build_id>"`). `<dir>` MUST be a safe relative path without `.` or `..` segments, and MUST NOT be `"base"`.
3. `"standalone:<dir>"`: load only files from `shaders/<dir>/` (typically `"standalone:builds/<build_id>"`), ignoring `shaders/base/`. Used when a major engine update recompiles all shaders.

### Build matching and fallback

1. The runtime reads the `main` build ID of the player's dump and matches it (without regard to case, or as a prefix of at least 16 hexadecimal digits matching Switch NSO build ID conventions) against `[builds."<ver>"].main`.
2. If a build matches, the runtime resolves its `shaders` mode (`base`, `base+<dir>`, or `standalone:<dir>`), selects the matching `seeds` index if set, and applies build-scoped patches.
3. If no `[builds."<ver>"]` entry matches the player's build ID, the runtime enters **unlisted fallback**: it selects `shaders/base/` (if present) for content-hash shader matching, verifies pattern-based patches and `expect` checks directly against the player's modules, and reports the build as unlisted rather than verified.

## 6. Compatibility report (`compat.toml`, `pnk-compat/1`)

When present, `compat.toml` MUST start with `format = "pnk-compat/1"`.

```toml
format = "pnk-compat/1"

[overall]
status = "playable"
confidence = "device-verified"
tested_versions = ["1.0.2", "1.0.1"]
recommended_version = "1.0.2"
summary = "Runs at a steady 60 fps on Turnip. Full 20:9 screen fill."

[features]
native_screen_fill = "full"
fps_60 = "stable"
audio = "clean"
saves = "working"
dual_screen_companion = "supported"
online_local = "supported"

[[device_reports]]
device = "Handheld Device A"
soc = "SoC Example 1"
gpu = "Adreno 740"
driver = "Turnip 25.x"
game_version = "1.0.2"
kit_version = "1.4.2"
app_version = "0.3.0"
status = "playable"
fps_avg = 59.8
fps_p1 = 54.2
screen_shape = "20:9"
tested_on = "2026-12-14"
notes = "Minimal shader stutter with prewarm seeds."

[[known_issues]]
id = "shadow-water-qcom"
severity = "minor"
drivers = ["qualcomm"]
summary = "Water reflections flicker briefly on stock drivers."
workaround = "Switch to Turnip or select the Safe Shadows preset."
```

### Status and feature vocabularies

`[[device_reports]]` accepts `device`, `soc`, `gpu`, `driver`, `game_version`, `kit_version`, `app_version`, `status`, `fps_avg`, `fps_p1`, `screen_shape`, `tested_on`, `notes`, plus optional Core v2 efficiency telemetry fields (`temp_c_avg`, `temp_c_peak`, `power_w_avg`, `cpu_frame_ms`, `gpu_frame_ms`, `ram_peak_mb`, `ram_drift_mb_per_min`, `render_passes_avg`).

- `[overall].status` and `[[device_reports]].status`: `perfect | playable | ingame | menus | boots | broken`.
- `[overall].confidence`: `device-verified | community-tested | experimental`.
- `[features].native_screen_fill`: `full | 3d-only | pillarbox-ui | none`.
- `[features].fps_60`: `native | stable | partial | unsupported`.
- `[features].audio`: `clean | minor-glitches | broken`.
- `[features].saves`: `working | partial | broken`.
- `[features].dual_screen_companion`: `supported | community | none`.
- `[features].online_local`: `supported | local-only | none`.
- `[[known_issues]].severity`: `blocker | major | minor | cosmetic`.

### 6.1 Typed runtime config (`profile/runtime.toml`, `pnk-runtime/1`)

When `capabilities.runtime_tuning = true`, `profile/runtime.toml` MAY replace flat `profile/game.tsv` environment flags with `format = "pnk-runtime/1"`:

- `[engine]`: required `family` (`"sead"`, `"nintendo_sead"`, `"unity_2018"`, `"unity_2020"`, `"unity_modern"`, `"ue3"`, `"ue4"`, `"ue5"`, `"monolith"`, `"re_engine"`, `"ktgl"`, `"game_freak"`, `"platinum"`, `"dotnet_monogame"`, `"guest_vk_spirv"`, `"custom"`) and optional `preset` (for example `"sead_lean_v1"`).
- `[memory]`: optional 64-bit `mem_reserve`, `mem_alias`, `sys_resource`, `app_pool_bytes`, `heap_size_bytes` (supporting Switch 2 pools above 4 GiB), `stack_size_kb`, and `mem_mode` (`"standard" | "large_pool" | "sparse_heavy"`).
- `[policies.gpu]`, `[policies.nvn]`, `[policies.host]` (including `spin_budget_us`), `[policies.power]`: typed subsystem policies.
- `[display_defaults]`: optional display and device defaults, including `screen_mode`, `screen_mode_free`, `screen_mode_handheld`, `screen_mode_note`, `render_base`, and `ram_saver` (boolean, omitted when `false`; enables RAM saver by default on devices with 16 GiB RAM or less, gated by `kit.ram_saver`).
- `[metadata]`: optional identity and architecture metadata, including `arch` (`32` for AArch32 or `64` for AArch64; defaults to `64` and is omitted when `64`). Pure 32-bit kits declare `arch.arm32` in `[abi].needs`; hybrid titles with both 32-bit and 64-bit updates mark individual `build` rows with `arch=32` instead of gating the whole kit.
- `[driver_overrides.<backend>]`: per-GPU-family overrides for `"turnip"`, `"qualcomm_stock"`, `"mali_stock"`, `"mali_panvk"`, or `"xclipse"`.
- `[[driver_rules]]`: structured `when.features` predicates and multi-action `actions` (`driver`, `option`, `setting`).
- `[[options]]`: player toggles with `scope` (`"live" | "restart"`), optional `value`, `implies`, `needs`, and `group`.
- `[shader_hints]`: optional `fs_nan_zero`, `skip_layers`, `mesh_occlusion`, `mesh_prepass_cut`, and `mesh_vegetation_cut`.
- `[resolution_presets]`: optional `scene_scale_palette`, `scene_output`, `res_preset`, `res_preset_from`, and `scene_scale`.
- `[[romfs_substitute]]`: optional safe relative RomFS path substitutions.
- `[legacy_env]`: tracked L1 debt escape hatch only.

## 7. Typed patch operations (`profile/patches.toml`, `patch-ops/1`)

`profile/patches.toml` starts with `format = "patch-ops/1"`. Rather than carrying raw machine code, patches declare typed intents that the runtime's rewriter compiles and bounds-checks on the device into `profile.bin` (alongside `profile/game.tsv`).

Every operation specifies:

- `op`: one of the 14 typed operation names below (inside `[[op]]` or `[[patch]]`).
- `id` (optional): unique identifier within `patches.toml`.
- `module` (optional, default `"main"`): target module name (`main`, `sdk`, `subsdk0`..`subsdk9`).
- `build` (optional): build version key or build ID, or `builds` array.
- `site`: target location, either a non-negative offset integer (or `"0x..."` hex string) or an inline table `{ find = "<pattern>", offset = <i64>, section = "code" | "rodata" | "data" }`. (The `fps_step` operation may alternatively carry structured step fields.)
- `expect`: required non-empty hex byte string (for example `"68 12 00 B9"` or `"681200B9"`) checked against the original code bytes before writing. Any mismatch disables that patch with a diagnostic instead of patching blindly.
- `when` (optional): condition or feature guard such as `"fps:60"` or `"screen_fill:active"`.

### 7.1 Closed 14-operation vocabulary

| `op` | Required / specific parameters | Rewriter semantics and bounds |
|---|---|---|
| `nop` | `site`, `expect`, `count` (integer in `1..=8`) | Replaces `count` verified instructions with ARM64 `NOP` (`1F 20 03 D5`). |
| `ret_const` | `site`, `expect`, `value` (`i32`) | Emits `mov w0, #<imm>` and `ret` at a verified function entry or return block. |
| `mov_imm` | `site`, `expect`, `reg` (`w0`..`w28`), `value` (`i32`) | Replaces one verified instruction with a bounded integer constant load. |
| `fmov_const` | `site`, `expect`, `reg` (`s0`..`s31`), `value` (`f32`, finite) | Replaces one verified instruction with an `fmov` or literal-pool float load. |
| `branch_skip` | `site`, `expect`, `delta_insns` (integer in `-64..=64`, non-zero) | Replaces a verified branch with an in-function `b` skip within `delta_insns` instructions. |
| `fps_interval` | `site`, `expect`, `mode` (`"from_target_fps"`) | Wires a verified present-interval site to the runtime FPS setting. |
| `fps_step` | `steps` (non-empty array of structured step tables) or `step_kind` + `target_fps` | Lowers a structured dynamic frame-step plan through the rewriter's own frame-step compiler. |
| `aspect_float` | `site`, `expect`, `formula` (`"ratio" \| "inv_ratio" \| "width_px" \| "height_px"`) | Supplies the runtime `display_aspect`-derived value through the host aspect pool. |
| `drs_bound` | `site`, `expect`, `min_scale` (`f32`), `max_scale` (`f32`) | Clamps dynamic resolution scale bounds (`0.0 < min_scale <= max_scale <= 4.0`). |
| `obs_anchor` | `site`, `expect`, `name` (non-empty anchor name) | Registers a read-only observation site or named anchor; emits only the host's standard gate call. |
| `engine_rule` | `rule_name` (non-empty string), `expected_count` (non-negative integer, optional `site`/`expect`) | Enables a built-in rewriter rule (for example `"unity_tsb"` or `"ue_malloc"`). |
| `frame_step` | `site`, `expect`, `mode` (`"vsync_hold" \| "elapsed_clock" \| "interval_floor" \| "fixed_step"`), optional `target_fps` (`1..=240`), `hold_vsyncs`, `state_slot` | Installs a declarative vsync-based frame-step hook. |
| `code_word` | aligned `site`, `expect` (4..=64 bytes, multiple of 4), `replace` (matching hex length) | Applies a verified startup code-word patch transaction (`kit.code_word`). |
| `obs_action` | aligned `site`, `expect`, `action` (`"tls_float_scale" \| "array_clamp" \| "reg_float_scale" \| "mem_float_clamp"`), `reg`, optional `offset`, `count`, `stride`, `scale`, `min`, `max`, `anchor`, `load_adaptive` | Applies a generic, declarative option-bound observation action (float scaling via TLS copy or register, or array/memory float clamping). |

### 7.2 Gated raw code cuts (`[[raw_cut]]`)

When a game requires custom multi-instruction machine code that cannot be expressed in the 14 typed operations, `patches.toml` MAY contain `[[raw_cut]]` entries:

- `module` (optional, default `"main"`), `build` (optional), `site` (required), `expect` (required non-empty byte string), `bytes` (required non-empty byte string, multiple of 4 bytes on ARM64), `reason` (required non-empty explanation), `when` (optional).
- `kit.toml` MUST declare `capabilities.raw_code_cuts = true`. Any `[[raw_cut]]` in a kit where `capabilities.raw_code_cuts` is `false` MUST be rejected at load time.
- Execution is gated by the 3-tier trust model (section 8).

## 8. Signatures and 3-tier trust model (`kit.sig`)

`.pnk` reuses Mistel's Ed25519 cryptography (RFC 8032 with canonical curve point checks and `S < L`) and `mncf-keys/1` trust lists (`mncf-1.md` section 12).

### 8.1 `kit.sig` format

When present, `kit.sig` MUST be the second entry of the ZIP archive and stored uncompressed (`method 0`). It consists of one or more Mistel signature lines separated by LF:

```text
# mncf-signature: ed25519 21fe31dfa154a261 <88-char-base64-signature>
```

Each line signs the **32-byte raw SHA-256 digest of `kit.toml`** (exact byte contents of the `kit.toml` ZIP entry). Multiple signature lines are permitted to support key rotation (`carry-chain` handover). Every non-empty line in `kit.sig` MUST be a valid `# mncf-signature: ` line; an empty `kit.sig` or trailing garbage MUST make the signature `invalid`.

Signature evaluation follows `mncf/1` section 12:

- Any malformed `ed25519` line, or any line whose signature fails verification against its matching trusted or `signers` key, makes the result `invalid`.
- Else, any line whose key ID is in the revocation list (`[[revoked]]`) makes the result `revoked`.
- Else, any line verified by a trusted key makes the result `verified`.
- Else, `unknown-key` (or `unsigned` when `kit.sig` is absent).

A kit whose signature result is `invalid` or `revoked` MUST be rejected and MUST NOT be installed or executed.

### 8.2 The three trust tiers

A runtime configures two `mncf-keys/1` trust inputs: the built-in **official release keys** and the player's **local trusted creator keys**.

| Tier | Condition | Capability policy |
|---|---|---|
| `official` (Tier 1) | `kit.sig` verifies against an official release key (and is neither `invalid` nor `revoked`) | All declared capabilities allowed; silent granular updates permitted for `meta` and `play`. |
| `trusted_creator` (Tier 2) | `kit.sig` verifies against a key in the player's `mncf-keys/1` trust list (and not an official key) | All safe and typed capabilities allowed; `raw_code_cuts` allowed with a one-time notice naming the verified creator. |
| `local_unsigned` (Tier 3) | `kit.sig` is absent (`unsigned`) or signed only by an unrecognized key (`unknown-key`) | Green (`compat`, `shaders`, `seeds`, `presets`, `ux`, `content_recipes`, `native_screen_fill`) auto-allowed on confirm; Yellow (`runtime_tuning`, `typed_patches`, `anchors`) highlighted in Capability Sheet; Orange (`raw_code_cuts`) disabled by default and requires explicit user opt-in. |

## 9. Granular module updates

When comparing an installed `.pnk` against a newer candidate `.pnk` for the same game, the runtime diffs `[modules]` by module name and `sha256` digest (and compares `kit.toml` metadata fields such as `version` and `summary`).

Each module carries an `impact` class ordered strictly from lowest to highest rebuild cost:

```text
meta < play < content < shaders < code
```

Default impact mapping by module name (when computing diffs):

| Impact | Modules | On-device action |
|---|---|---|
| `meta` | `compat`, `kit.toml` metadata | Replace metadata only; no rebuild. |
| `play` | `profile` (runtime-only), `seeds`, `presets`, `ux` | Silently recompile `profile.bin` (`< 10 ms`) or swap seeds, presets, or layouts in place; zero code or shader rebuild. |
| `content` | `content`, `display` | Re-run fast Prepare-time RomFS/UI overlay pass only. |
| `shaders` | `shaders` | Re-run shader stage only; skip code rewrite. |
| `code` | `profile`, `mods`, `readers` | Re-run rewriter stage (`profile.bin`); explicit update prompt. |

The overall `UpdateImpact` of an update is the maximum impact across every module whose digest was added, removed, or changed, or `meta` if all modules match and only kit metadata changed (or `None` if identical).

A module whose `sha256` changed takes the higher of its old and new declared `impact`, raised to `code` when it declares `code_sha256` and that digest changed, or when only one of the two kits declares it (the change cannot be ruled out then). An added module that declares `code_sha256` is `code`. So a `display` module declared as `content` asks for an Update pack only when its `[resolution]` or `[camera]` tables changed; UI re-anchoring alone stays an overlay pass.

## 10. Named game anchors (`profile/anchors.toml`, `pnk-anchors/1`)

When `capabilities.anchors = true`, `profile/anchors.toml` starts with `format = "pnk-anchors/1"` and defines stable named anchors so `.mnmf` / `.mncf` mods and companions do not hardcode per-build offsets:

```toml
format = "pnk-anchors/1"

[[anchor]]
name = "game.text.lookup"
kind = "code_hook"
module = "main"
build = "A1B2C3D4E5F6071899AABBCCDDEEFF00"
site = "0x1B4D0"
expect = "E0 03 1F AA"
pattern = "E0 03 1F AA ?? ?? ?? 94 60 02 00 34"
abi = "x0=table_ptr, w19=entry_id"
summary = "Lookup site for localized text tables."
```

`kind` MUST be `"code_hook"`, `"data_ptr"`, or `"obs_gate"`.

## 11. Declarative content recipes (`content/*.toml`, `mistel-content-patch/1`)

When `capabilities.content_recipes = true`, files in `content/*.toml` start with `format = "mistel-content-patch/1"` and declare zero-game-data semantic edits applied on device against the player's own dump:

```toml
format = "mistel-content-patch/1"

[[patch]]
id = "platform-online-labels"
when = "feature:peanuts_online"
kind = "msbt"
target = "romfs:UI/Message/*/Common.szs!Common.msbt"
expect_format = "msbt"

[patch.entries]
"1042" = { en = "Online Service", de = "Online-Dienst" }
```

Supported `kind` values: `msbt`, `byml`, `aamp`, `bcsv`, `ue_locres`, `ue_ini`, `ue_umg`, `blyt`, `bfan`, `json`, `toml`, `yaml`.

For `kind = "byml"` recipes targeting `outer!inner` SARC/Yaz0 archives (such as `.pack.zs` with wildcard member patterns), `[[patch.scale_float]]` scales matching floating-point keys declaratively with optional `min`/`max` clamping, `expect`/`expect_min`/`expect_max` guards, and `inner_filter` globs.

Deterministic on-device merge order:
1. `.pnk` `display/` UI layout recipes.
2. `.pnk` `content/` integration recipes.
3. Enabled `.mnmf` mods in user load order.

If `expect_format` or `expect_sha256` fails on a target file, only that patch disables itself with a diagnostic.

## 12. Native screen fill (`display/screen.toml`, `pnk-display/1`)

When `capabilities.native_screen_fill = true`, `display/screen.toml` starts with `format = "pnk-display/1"` and parameterizes screen adaptation against the runtime display contract (`screen_width_px`, `screen_height_px`, `display_aspect`, `aspect_scale_x`, `aspect_scale_y`, `safe_insets`, `user_mode`). Kits MUST NOT hardcode fixed pixel ratios in place of runtime-parameterized rules.

```toml
format = "pnk-display/1"

[support]
min_aspect = 1.0
max_aspect = 2.4
modes = ["native_fill", "16:9", "21:9", "16:10", "4:3"]
grade = "full"
respect_safe_insets = true

[resolution]
strategy = "hor_plus_vert_plus"
base_handheld = [1280, 720]
base_docked = [1920, 1080]
align = 8
anchor = "game.display.set_res"

[camera]
wider_fov_mode = "maintain_y_fov"
taller_fov_mode = "maintain_x_fov"
unconstrain_aspect = true
movies = "aspect_fit"

[ui]
mode = "reanchor"
engine_rules = "display/ui_ue.toml"
safe_area_margin_pct = 1.5

[[replay_rules]]
name = "fullscreen-backdrops"
vs_hashes = ["0123456789abcdef"]
action = "cover"
```

Engine-specific Prepare-time UI rules live in `display/ui_ue.toml` (UE4/UE5 UMG), `display/ui_blyt.toml` (Nintendo `BLYT`/`BFAN`), or `display/ui_unity.toml` (Unity `CanvasScaler`).

## 13. Error codes

Readers report structured failures with stable category codes:

| Code prefix | Meaning |
|---|---|
| `zip` | Invalid ZIP container, unsupported compression method, encrypted entry, duplicate name, or `kit.toml` / `kit.sig` ordering violation |
| `size` | Archive, unpacked total, entry count, or single manifest/TSV exceeds budget |
| `path` | Disallowed entry path (traversal, backslash, leading slash, control characters, over 512 bytes) |
| `encoding` | Manifest or TOML is not valid UTF-8, starts with a BOM, or contains CR (`0x0D`) bytes |
| `toml` | Invalid TOML 1.0 syntax, date-time literal present, or nesting exceeds 128 levels |
| `format` | Missing or incorrect `format` key, or `format` is not the first key |
| `schema:...` | Missing required field or invalid field type/value |
| `signature` | Malformed `kit.sig` or signature verification failure (tampered manifest or wrong key) |
| `revoked` | `kit.sig` uses a key ID present in a revocation list |
| `digest` | Missing module entry, unlisted module file in archive, or SHA-256 mismatch against `[modules]` |
| `capability` | Payload contains operations or modules forbidden by `[capabilities]` |
| `policy:romfs_only` | A `pnk-mod/1` manifest, `.port/port.tsv`, or `layer = "mod"` recipe targets non-RomFS or executable code paths |

## 14. Mod Kit Alignment (`pnk-mod/1`)

Data-only mod kits reuse `mistel-content-patch/1` recipes and add `mod.toml` (`format = "pnk-mod/1"`). A `pnk-mod/1` manifest declares `id`, `name`, `version`, `title_id`, `port_level` (`>= 1`), `romfs_only = true` (mandatory), optional `target_build_ids`, `coop_compat` (`cosmetic_only`, `affects_gameplay`, or `requires_same_mod`), `recipes`, and optional `changelog`.

Installed mod ports track update and rollback state in `.port/port.tsv` (`port`, `version`, `port_level`, `recipe_sha256`, optional `previous_version`, and `file` rows). Every path in `mod.toml`, `.port/port.tsv`, and `layer = "mod"` recipes is locked to RomFS-only data files. Code paths (`exefs:`, `sdcard:`, `exefs/`, `exefs_patches/`, `skyline/`), code extensions (`.nro`, `.nso`, `.ips`, `.ips32`, `.pchtxt`), and traversal segments MUST be rejected with `policy:romfs_only`.
