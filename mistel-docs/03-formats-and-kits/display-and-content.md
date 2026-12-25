# Display Adaptation and Content Patching

Mistel replaces brittle pre-patched RomFS dumps and hardcoded hex aspect ratios with two declarative, runtime-parameterized formats: `pnk-display/1` for **Native Screen Fill** and `mistel-content-patch/1` for **conflict-free content patching**.

## Native Screen Fill (`pnk-display/1`)

Handhelds, phones, tablets, and desktops span ratios from `1:1` and `4:3` to `16:10`, `19.5:9`, `20:9`, and `21:9`, often with display cutouts or rounded corners. Instead of shipping fixed resolution overrides per device, `display/screen.toml` (`format = "pnk-display/1"`) defines adaptation rules against the runtime's live display contract (`screen_width_px`, `screen_height_px`, `display_aspect`, `aspect_scale_x`, `aspect_scale_y`, `safe_insets`, `user_mode`).

### Key sections of `display/screen.toml`

- **`[support]`**: Declares `min_aspect`, `max_aspect`, supported `modes` (such as `"native_fill"`, `"16:9"`, `"21:9"`, `"16:10"`, `"4:3"`), `grade` (`"full"`, `"3d_only"`, `"pillarbox_ui"`), and `respect_safe_insets`. Aspect ratios outside `[min_aspect .. max_aspect]` clamp cleanly or fall back to `16:9` when configured.
- **`[resolution]`**: Defines `strategy` (`"hor_plus_vert_plus"`), reference `base_handheld` (`[1280, 720]`) and `base_docked` (`[1920, 1080]`), pixel `align` (such as `8`), and optional `anchor` (for example `"game.display.set_res"`).
- **`[camera]`**: Controls `wider_fov_mode` (typically `"maintain_y_fov"` for Hor+), `taller_fov_mode` (typically `"maintain_x_fov"` for Vert+), `unconstrain_aspect`, and cutscene `movies` placement (`"aspect_fit"` or `"cover"`).
- **`[ui]` and engine layout rules**: Configures `mode = "reanchor"`, `safe_area_margin_pct`, and optional engine-specific rules (`display/ui_ue.toml`, `display/ui_blyt.toml`, `display/ui_unity.toml`).
- **`[[replay_rules]]`**: Optional vertex-shader hash rules (`vs_hashes`, `action = "cover"`) for fullscreen backdrops.

### Evaluating plans in Mistel

Both the **Display** tab in Projects Workbench and `mistel display plan` evaluate `display/screen.toml` against:

- `--aspect <ratio>` (`20:9`, `16:10`, `19.5:9`, `4:3`, `1:1`, or decimal)
- `--mode handheld|docked`
- `--insets l,t,r,b` (normalized Android display cutout insets in `0.0..=0.25`)
- `--panes <panes.json>` or `--blyt <file.bflyt|archive.szs!layout.bflyt>` to re-anchor 16:9 UI design panes or Nintendo `FLYT` layouts

## Declarative Content Patching (`mistel-content-patch/1`)

Instead of distributing modified binary game assets, kits (`content/*.toml`) and standalone mods (`.mnmf`) ship `mistel-content-patch/1` TOML recipes applied on device against the player's own untouched local files.

### Supported formats and containers

Implemented in [`app/core/src/content_patch.rs`](../../app/core/src/content_patch.rs) (and specified in [`targets/peanuts/spec/pnk-1.md`](../../targets/peanuts/spec/pnk-1.md)):

- **`MSBT`** (`MsgStdBn`, little-endian and big-endian UTF-16/UTF-8 text tables)
- **`BYML`** (`BY` / `YB` versions 2 to 7 binary YAML containers)
- **`SARC` / `Yaz0`** (`SFAT`/`SFNT` containers with transparent `Yaz0` decompression and repacking, addressed as `<archive.szs>!<member>`)
- **`JSON`** (structured merge/path patching)
- **`INI` / `ue_ini`** (section/key patching)

### Deterministic layering and conflict isolation

Recipes evaluate in strict, reproducible layer order:

1. **Kit `display/` layer**: UI layout and safe-area recipes from the `.pnk` kit.
2. **Kit `content/` layer**: Integration recipes from the `.pnk` kit (gated by `when` feature flags such as `feature:peanuts_online` and preferred locale).
3. **Standalone `.mnmf` mods**: Enabled user mods in user load order.

Safety rules enforced by the engine:

- **`expect_format` and `expect_sha256` guards**: Before patching a target file, the recipe verifies expected format and SHA-256 (when declared). If a check fails, only that patch disables itself with a diagnostic instead of corrupting the file.
- **Conflict detection**: `content preview` reports exact key diffs, touched entries, and conflicting writes across stacked recipes without mutating any file on disk.
- **Atomic non-destructive apply**: `mistel content apply --input <orig> --output <overlay-out>` writes atomically to a separate overlay file and refuses to overwrite `--input`.

## Mod Kit Alignment (`pnk-mod/1`)

Data-only mod kits reuse `mistel-content-patch/1` instead of introducing a second patch format. A mod kit adds a `mod.toml` (`format = "pnk-mod/1"`) manifest declaring:

- `port_level`: minimum app port capability level (`>= 1`).
- `romfs_only = true`: hard policy lock. Paths under `exefs:`, `sdcard:`, `exefs/`, `exefs_patches/`, `skyline/`, `..`, or with `.nro`, `.nso`, `.ips`, `.ips32`, or `.pchtxt` extensions are rejected for both `mod.toml` and `layer = "mod"` recipes.
- `target_build_ids`: optional list of 16 to 64 hex Build IDs.
- `coop_compat`: `cosmetic_only`, `affects_gameplay`, or `requires_same_mod`. Peanuts Local computes `DM_COOP_MODS` via FNV-1a 64-bit over sorted UTF-16 canonical lines (`r\t<path>\t<sha256>`, `a<i>\t<path>\t<sha256>`, `v\t<variant>\t-`).
- `.port/port.tsv`: records `port`, `version`, `port_level`, `recipe_sha256`, optional `previous_version` for rollback, and per-file `romfs_path`, `source_archive`, and `sha256` entries.
