# Device Lab and Save Isolation

The Device Lab (`mistel-core::lab`, `mistel-runtime::device`, and the **Lab** tab in Projects Workbench) automates pushing artifacts, running multi-aspect smoke tests, pulling prewarm seeds, and recording hardware compatibility reports on Android test builds and local desktop sandboxes.

## ADB discovery and managed Platform Tools

Mistel locates `adb` exclusively from Rust (`mistel-runtime::device`) without spawning console windows on Windows, checking in order:

1. Explicitly configured `adb_path` in `settings.json`
2. `MISTEL_ADB`
3. `ANDROID_HOME` and `ANDROID_SDK_ROOT` (`platform-tools/`)
4. Mistel's managed `<data-dir>/platform-tools/` directory
5. `PATH` and standard local Android SDK locations

If no `adb` binary is present, Mistel can download and extract the official Google Android Platform Tools archive directly into `<data-dir>/platform-tools/` (`app/runtime/src/device/install.rs`) with strict archive/unpacked size caps (`64 MiB` / `256 MiB`), path-traversal checks, and `adb version` verification.

USB and wireless ADB devices (`adb connect <host>:<port>`, `adb pair`, and `adb mdns services`) are discovered and inspected for manufacturer, model, Android version, and installed Peanuts Native packages.

## Strict package allowlist (never release builds)

Every Device Lab push, seed pull, and smoke run enforces a hard package allowlist:

- **Allowed Android targets**: Debuggable `dev.nxnative.android.test.peanuts` and `dev.nxnative.android.peanutsdev` (where `run-as` is permitted by Android).
- **Unconditionally refused**: `dev.nxnative.android.peanuts` (the player's release install) and any non-allowlisted package.
- **Desktop local targets**: Configured `desktop-local:<id>` sandboxes with isolated local save directories.

## `DM_SAVE` save isolation

Test and developer builds of Peanuts Native honor `DM_SAVE` inside `files/env-<title_id>.txt`:

1. Before launching a test or smoke run, Mistel backs up the target's existing `files/env-<title_id>.txt` in its local device state folder (`device/`).
2. Mistel copies the game's save to `files/saves-mistel/<title_id>` and writes a single `DM_SAVE` line pointing to that isolated copy while preserving unrelated environment lines.
3. Once the game is observed running, Peanuts refuses the start, or the launch timeout expires, Mistel restores the original `files/env-<title_id>.txt`. If restoration was interrupted, Mistel keeps the backup and restores it on the next device check.

The player's primary save inside Peanuts Native is never modified by Mistel smoke runs or cheat tests.

## Lab workflows (`push`, `smoke`, `pull-seeds`, `pull-logs`, `compat.toml`)

### `lab push`

`mistel lab push <artifact> --target <id> [--dry-run] [--json]` (or **Push Artifact** in the Lab tab):

- Verifies `.pnk`, `.mnmf`, or `.mncf` artifacts before transfer (and checks `.nup` payloads).
- Streams files into the device temporary folder via `adb exec-in` (avoiding shell redirection byte truncation on Windows), verifies SHA-256 on device, copies into the app sandbox via `run-as`, and reads back to confirm integrity.

### `lab smoke`

`mistel lab smoke --target <id> --title <title_id> [--aspect 16:9,20:9] [--seconds 20] [--out <dir>] [--diagnose] [--dry-run] [--json]` (or **Run Smoke** in the Lab tab):

- Launches the title under `DM_SAVE` isolation for each requested aspect ratio (`DM_VK_PICTURE_ASPECT`, duration `1..=120` seconds in CLI, `5..=300` seconds in UI smoke args).
- Captures per-aspect metrics (`fps_avg`, `fps_p1`, `temp_c_avg`, `missing_shaders`, `error_lines`), confirms `save_isolated` and `env_restored`, saves PNG screenshots displayed as inline thumbnails in the Lab tab, writes `smoke-<title>-<aspect>.log` when `--out` is passed, and optionally runs `recomp.diagnose` when `--diagnose` is set.

### `lab pull-seeds`

`mistel lab pull-seeds --target <id> --title <title_id> --out <dir> [--dry-run] [--json]` (or **Pull Seeds** in the Lab tab):

- Discovers `.seed` and `.keys` prewarm files for `<title_id>` on the target sandbox, pulls new or changed files into `<project-dir>/seeds/` (skipping identical existing files), and verifies SHA-256 digests on every pulled file.

### `lab pull-logs`

`mistel lab pull-logs --target <id> --out <dir> [--title <tid>] [--lines <N>] [--diagnose] [--dry-run] [--json]`:

- Pulls ADB logcat tail lines and Peanuts runtime logs from an allowlisted test target or desktop sandbox into `<dir>`, and optionally runs `recomp.diagnose` when `--diagnose` is passed.

### Recording to `compat.toml`

In the Projects **Lab** tab, **Record to compat.toml** pre-fills device label and measured `fps_avg` from the latest smoke run and appends a structured `[[device_reports]]` entry (`playable`, `in-game`, `boots`, `menu`, or `broken`, device, driver, FPS, and notes) into the project's `compat.toml`.
