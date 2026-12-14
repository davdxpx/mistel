# Mistel CLI and MCP server

The crate `mistel-cli`: modular command-line workbench and local stdio Model Context Protocol (MCP) server for `mistel-core` and `mistel-runtime`. Under the GNU General Public License v3.0 ([LICENSE](../../LICENSE)).

Documentation: [CLI reference](../../mistel-docs/05-cli-and-mcp/cli.md) and [MCP reference](../../mistel-docs/05-cli-and-mcp/mcp.md).

## Architecture

- `src/cli/`: declarative `CommandSpec` registry, global flag parsing, Levenshtein typo suggestions, root/group/command help generation, semantic exit codes (`0`..`4`), and shell completion (`bash`, `zsh`, `fish`, `powershell`).
- `src/output/`: adaptive terminal block renderer (`table` with narrow-terminal record fallback, `--color auto|always|never`, `NO_COLOR`/`TERM=dumb` awareness) plus `--json` and `--format ndjson`.
- `src/commands/`: modular command groups (`project`, `kit`, `recomp`, `lab`, `content`, `cheats`, `keys`, `general`).
- `src/mcp.rs`: standalone stdio JSON-RPC 2.0 MCP server with strict tool boundaries.

## Global Flags

- `-f, --format <table|json|ndjson>` / `--json`
- `--color <auto|always|never>` / `--no-color`
- `-q, --quiet` / `-v, --verbose`
- `--cwd <dir>`
- `-h, --help` / `--version`

## Commands

```bash
# Project, Profile & Patches
mistel-cli init <dump-dir> -o <project-dir> [--name <name>] [--targets peanuts,mnmf] [--force] [--json]
mistel-cli project init --blank -o <project-dir> --title-id <TID> [--engine <eng>] [--json]
mistel-cli project info <project-dir> [--json]
mistel-cli project validate <project-dir> [--json]
mistel-cli project compat add-report <project-dir> --status <working|boots|issues|broken> --device <device> [--json]
mistel-cli check-patches <project-dir> [--dump <dir>] [--json]
mistel-cli patches add-op <project-dir> --name <op> --offset <hex> --bytes <hex> [--json]
mistel-cli profile show <project-dir> [--json]
mistel-cli profile set <project-dir> <section.key> <value> [--json]
mistel-cli profile compile <project-dir> [-o <profile.bin>] [--json]

# Kits, Targets & Certificates
mistel-cli targets list [--json]
mistel-cli export --target <peanuts|mnmf> <project-dir> -o <out> [--key <file>]... [--cert <kit.cert>] [--dry-run] [--json]
mistel-cli export peanuts <project-dir> -o <out.pnk> [--key <file>]... [--cert <kit.cert>] [--dry-run] [--json]
mistel-cli verify <file> [--dump <dir>] [--trust <file>] [--root-key <hex|file>] [--revoked <file>] [--date <YYYY-MM-DD>] [--json]
mistel-cli verify-kit <file.pnk> [--dump <dir>] [--trust <file>] [--root-key <hex|file>] [--revoked <file>] [--date <YYYY-MM-DD>] [--json]
mistel-cli diff-kit <old.pnk> <new.pnk> [--json]
mistel-cli kit cert inspect <kit.cert> [--root-key <hex|file>] [--revoked <file>] [--date <YYYY-MM-DD>] [--json]
mistel-cli kit cert issue --root-key-file <file> --subject-pubkey <hex|b64|pubfile> --role <official_catalog|trusted_ci|maintainer> [--scope <tid[,tid...]>] [--valid-from <YYYY-MM-DD>] [--expires-at <YYYY-MM-DD>] -o <kit.cert> [--json]
mistel-cli kit compile-profile <project-dir> [-o <profile.bin>] [--json]

# Recompilation, Toolchain, Devices & Test Lab
mistel-cli recomp <engines|connect-engine|doctor|build-importer|probe|ingest|survey|pack|port-update|diagnose|next> [...]
mistel-cli toolchain status [--json]
mistel-cli dump inspect <dir> [--json]
mistel-cli lab <targets|push|pull-seeds|smoke> [...]
mistel-cli devices <adb-status|list|pair|connect> [...]

# Display, Content, Cheats, Library & Keys
mistel-cli display plan <screen.toml> --aspect <ratio> [...]
mistel-cli content <list|preview|apply> [...]
mistel-cli check <file.mncf> [--json]
mistel-cli library scan [folder...] [--json]
mistel-cli cheats <check|convert|port> [...]
mistel-cli keys <list|create> [...]
mistel-cli trust <list|add|revoke> [...]

# System & MCP
mistel-cli commands [--group <name>] [--json]
mistel-cli completion <bash|zsh|fish|powershell>
mistel-cli version [--json]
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
cargo clippy -p mistel-core -p mistel-runtime -p mistel-cli --all-targets -- -D warnings
cargo test -p mistel-core -p mistel-runtime -p mistel-cli
```
