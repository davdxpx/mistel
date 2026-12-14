# `mistel-cli` Reference

`mistel-cli` ([`app/cli/`](../../app/cli/)) is the modular command-line workbench and local MCP server for `mistel-core` and `mistel-runtime`. It provides full feature parity with Mistel Studio and Player across project management, universal target export and verification, recompilation pipelines, Device Lab automation, display planning, content patching, library scanning, cheat conversion/porting, and local signing key management.

Every command is registered once in a central `CommandSpec` registry (`app/cli/src/commands/mod.rs`), which generates root help, per-group help, per-command `--help`, Levenshtein typo suggestions, the `commands` catalog, and shell completion scripts (`bash`, `zsh`, `fish`, `powershell`).

## Architecture Overview

```text
app/cli/src/
  main.rs         Global flag parsing, help/version/typo handling, dispatcher & MCP entrypoint
  mcp.rs          Stdio JSON-RPC 2.0 MCP server (strict read/plan/lab guardrails)
  cli/
    spec.rs       Declarative Group, Locality, ArgSpec, FlagSpec, CommandSpec registry types
    args.rs       Global flag extraction & Levenshtein command suggestions
    help.rs       Root, group, and per-command help renderer
    completion.rs Shell completion generators (bash, zsh, fish, powershell)
    exit.rs       Semantic exit code constants
    helpers.rs    AppPaths resolution with MISTEL_*_DIR env overrides
  output/
    model.rs      OutputFormat, ColorMode, Tone, Column, Block, Terminal detection
    render.rs     Adaptive-width tables, narrow-terminal record fallback, ANSI & JSON/NDJSON
  commands/
    project.rs    init, project info|validate|compat, profile show|set|compile, patches
    kit.rs        targets list, export, verify, verify-kit, diff-kit, kit cert, compile-profile
    recomp.rs     recomp <11 subcommands>, engines list|connect, toolchain status
    lab.rs        dump inspect, lab targets|push|pull-seeds|smoke, devices adb-status|list|pair|connect
    content.rs    display plan, content list|preview|apply
    cheats.rs     check, cheats convert|port, library scan
    keys.rs       keys list|create, trust list|add|revoke
    general.rs    commands, completion, version, mcp spec
```

## Global Behavior and Flags

Global flags may be placed before or after any command (except after `--` or after `mcp`):

| Flag | Description |
| --- | --- |
| `-f, --format <fmt>` | Output mode: `table` (default adaptive terminal blocks), `json` (pretty JSON), or `ndjson` (line-delimited records) |
| `--json` | Shorthand for `--format json` |
| `--color <mode>` | ANSI color policy: `auto` (default, honors TTY + `NO_COLOR` + `TERM=dumb`), `always`, or `never` |
| `--no-color` | Shorthand for `--color never` |
| `-q, --quiet` | Suppress non-essential hints in `table` mode |
| `-v, --verbose` | Include extra diagnostics when available |
| `--cwd <dir>` | Change working directory before executing the command |
| `-h, --help` | Show root, group (`mistel-cli <group> --help`), or command help |
| `--version` | Print CLI version and platform metadata (top-level only; does not conflict with `recomp port-update --version <ver>`) |

Output `-o` and `--output` flags remain reserved per subcommand (`init -o`, `export -o`, `kit cert issue -o`, `content apply -o`, `recomp ingest -o`, `cheats port -o`).

## Deterministic Exit Codes

| Code | Constant | Meaning |
| --- | --- | --- |
| `0` | `EXIT_OK` | Success |
| `1` | `EXIT_FAIL` | Verification, validation, build, or runtime failure |
| `2` | `EXIT_USAGE` | Invalid arguments, missing flags, or unknown command |
| `3` | `EXIT_POLICY` | Security, trust, signature, or release-target policy refusal |
| `4` | `EXIT_PREREQ` | Missing external prerequisite (for example ADB, managed toolchain, or engine checkout) |

## Command Groups

### Project & Profile (`project`)

```bash
mistel-cli init <dump-dir> -o <project-dir> [--name <name>] [--targets peanuts,mnmf] [--force] [--json]
mistel-cli project init --blank -o <project-dir> --title-id <TID> [--name <name>] [--engine <eng>] [--targets peanuts,mnmf] [--force] [--json]
mistel-cli project info <project-dir> [--json]
mistel-cli project validate <project-dir> [--json]
mistel-cli project compat add-report <project-dir> --status <working|boots|issues|broken> --device <device> [--confidence <device-verified|community-tested|experimental>] [--notes <text>] [--json]

mistel-cli check-patches <project-dir> [--dump <dir>] [--json]
mistel-cli patches check <project-dir> [--dump <dir>] [--json]
mistel-cli patches add-op <project-dir> --name <op> --offset <hex> --bytes <hex> [--module <main>] [--expect <hex>] [--id <id>] [--dump <dir>] [--json]

mistel-cli profile show <project-dir> [--json]
mistel-cli profile set <project-dir> <section.key> <value> [--json]
mistel-cli profile compile <project-dir> [-o <profile.bin>] [--json]
```

### Kits, Signing & Verification (`kit`)

```bash
mistel-cli targets list [--json]
mistel-cli export --target <peanuts|mnmf> <project-dir> -o <out> [--key <file>]... [--cert <kit.cert>] [--dry-run] [--json]
mistel-cli export peanuts <project-dir> -o <out.pnk> [--key <file>]... [--cert <kit.cert>] [--dry-run] [--json]
mistel-cli verify <file> [--dump <dir>] [--trust <file>] [--root-key <hex|file>] [--revoked <file>] [--date <YYYY-MM-DD>] [--json]
mistel-cli verify-kit <file.pnk> [--dump <dir>] [--trust <file>] [--root-key <hex|file>] [--revoked <file>] [--date <YYYY-MM-DD>] [--json]
mistel-cli diff-kit <old.pnk> <new.pnk> [--json]
mistel-cli kit cert inspect <kit.cert> [--root-key <hex|file>] [--revoked <file>] [--date <YYYY-MM-DD>] [--json]
mistel-cli kit cert issue --root-key-file <file> --subject-pubkey <hex|b64|pubfile> --role <official_catalog|trusted_ci|maintainer> [--scope <tid[,tid...]>] [--valid-from <YYYY-MM-DD>] [--expires-at <YYYY-MM-DD>] -o <kit.cert> [--json]
mistel-cli kit compile-profile <project-dir> [-o <profile.bin>] [--json]
```

### Recompilation & Toolchain (`recomp`)

```bash
mistel-cli recomp engines [--json]                  # alias: engines list
mistel-cli recomp connect-engine [engine_id] [...]  # alias: engines connect
mistel-cli recomp doctor [...]
mistel-cli recomp build-importer [...]
mistel-cli recomp probe <input>... [...]
mistel-cli recomp ingest <input>... -o <work-dir> [...]
mistel-cli recomp survey <work-or-exefs-dir> [...]
mistel-cli recomp pack <input>... [...]
mistel-cli recomp port-update --old <exefs> --new <exefs> --project <dir> [--version <ver>] [...]
mistel-cli recomp diagnose <log> [...]
mistel-cli recomp next [<project-dir>] [...]
mistel-cli toolchain status [--json]
```

### Dumps, Devices & Test Lab (`lab`)

```bash
mistel-cli dump inspect <dir> [--json]
mistel-cli lab targets [--json]
mistel-cli lab push <artifact> --target <id> [--dry-run] [--json]
mistel-cli lab pull-seeds --target <id> --title <title_id> --out <dir> [--dry-run] [--json]
mistel-cli lab smoke --target <id> --title <title_id> [--aspect 16:9,20:9] [--seconds 20] [--out <dir>] [--dry-run] [--json]
mistel-cli devices adb-status [--adb <path>] [--json]
mistel-cli devices list [--adb <path>] [--json]
mistel-cli devices pair <host:port> <6-digit-code> [--adb <path>] [--json]
mistel-cli devices connect <host:port> [--adb <path>] [--json]
```

### Display & Content Patching (`content`)

```bash
mistel-cli display plan <screen.toml> --aspect <ratio> [--mode handheld|docked] [--insets l,t,r,b] [--panes <panes.json>] [--blyt <file.bflyt|file.szs!layout.bflyt>] [--json]
mistel-cli content list <file> [--inner <member>] [--json]
mistel-cli content preview --target <orig-file> --recipe <r1.toml> [--recipe <r2.toml> ...] [--feature <name> ...] [--locale <lang>] [--json]
mistel-cli content apply --input <orig-file> --output <overlay-out> --recipe <r1.toml> [--recipe <r2.toml> ...] [--feature <name> ...] [--locale <lang>] [--json]
```

### Library & Cheat Packs (`cheats`)

```bash
mistel-cli check <file.mncf> [--json]               # alias: cheats check
mistel-cli library scan [folder...] [--dump <dir>...] [--json]
mistel-cli cheats convert <input> -o <output> [--to mncf|atmosphere] [--author <name>] [--title-id <TID>] [--build-id <BID>] [--json]
mistel-cli cheats port <mncf> --old <exefs-or-main> --new <exefs-or-main> -o <out.mncf> [--from <build>] [--version <ver>] [--replace] [--json]
```

### Keys & Trust Policy (`keys`)

```bash
mistel-cli keys list [--json]
mistel-cli keys create --name <label> [--json]
mistel-cli trust list [--json]
mistel-cli trust add <pubkey-file-or-text> [--label <name>] [--json]
mistel-cli trust revoke <key-id> [--block] [--json]
```

### System, Catalog & MCP (`system`)

```bash
mistel-cli commands [--group <name>] [--json]
mistel-cli completion <bash|zsh|fish|powershell>
mistel-cli version [--json]
mistel-cli mcp
```

See [pipeline.md](../04-recompilation/pipeline.md) for `recomp` options, [device-lab.md](../04-recompilation/device-lab.md) for Device Lab details, and [mcp.md](mcp.md) for the MCP stdio protocol.

## Security Guarantees

- **Zero-game-data exports**: `export` and `init` enforce `is_forbidden_entry`, refusing game binaries, RomFS dumps, keys, or `.nup` files inside projects or archives, and `export` refuses writing inside the project directory.
- **Non-destructive content apply**: `content apply` writes atomically to `--output` and refuses if `--output` resolves to `--input`.
- **Public key metadata only & offline CLI export keys**: `keys list` displays only public metadata (`key_id`, public key, state, creation date) and never reads or prints secret material; offline release signing (`export --key <file>`) reads only explicitly passed key files; MCP exposes zero key or signing tools.
- **Release app protection**: `lab push`, `lab pull-seeds`, and `lab smoke` unconditionally refuse `dev.nxnative.android.peanuts` and allow only debuggable test/dev targets with `DM_SAVE` isolation.
