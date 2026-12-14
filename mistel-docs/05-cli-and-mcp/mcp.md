# Local Stdio MCP Server (`mistel mcp`)

`mistel mcp` ([`app/cli/src/mcp.rs`](../../app/cli/src/mcp.rs), Cargo package `mistel-cli`) runs a newline-delimited JSON-RPC 2.0 Model Context Protocol (MCP) server over standard input and standard output, backed by the unified tool registry in [`app/core/src/agent.rs`](../../app/core/src/agent.rs).

## Client configuration

Point any MCP-compatible local client to the `mistel` binary with the `mcp` subcommand:

```json
{
  "mcpServers": {
    "mistel": {
      "command": "mistel",
      "args": ["mcp"]
    }
  }
}
```

Negotiated MCP protocol versions: `2025-06-18`, `2025-03-26`, and `2024-11-05` (default fallback `2024-11-05`). The `initialize` response reports `serverInfo.name` as `"mistel"`. Supported JSON-RPC methods: `initialize`, `ping`, `tools/list`, and `tools/call`. Notifications without an `id` produce no response, matching JSON-RPC 2.0 semantics.

Optional environment variables for resolving local Mistel configuration outside defaults:

- `MISTEL_CONFIG_DIR`: Overrides the config directory containing `recomp-env.toml`.
- `MISTEL_ENGINES_DIR`: Overrides the directory for managed engine checkouts (defaults to `<config-dir>/engines`).

## Exposed safe tools

`tools/list` exposes 35 read-only, verification, planning, unsigned-export, project/profile authoring, recomp-pipeline, and allowlisted Device Lab tools:

| Category | Tool names |
|---|---|
| Dump & projects | `dump.inspect`, `targets.list`, `project.init`, `project.info`, `project.validate`, `project.compat_add_report`, `project.export` |
| Profile, patches, kits, mods & cheats | `check.file`, `kit.verify`, `kit.export`, `kit.diff`, `artifact.verify`, `profile.check_patches`, `profile.show`, `profile.set`, `patches.add_op` |
| Display & content | `display.plan`, `content.list`, `content.preview` |
| Device Lab (test/dev only) | `lab.targets`, `lab.push_artifact`, `lab.pull_seeds`, `lab.pull_logs`, `lab.run_smoke` |
| Recomp Workbench | `recomp.engines`, `recomp.connect_engine`, `recomp.doctor`, `recomp.build_importer`, `recomp.probe`, `recomp.ingest`, `recomp.survey`, `recomp.pack`, `recomp.port_update`, `recomp.diagnose`, `recomp.next` |

`project.init` supports both dump-based initialization (`dump_dir`) and dump-free starter scaffolding (`blank: true`, with optional `title_id`).

## Security boundaries

Every call dispatched through `mistel_core::agent::call_tool` enforces hard guardrails:

1. **No signing, key, or `content.apply` tools**: `is_forbidden_tool_name` unconditionally blocks any tool name containing `sign`, `keygen`, `keystore`, `private_key`, `secret`, or `release_push`. MCP has zero signing tools, zero OS keychain or private-key access, no `kit cert issue` tool, and no `content.apply` tool (`content apply` remains CLI-only).
2. **Unsigned exports only**: `kit.export` and `project.export` always produce unsigned archives and reject any forbidden game binaries, RomFS dumps, keys, or `.nup` files.
3. **Read-only dump/content inspection and validated project edits**: `dump.inspect`, `content.list`, `content.preview`, `project.info`, `project.validate`, `profile.show`, and `profile.check_patches` never mutate game dumps or original content files; `project.compat_add_report`, `profile.set`, and `patches.add_op` perform only schema-validated atomic edits to project TOML files.
4. **No release-package access**: `lab.push_artifact`, `lab.pull_seeds`, `lab.pull_logs`, and `lab.run_smoke` allow only debuggable `dev.nxnative.android.test.peanuts`, `dev.nxnative.android.peanutsdev`, and configured `desktop-local` sandboxes with `DM_SAVE` isolation; `dev.nxnative.android.peanuts` is unconditionally refused.
5. **Key contents never exposed**: Recomp tools accept a `prod_keys` path only to pass to local `nximport_cli` or packer processes; Mistel never reads, returns, or logs key contents.
