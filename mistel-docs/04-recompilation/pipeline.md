# Recompilation Pipeline

Mistel's recompilation pipeline (`mistel-core::recomp` and `mistel recomp`) coordinates local engine checkouts, managed build tools, game container ingestion, ExeFS surveying, Android pack generation, update porting, and run-log diagnosis while keeping all keys, firmware, and extracted game binaries strictly outside shareable kit projects.

## Target engine registry

Target runtimes are registered as pluggable descriptors rather than hardcoded into the workbench:

- **`peanuts` (Peanuts Native, `.pnk`, supported)**: Switch AArch64 native compatibility runtime for Android handhelds, connecting to the upstream repository (`peanuts-native`, `dev` branch) or a local checkout folder.
- **`pc-native` (PC Native Recomp, `.pnk`, planned)**: Upcoming desktop native recompilation target sharing `mistel-project/1` workspaces.
- **Custom local checkouts**: Additional engines registered in `<config-dir>/recomp-env.toml`.

In the desktop **Projects** hub, preview placeholders for future desktop recomp targets (`N64Recomp`, `XenonRecomp`, and `Custom Local Engine`) appear as locked entries until their adapters are implemented.

## Managed toolchain provisioning

To avoid manual environment setup on Windows and Linux, [`app/runtime/src/toolchain.rs`](../../app/runtime/src/toolchain.rs) provisions an isolated toolchain inside `<data-dir>/toolchain/`:

1. Downloads `micromamba` from the official release archive.
2. Creates an isolated `conda-forge` environment (`python=3.14`, `spirv-tools`, `dotnet-runtime>=10,<11`, `fonttools`, `pip`, `git`, `cmake`, `ninja`, and MinGW-w64 UCRT GCC on Windows or a system C compiler and zlib on Unix).
3. Installs Python packer dependencies (`capstone`, `lz4`, `zbic`).
4. Builds static `zlib` (on Windows) and `nximport_cli`, connects `peanuts`, and records all resolved binary paths in `<config-dir>/recomp-env.toml`.

Run `mistel toolchain status` to inspect managed tool readiness or `mistel toolchain install [--engine <id>] [--dry-run]` to provision or repair the managed environment from the CLI.

## The 7-stage bringup guide (`recomp next`)

`mistel recomp next` (and the **Next Recommended** panel in the Projects Inspector) inspects `<config-dir>/recomp-env.toml`, `<work-dir>`, and `<project-dir>` on disk and reports the active stage:

1. **`01_env`**: Configure local `prod.keys`, target engine, `nximport_cli`, and Python tools (`recomp doctor`).
2. **`02_ingest`**: Ingest base `.nsp`/`.xci` plus updates/DLC into a local `.nup` container and extracted `exefs/` modules (`recomp ingest`).
3. **`03_survey`**: Run `insn_census.py`, `nso_syms.py`, and `loader_census.py` on extracted ExeFS modules (`recomp survey`).
4. **`04_pack`**: Build rewritten code and Vulkan shader library via `peanuts_build.py` (`recomp pack`).
5. **`05_device_run`**: Boot on an allowlisted test device (`dev.nxnative.android.test.peanuts`) with `DM_SAVE` isolation (`lab smoke`).
6. **`06_diagnose`**: Digest run logs and refine `profile/runtime.toml` and `profile/patches.toml` (`recomp diagnose`).
7. **`07_export_pnk`**: Scaffold and export a clean zero-game-data `.pnk` kit (`init` and `export peanuts`).

## `recomp` command reference

All commands accept `--json` for structured output and optional environment overrides (`--repo <dir>`, `--keys <file>`, `--firmware <path>`, `--python <bin>`, `--importer <bin>`). Key contents are never read, printed, or logged by Mistel.

| Command | Purpose |
|---|---|
| `recomp engines` | List registered target engines, official repositories, and local checkout status. |
| `recomp connect-engine [engine_id]` | Clone/pull the official repository or link `--local <dir>` (`--url`, `--branch`, `--dir`, `--no-activate`, `--dry-run`). |
| `recomp doctor` | Check readiness of the `peanuts` checkout, `prod.keys` (plus `title.keys` beside it), firmware, Python, `nximport_cli`, survey scripts, and `log_digest.py`. |
| `recomp build-importer` | Configure and build `nximport_cli` from `<peanuts_repo>/engine/peanuts/import` using CMake (`--build-dir`, `--dry-run`). |
| `recomp probe <input>...` | Probe `.nsp`, `.xci`, update, DLC, or `.nup` files via `nximport_cli` and group entries by base Title ID. |
| `recomp ingest <input>... -o <work-dir>` | Build a `.nup` container and extract newest `exefs/` modules (and optional `--fonts` from firmware) into `<work-dir>` (`--title`, `--dry-run`). |
| `recomp survey <work-or-exefs-dir>` | Run `insn_census.py`, `nso_syms.py`, and `loader_census.py` (with optional `--ref <exefs-dir>` SDK diff) and write `survey-summary.json` (`--dry-run`). |
| `recomp pack <input>...` | Run or plan `peanuts_build.py` to produce an Android pack (`--nup`, `--update`, `--any-version`, `--code-only`, `--dry-run`). |
| `recomp port-update --old <dir> --new <dir> --project <dir>` | Port `profile/patches.toml` offset sites across two ExeFS builds using `nso.py` and `nso_fnmap.py`, verify rules, and emit a `[builds]` TOML snippet (`--version`, `--dry-run`). |
| `recomp diagnose <log>` | Run `log_digest.py --json` on a run log, folder, or bug-report `.zip` (with optional `--logcat`, `--exit`, `--tail <N>`) and synthesize next fix recommendations. |
| `recomp next [<project-dir>]` | Evaluate disk state across all 7 stages and emit the exact next CLI command and MCP tool (`--work <work-dir>`). |
