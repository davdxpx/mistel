# Cross-language `.pnk` conformance suite

MIT-licensed, source-only conformance tests verifying that the Rust `.pnk` reader (`targets/peanuts/pnk-rust`, via the `mistel` CLI in `mistel-cli`) and the Java 8 / Android API 33 `.pnk` reader (`targets/peanuts/pnk-java`, via `InspectPnk`) produce identical results on the same `.pnk` archives.

No binary fixtures are committed to the repository. Every synthetic `.pnk` archive and synthetic dump is generated at runtime inside a temporary directory and cleaned up when the run finishes.

## What is checked

1. **Archive export and verification:** generates synthetic `v1`, `v2` (`seeds/`-only update), and `v3` (`shaders/` update) `.pnk` kits with multi-version shader tables (`shaders/base/` and `shaders/builds/<build_id>/`), `profile/patches.toml` (`patch-ops/1`), `profile/anchors.toml` (`pnk-anchors/1`), `compat.toml` (`pnk-compat/1`), `display/screen.toml` (`pnk-display/1`), and `content/*.toml` (`mistel-content-patch/1`).
2. **Identical canonical module SHA-256 digests:** confirms every module (`compat`, `content`, `display`, `profile`, `seeds`, `shaders`) produces the exact same canonical SHA-256 digest and impact class in Rust and Java.
3. **Identical identity, trust tier, capabilities, and compatibility summary:** confirms `title_id`, `version`, `trust_tier` (`local_unsigned`), `signatureStatus` (`unsigned`), all 7 capability flags, and `compat.toml` status/confidence match exactly.
4. **Identical multi-version `BuildResolver` outputs:** verifies `base+<dir>` layered resolution, `standalone:<dir>` resolution, and `unlisted_fallback` (`base`) resolution across both implementations.
5. **Identical granular update impact diffs:** verifies `v1 -> v2` yields `play` (modified `seeds`) and `v2 -> v3` yields `shaders` (modified `shaders`) in both `mistel diff-kit` and Java `UpdateDiff`.
6. **Identical rejection of tampered archives:** mutates `profile/game.tsv` inside a valid ZIP copy of `v1.pnk` without updating `kit.toml`, and verifies both Rust and Java reject it with a digest failure.

## Running

```sh
sh targets/peanuts/conformance/run-conformance.sh
```

Requires a Rust toolchain (offline workspace build), JDK 9+ (`JAVA_HOME` or `PATH`), and Python 3.
