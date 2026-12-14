# Mistel CLI and MCP server

The crate `mistel-cli`: command-line tool and local stdio Model Context Protocol (MCP) server for `mistel-core`. Under the GNU General Public License v3.0 ([LICENSE](../../LICENSE)).

Documentation: [CLI reference](../../mistel-docs/05-cli-and-mcp/cli.md) and [MCP reference](../../mistel-docs/05-cli-and-mcp/mcp.md).

## Commands

```bash
mistel-cli init <dump-dir> -o <project-dir> [--name <name>] [--targets peanuts,mnmf] [--force] [--json]
mistel-cli targets list [--json]
mistel-cli export --target <peanuts|mnmf> <project-dir> -o <out> [--key <file>]... [--cert <kit.cert>] [--dry-run] [--json]
mistel-cli export peanuts <project-dir> -o <out.pnk> [--key <file>]... [--cert <kit.cert>] [--dry-run] [--json]
mistel-cli verify <file> [--dump <dir>] [--trust <file>] [--root-key <hex|file>] [--revoked <file>] [--date <YYYY-MM-DD>] [--json]
mistel-cli verify-kit <file.pnk> [--dump <dir>] [--trust <file>] [--root-key <hex|file>] [--revoked <file>] [--date <YYYY-MM-DD>] [--json]
mistel-cli diff-kit <old.pnk> <new.pnk> [--json]
mistel-cli kit cert inspect <kit.cert> [--root-key <hex|file>] [--revoked <file>] [--date <YYYY-MM-DD>] [--json]
mistel-cli kit cert issue --root-key-file <file> --subject-pubkey <hex|b64|pubfile> --role <official_catalog|trusted_ci|maintainer> [--scope <tid[,tid...]>] [--valid-from <YYYY-MM-DD>] [--expires-at <YYYY-MM-DD>] -o <kit.cert> [--json]
mistel-cli kit compile-profile <project-dir> [-o <profile.bin>] [--json]
mistel-cli check-patches <project-dir> [--dump <dir>] [--json]
mistel-cli dump inspect <dir> [--json]
mistel-cli lab targets [--json]
mistel-cli lab push <artifact> --target <id> [--dry-run] [--json]
mistel-cli lab pull-seeds --target <id> --title <title_id> --out <dir> [--dry-run] [--json]
mistel-cli lab smoke --target <id> --title <title_id> [--aspect 16:9,20:9] [--seconds 20] [--out <dir>] [--dry-run] [--json]
mistel-cli check <file.mncf> [--json]
mistel-cli display plan <screen.toml> --aspect <ratio> [--mode handheld|docked] [--insets l,t,r,b] [--panes <panes.json>] [--blyt <file.bflyt|file.szs!layout.bflyt>] [--json]
mistel-cli content list <file> [--inner <member>] [--json]
mistel-cli content preview --target <orig-file> --recipe <r1.toml> [--recipe <r2.toml> ...] [--feature <name> ...] [--locale <lang>] [--json]
mistel-cli content apply --input <orig-file> --output <overlay-out> --recipe <r1.toml> [--recipe <r2.toml> ...] [--feature <name> ...] [--locale <lang>] [--json]
mistel-cli recomp <engines|connect-engine|doctor|build-importer|probe|ingest|survey|pack|port-update|diagnose|next> [...]
mistel-cli mcp
```

## Security boundaries

- Safe local inspection, verification, diffing, display planning, content preview, unsigned project/kit scaffolding and export, recompilation orchestration, and allowlisted test-sandbox lab bridge tools only (`dump.inspect`, `lab.targets`, `lab.push_artifact`, `lab.pull_seeds`, `lab.run_smoke`, `check.file`, `kit.verify`, `kit.export`, `kit.diff`, `targets.list`, `project.init`, `project.export`, `artifact.verify`, `display.plan`, `content.list`, `content.preview`, `profile.check_patches`, and `recomp.*`).
- No signing tool, no OS keychain or private key access, no dump mutation over MCP, and no release-package push (`lab push`, `lab pull-seeds`, and `lab smoke` unconditionally refuse `dev.nxnative.android.peanuts`).
- `content apply` writes atomically to `--output` and refuses if `--output` resolves to `--input`.
- `kit.export` and `project.export` always produce unsigned archives and reject game binaries, archives, and keys.
- Android ADB target validation allows only debuggable `dev.nxnative.android.test.peanuts` and `dev.nxnative.android.peanutsdev`, with `DM_SAVE` isolation.

## Tests

```bash
cargo fmt --check
cargo clippy -p pnk -p mistel-core -p mistel-cli --all-targets -- -D warnings
cargo test -p pnk -p mistel-core -p mistel-cli
```
