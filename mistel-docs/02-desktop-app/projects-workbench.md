# Projects Workbench

The **Projects** screen in Studio Mode ([`app/native/src/screens/projects.rs`](../../app/native/src/screens/projects.rs)) is Mistel's 3-pane workbench for building, tuning, testing, and exporting `.pnk` game kits and `.mnmf` content mod archives.

## Project Hub and New Project wizard

When no project is open, **Projects** opens the **Project Hub**, showing:

- **Recent Projects**: Previously opened `mistel.toml` or `kit.toml` folders for one-click reopening.
- **Supported Target Runtimes**: Lists `Peanuts Native` (`Ready` or `Available`) alongside locked upcoming runtimes (`N64Recomp`, `XenonRecomp`, `Custom Local Engine`).
- **New Project**: Two-step modal wizard:
  1. **Choose Target Runtime**: Selects `Peanuts Native (.pnk)` (upcoming runtimes remain locked until ready).
  2. **Choose Source Mode**:
     - **Game Files (`.nsp`/`.xci`/`.nup`)**: Ingests local base/update containers into `<work-dir>`, extracts ExeFS, and initializes a clean project.
     - **Empty Project**: Scaffolds a minimal zero-game-data project with Title ID, game name, and default folders.
     - **Decrypted Dump**: Inspects an existing local decrypted dump folder (`exefs/` + `romfs/`) read-only, scaffolds `mistel.toml`, and stores the per-machine dump link outside the project folder.

## 3-Pane IDE and Live File Watcher

Once a project is open, the workbench switches to a 3-pane layout with a top action bar (`Live watch` toggle, **Survey**, **Build**, **Smoke**, **Export**, **Close**), a resizable left **FILES** explorer, a central tabbed editor/studio pane, and a resizable right **Project Inspector** (project summary, per-machine **Dump Link**, and the live 7-stage **Next Recommended** guide from `recomp next`).

### Live File Watcher and editable file buffer

- **Automatic change tracking**: While **Live watch** is active, Mistel monitors project files for external creations, modifications, and deletions, flagging changed entries with `MOD` in the tree and logging events to the **Live Changes** tab of the Console Drawer (`Ctrl+J`).
- **Editable buffer (`File` tab)**: UTF-8 text files up to `512 KiB` open directly in the built-in editor with line/byte counters, **Revert**, **Copy Path**, and atomic LF-normalized saves via **Save** or `Ctrl+S`. Opening an `.mncf` file also offers **Open in Cheat Editor**.
- **Clean reload vs. dirty conflict protection**: If the open file changes externally on disk while your buffer is clean, Mistel reloads the buffer automatically. If your buffer has unsaved edits (`Unsaved` badge), Mistel displays a **Disk Conflict** warning banner with **Reload from disk** and **Keep my edits** actions so work is never silently overwritten.
- **Live resync on save**: Saving `mistel.toml`, `kit.toml`, `profile/runtime.toml`, `profile/patches.toml`, or `display/screen.toml` automatically refreshes project metadata, patch checks, display plans, and export preflight status.

## Studio tabs

### Profile (`profile/runtime.toml`)

Edits `pnk-runtime/1` policies without hand-editing raw TOML:

- Loads `profile/runtime.toml` and displays `[engine]` family and preset, `app_pool_bytes`, `spin_budget_us`, and `engine_baseline`.
- Provides segmented controls for `[memory].mem_mode` (`Standard`, `Large Pool`, `Sparse Heavy`).
- **Save & Compile Profile** writes `runtime.toml` and compiles `profile.bin` to verify schema validity immediately.

### Patches Studio (`profile/patches.toml`)

Authors and verifies `patch-ops/1` rules:

- **Check patches.toml**: Validates syntax and capability rules, and checks every `expect` hex sequence against the linked dump's ExeFS modules, reporting counts for Typed Ops, Raw Cuts, Matched, Failed, and Dump Checked status.
- **Add Patch Op**: Inline builder supporting `nop`, `ret_const`, `mov_imm`, `branch_skip`, `fps_interval`, and `obs_anchor` with Rule ID, Module, Site Offset, Expect Hex Bytes, and optional note. Clicking **Append & Verify** writes the operation atomically and immediately re-runs dump verification.
- **Edit patches.toml**: Jumps directly to `profile/patches.toml` in the editable File tab.

### Display Viewport Canvas (`display/screen.toml`)

Interactive planner for `pnk-display/1` Native Screen Fill rules:

- Preset aspect chips (`16:9`, `19.5:9`, `20:9`, `21:9`, `16:10`, `4:3`, `1:1`) plus custom aspect text input.
- **Handheld** / **Docked** operation mode switcher and **Cutout Safe Insets** toggle.
- Live proportional preview canvas rendering the active frame, **Movie** placement rectangle (`aspect_fit` / `cover`), **HUD Safe Area** overlay when safe insets are enabled, and calculated output dimensions, FOV mode, camera scale (`x`, `y`), and clamping/16:9 fallback status.

### Content Patch Studio (`content/*.toml`)

Inspects local RomFS/archive assets and scaffolds `mistel-content-patch/1` recipes:

- **Inspect Content**: Reads `.msbt`, `.byml`/`.bgyml`, `.sarc`/`.szs` (including `<archive>!<inner>` paths), `.json`, and `.ini` files read-only.
- **New Recipe**: Builder selecting target layer (`kit_content`, `display`, `mod`), format kind (`msbt`, `byml`, `json`, `ini`), Recipe ID, Target File, Entry Key, and replacement value, writing clean TOML recipes under `content/`.

### 1-Click Device Lab (`Lab` tab)

Connects the project directly to allowlisted Android test/dev builds (`dev.nxnative.android.test.peanuts`, `dev.nxnative.android.peanutsdev`) or local desktop sandboxes:

1. **Discover Targets**: Scans connected USB/Wi-Fi ADB targets and local sandboxes.
2. **Push Artifact**: Verifies and stages a built `.pnk` or `.nup` artifact into the selected test sandbox.
3. **Run Smoke**: Launches a `DM_SAVE`-isolated smoke session across configured aspect ratios, collecting `fps_avg`, `fps_p1`, `temp_c_avg`, `missing_shaders`, `errors`, `env_restored` status, and rendering captured PNG **screenshot thumbnails** inline.
4. **Pull Seeds**: Pulls `.seed` / `.keys` prewarm files back into the project's `seeds/` directory with SHA-256 verification.
5. **Diagnose Logs**: Streams `recomp_diagnose` (`log_digest.py`) output into the Live Console Drawer and produces structured fix recommendations.
6. **Record to compat.toml**: Appends verified hardware telemetry (`Playable`, `In-Game`, `Boots`, `Menu`, `Broken`, device model, GPU driver, average FPS, notes) directly into `compat.toml`.

### Export & Release Studio (`Export` tab)

Bundles and verifies shareable archives with strict hygiene guarantees:

- **Target selector**: Switch between **Peanuts Kit (`.pnk`)** and **Mod Archive (`.mnmf`)**, with automatic default output path outside the project directory.
- **Signing & Certificate**: Select a non-revoked signing key from the OS keychain or **Unsigned export (local testing only)** for `.pnk` (`.mnmf` exports unsigned), and optionally attach a `kit.cert` delegation certificate.
- **Preflight Checks**: Verifies `Manifest & Zero-Game-Data Tree` (file count and unpacked size), `Declared Builds`, and `Output Outside Project Directory` before enabling export.
- **Dry-Run Preview & Export & Verify**: `Dry-Run Preview` builds and verifies the archive in memory without writing to disk; `Export & Verify` writes the deterministic archive, automatically runs post-export verification, displays the resolved **Trust Tier** (`official`, `trusted_creator`, `local_unsigned`), and offers a one-click jump to **Tools -> Verify**.
