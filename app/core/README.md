# Mistel app core

The crate `mistel-core`: what Mistel does without a window or OS-specific runtime shell. `mistel-app` (via `mistel-runtime`), `mistel-cli`, and the transitional Tauri shell (`mistel-tauri-legacy` in `src-tauri`) call its plain functions, hand them a progress callback and a cancel flag for long runs, and share its serde types ([architecture overview](../../mistel-docs/01-architecture/overview.md)). Under the GNU General Public License v3.0 ([LICENSE](../../LICENSE)); it reads and writes `.mncf` files with the MIT library in [`format/lib/rust`](../../format/lib/rust/) and verifies `.pnk` kits with the GPL-3.0-only library in [`targets/peanuts/pnk-rust`](../../targets/peanuts/pnk-rust/).

| Module | What it does |
|---|---|
| `port` | Gives a file's cheats their places in a new build of the game, from the old and the new build's main module, as `mistel port` does |
| `release` | Makes a new version of an `.mncf` file: the version number, a change entry from the cheats added, removed and renamed, the signatures, and the check that runtimes take it; `update_check` says what runtimes and players make of a newer file |
| `keys` | Key files of `mistel keygen`, signing, signature checks and trust lists |
| `keystore` | The app's signing keys: made, listed, handed over to a new key (both sign while the change runs), exported as a public key, backed up encrypted, revoked (a hand-over to the revoked key ends). Secret keys only in the OS keychain (Windows Credential Manager, the Secret Service on Linux) behind the `SecretStore` trait, or in memory for tests |
| `pack` | Makes `.mncp` packs and their new versions, and signs their manifests; `pack_bytes` makes a version from bytes, without reading or writing files |
| `trust` | The public keys of other authors the player trusts, kept as a trust list of the spec (`mncf-keys/1`); reads keys from `.pub` files, trust lists and pasted base64, and refuses secret key files |
| `check` | Checks a file against the spec, and with code modules its patterns and `expect` |
| `library` | Scans folders for `.mncf` files and `.mncp` packs and dump folders for code modules, groups them by game and game version, and says for each cheat on each version whether it fits, needs a port, stays off or is not there. A rescan reads only what changed |
| `dump` | Inspects local Switch dump folders in read-only mode (Title ID, NSO0 Build IDs, RomFS summary) without reading keys |
| `content_patch` | Declarative, conflict-free structured content patch and merge engine for `mistel-content-patch/1` recipes (`MSBT` LE/BE, `BYML` `BY`/`YB`, `SARC`/`Yaz0`, `JSON` Merge Patch, and `INI`/`ue_ini`) with feature flags, layer ordering, conflict reporting, and `expect_sha256` fail-safe isolation |
| `project` | Universal `mistel-project/1` (`mistel.toml`) and legacy `pnk/1` (`kit.toml`) loader, read-only dump-based scaffolding (`init_from_dump`), and centralized zero-game-data and archive path/size enforcement |
| `targets` | Pluggable `TargetExporter` and `TargetVerifier` registry (`TargetRegistry`) supporting `peanuts` (`.pnk`), `mnmf` (`.mnmf`), and `mncf` (`.mncf`) |
| `kit_verify` | Verifies `.pnk` v1 kit archives via `pnk` (container layout, manifest schema, capability gates, `patch-ops/1`, `compat.toml`, canonical module SHA-256 digests, 3-tier trust, and multi-version dump build resolution) and computes granular update impact diffs (`diff_kits`) |
| `kit_export` | Exports a Mistel kit project folder into a deterministic, unsigned, spec-verified Peanuts `.pnk` archive with computed canonical module SHA-256 digests and zero-game-data enforcement |
| `display_plan` | Evaluates `pnk-display/1` (`display/screen.toml`) against a target display aspect, Android safe insets, operation mode, and optional 16:9 UI design panes or Nintendo `FLYT` (`.bflyt`, including `<archive.sarc|.szs>!<member.bflyt>`) layouts (Hor+/Vert+ resolution alignment, camera FOV, movie fit, and safe-area HUD re-anchoring) |
| `lab` | Pluggable `LabBackend` registry for Android ADB test/dev builds (`dev.nxnative.android.test.peanuts`, `dev.nxnative.android.peanutsdev`, refusing release `dev.nxnative.android.peanuts`) and local PC-native test targets with `DM_SAVE` isolation, verified artifact staging (`push_artifact`), SHA-256-verified seed pulling (`pull_seeds`), and multi-aspect smoke runs (`run_smoke`) |
| `agent` | Unified JSON tool registry and dispatcher shared by the `mistel` CLI (`mistel-cli`) and the local MCP server |

## Tests

The crate is a member of the Cargo workspace in `app/`, so its build output lands in `app/target`.

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --example mistel
python tests/parity.py ../target/debug/examples/mistel
```

- `cargo test` runs the unit tests, the library index on made-up files, packs and dumps, and property tests that feed broken bytes to everything that reads untrusted input: files, packs and dumps found by a scan, key backups, and the code modules a port reads.
- `cargo test -- --ignored keychain` stores, reads and removes a key in the real OS keychain, under a service name of its own.
- `tests/parity.py` runs the cases of the Python tool tests through `python -m mistel` and through the `mistel` example of this crate, which takes the same arguments, and compares exit codes, output and every file written, byte for byte (packs entry by entry).

## Where it differs from the Python tools

- `check` does not compare `asm` with the bytes: there is no disassembler in this crate. The Python tool does the same without Capstone.
- Packs are deflated by another encoder: their entries are the same bytes, the ZIP files are not.
- Without a date, a change entry takes today's date in UTC; the app passes the local date.
- `update_check` takes the newer file as bytes; fetching an `[update]` address stays in the Python tool for now.
- Where a file is not UTF-8, the message of the Rust `.mncf` library does not name the decoder's reason; the code, `encoding`, is the same.
