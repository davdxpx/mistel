# `pnk` (Rust)

Reads and verifies Peanuts Native Kit (`.pnk`) archives (`pnk/1`), as specified in [`targets/peanuts/spec/pnk-1.md`](../spec/pnk-1.md).

## What it does

- **Strict container reader**: verifies `kit.toml` is stored uncompressed at offset `0`, `kit.sig` (when present) is stored uncompressed as the second entry, allows Store (`0`) and Deflate (`8`), rejects encrypted entries and path traversal, and enforces archive (`64 MiB`), unpacked (`256 MiB`), and manifest/TSV (`16 MiB`) size limits.
- **Manifest and sub-document parsers**: parses `kit.toml` (`pnk/1`), `compat.toml` (`pnk-compat/1`), `profile/patches.toml` (`patch-ops/1` with all 11 typed operations plus gated `[[raw_cut]]`), `profile/anchors.toml` (`pnk-anchors/1`), `display/screen.toml` (`pnk-display/1`), and `content/*.toml` (`mistel-content-patch/1`).
- **Digest and capability enforcement**: verifies canonical per-module SHA-256 digests and rejects undeclared modules, `typed_patches`, or `raw_code_cuts`.
- **3-tier trust evaluation**: verifies `kit.sig` (Ed25519 over SHA-256 of `kit.toml`) against official keys and Mistel `mncf-keys/1` trust lists (`Official`, `TrustedCreator`, `LocalUnsigned`), rejecting invalid or revoked signatures.
- **Multi-version build resolution**: resolves `base`, `base+<dir>`, `standalone:<dir>`, and unlisted build fallbacks.
- **Granular update impact**: computes `UpdateImpact` (`None`, `Meta`, `Play`, `Content`, `Shaders`, `Code`) when comparing two kit manifests.

## Checks

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

## License

[GPL-3.0-only](LICENSE)
