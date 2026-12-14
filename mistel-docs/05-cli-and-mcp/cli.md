# `mistel-cli` Reference

`mistel-cli` ([`app/cli/`](../../app/cli/)) is the standalone command-line interface and local MCP server for `mistel-core`. It exposes project scaffolding, universal target export and verification, display planning, declarative content patching, Device Lab automation, and the recompilation pipeline.

## Global behavior and flags

- **`--json`**: Supported by all subcommands for machine-readable structured output.
- **`--dry-run`**: Supported by `export`, `lab push`, `lab pull-seeds`, `lab smoke`, `recomp connect-engine`, `recomp build-importer`, `recomp ingest`, `recomp survey`, `recomp pack`, and `recomp port-update` to validate inputs and print planned commands or archive metrics without writing or pushing.
- **`--help` / `--version`**: Prints usage and crate version.
- **Exit codes**: Returns `0` on success, `1` when verification/check/operation fails (for example a tampered archive or expired `kit.cert`), and `2` on invalid CLI arguments.

## Core commands

### Projects, export, and verification

```bash
mistel-cli init <dump-dir> -o <project-dir> [--name <name>] [--targets peanuts,mnmf] [--force] [--json]
mistel-cli targets list [--json]
mistel-cli export --target <peanuts|mnmf> <project-dir> -o <out> [--key <file>]... [--cert <kit.cert>] [--dry-run] [--json]
mistel-cli export peanuts <project-dir> -o <out.pnk> [--key <file>]... [--cert <kit.cert>] [--dry-run] [--json]
mistel-cli verify <file> [--dump <dir>] [--trust <file>] [--root-key <hex|file>] [--revoked <file>] [--date <YYYY-MM-DD>] [--json]
mistel-cli verify-kit <file.pnk> [--dump <dir>] [--trust <file>] [--root-key <hex|file>] [--revoked <file>] [--date <YYYY-MM-DD>] [--json]
mistel-cli diff-kit <old.pnk> <new.pnk> [--json]
mistel-cli dump inspect <dir> [--json]
mistel-cli check <file.mncf> [--json]
mistel-cli check-patches <project-dir> [--dump <dir>] [--json]
```

### Certificates and runtime profiles

```bash
mistel-cli kit cert inspect <kit.cert> [--root-key <hex|file>] [--revoked <file>] [--date <YYYY-MM-DD>] [--json]
mistel-cli kit cert issue --root-key-file <file> --subject-pubkey <hex|b64|pubfile> --role <official_catalog|trusted_ci|maintainer> [--scope <tid[,tid...]>] [--valid-from <YYYY-MM-DD>] [--expires-at <YYYY-MM-DD>] -o <kit.cert> [--json]
mistel-cli kit compile-profile <project-dir> [-o <profile.bin>] [--json]
```

### Display planning and content patching

```bash
mistel-cli display plan <screen.toml> --aspect <ratio> [--mode handheld|docked] [--insets l,t,r,b] [--panes <panes.json>] [--blyt <file.bflyt|file.szs!layout.bflyt>] [--json]
mistel-cli content list <file> [--inner <member>] [--json]
mistel-cli content preview --target <orig-file> --recipe <r1.toml> [--recipe <r2.toml> ...] [--feature <name> ...] [--locale <lang>] [--json]
mistel-cli content apply --input <orig-file> --output <overlay-out> --recipe <r1.toml> [--recipe <r2.toml> ...] [--feature <name> ...] [--locale <lang>] [--json]
```

### Device Lab and Recomp Workbench

```bash
mistel-cli lab targets [--json]
mistel-cli lab push <artifact> --target <id> [--dry-run] [--json]
mistel-cli lab pull-seeds --target <id> --title <title_id> --out <dir> [--dry-run] [--json]
mistel-cli lab smoke --target <id> --title <title_id> [--aspect 16:9,20:9] [--seconds 20] [--out <dir>] [--dry-run] [--json]

mistel-cli recomp <engines|connect-engine|doctor|build-importer|probe|ingest|survey|pack|port-update|diagnose|next> [...]
mistel-cli mcp
```

See [pipeline.md](../04-recompilation/pipeline.md) for `recomp` options and [device-lab.md](../04-recompilation/device-lab.md) for Device Lab details.

## Security guarantees

- **Zero-game-data exports**: `export` and `init` enforce `is_forbidden_entry`, refusing game binaries, RomFS dumps, keys, or `.nup` files inside projects or archives, and `export` refuses writing inside the project directory.
- **Non-destructive content apply**: `content apply` writes atomically to `--output` and refuses if `--output` resolves to `--input`.
- **No OS keychain access from CLI**: CLI signing (`export --key <file>`) reads only explicitly passed offline key files; root certificate issuance (`kit cert issue`) is strictly a human CLI workflow excluded from MCP.
- **Release app protection**: `lab push`, `lab pull-seeds`, and `lab smoke` unconditionally refuse `dev.nxnative.android.peanuts` and allow only debuggable test/dev targets with `DM_SAVE` isolation.
