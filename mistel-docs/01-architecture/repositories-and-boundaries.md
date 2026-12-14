# Repositories and Boundaries

Mistel enforces clear legal, security, and architectural boundaries across its directories and tools. Contributors and integrators should keep these boundaries intact in every change.

## Licensing split

Mistel uses two licenses separated strictly by directory:

| Directory | License | Reason |
|---|---|---|
| [`format/`](../../format/) | **MIT** ([`format/LICENSE`](../../format/LICENSE)) | Allows any emulator, native compatibility runtime, or recompilation project to embed the `mncf/1` spec, conformance suite, and C99/Rust/Java/Python readers regardless of its own license. |
| [`targets/`](../../targets/), [`app/`](../../app/), [`tools/`](../../tools/), [`muninn/`](../../muninn/), [`adapters/`](../../adapters/), [`sdk/`](../../sdk/), [`lab/`](../../lab/) | **GPL-3.0-only** ([`LICENSE`](../../LICENSE), [`targets/peanuts/LICENSE`](../../targets/peanuts/LICENSE)) | Keeps the workbench, CLI, MCP server, target verifiers (`pnk-rust`, `pnk-java`), and tooling copyleft. |

Rule enforced across the codebase:

- `format/` MUST NEVER depend on any crate, module, or file outside `format/`.
- GPL-3.0-only code in `app/` and `targets/` may depend on `format/` (MIT), never the reverse.

## Zero-game-data invariant

Mistel repositories, test suites, `.pnk` kits, `.mnmf` mods, and `.mncf` cheat files must never contain copyrighted game files, extracted assets, firmware, keys, or real-game cheats.

Enforced at two levels:

1. **Repository hygiene (`scripts/check-publish.sh` and [`CONTRIBUTING.md`](../../CONTRIBUTING.md))**: Rejects commits containing binary artifacts, game containers, keys, private local paths, LAN/ADB addresses, emails, or AI attribution trailers. Tests synthesize fake Title IDs, Build IDs, modules, and `.pnk`/`.mncf` payloads at runtime in temporary directories.
2. **Runtime and exporter guardrails (`mistel_core::project::is_forbidden_entry`)**: Unconditionally refuses project trees or archive exports containing `prod.keys`, `title.keys`, `dev.keys`, `main.npdm`, or files ending in `.nsp`, `.nsz`, `.xci`, `.xcz`, `.nca`, `.ncz`, `.nso`, `.nro`, `.nup`, `.keys`, `.key`, `.pem`, `.p12`, or `.minisign`.

## Private dump and key isolation

- **Read-only dump inspection**: `dump inspect`, `project.init`, `check-patches`, and Cheat Editor verification inspect a user's local dump folder (`exefs/` + `romfs/`) read-only and store per-machine dump links in Mistel's local config directory (`<config-dir>/dump-links.toml` or project link mappings), never inside the project's shareable directory.
- **Local recompilation workspaces**: `recomp ingest`, `recomp survey`, `recomp pack`, and `recomp_env` store `prod.keys` paths, firmware paths, `.nup` containers, and extracted ExeFS modules in `<work-dir>` and `<config-dir>/recomp-env.toml`. Key files are passed directly to `nximport_cli` or packer tools; Mistel never reads, prints, logs, or returns key contents.
- **Export destination boundary**: Exporters enforce `ensure_output_outside_project`, refusing to write `.pnk` or `.mnmf` archives inside the project source tree itself.

## Target adapter separation

- **Universal core vs target adapter**: `mistel-core` models universal projects (`mistel-project/1` in `mistel.toml`) and plugs in runtime-specific `TargetExporter` and `TargetVerifier` implementations through `TargetRegistry` (`peanuts` for `.pnk`, `mnmf` for `.mnmf`, `mncf` for `.mncf`).
- **Engine catalog**: `recomp` and `mistel-runtime::engines` manage target checkouts independently of the workbench so Peanuts Native (`peanuts`) is connected on demand and future targets (such as planned `pc-native` or desktop recomp backends) plug in without rewriting the workbench UI.

## Offline signing and OS keychain rules

- **OS keychain storage**: Desktop app signing keys store private seeds exclusively in the operating system credential store (Windows Credential Manager or Linux Secret Service) under the `mistel` service, while `keys.toml` in `<config-dir>` holds only public metadata (`key_id`, name, creation/revocation state).
- **Offline root keys**: Official root signing keys and `kit.cert` issuance keys remain offline outside any repository, CI secret, or issue tracker (see [keys.md](../06-security-and-signing/keys.md)).
- **Tool/MCP boundary**: `mistel-cli mcp` exposes only safe local inspection, verification, planning, unsigned export, and allowlisted Device Lab tools. Signing, `keygen`, keystore operations, `kit cert issue`, and release-build pushes (`dev.nxnative.android.peanuts`) are strictly excluded from MCP.
