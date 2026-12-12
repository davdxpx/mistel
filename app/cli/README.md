# Mistel CLI and MCP server

The crate `mistel-cli`: command-line tool and local stdio Model Context Protocol (MCP) server for `mistel-core`. Under the GNU General Public License v3.0 ([LICENSE](../../LICENSE)).

## Commands

```bash
mistel-cli dump inspect <dir> [--json]
mistel-cli lab targets [--json]
mistel-cli check <file.mncf> [--json]
mistel-cli verify-kit <file.pnk> [--dump <dir>] [--json]
mistel-cli mcp
```

## Security boundaries

- Read-only and local validation tools only (`dump.inspect`, `lab.targets`, `check.file`, `kit.verify`).
- No signing tool, no OS keychain or private key access, and no release-package push.
- Android ADB target validation allows only debuggable `dev.nxnative.android.test.peanuts` and `dev.nxnative.android.peanutsdev`, with `DM_SAVE` isolation.

## Tests

```bash
cargo fmt --check
cargo clippy -p mistel-core -p mistel-cli --all-targets -- -D warnings
cargo test -p mistel-core -p mistel-cli
```
