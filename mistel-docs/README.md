# Mistel Documentation

Mistel is an open-source desktop workbench, CLI, format suite, and local recompilation toolchain for modding, tuning, and packaging console games that run natively through compatibility layers such as [Peanuts Native](https://github.com/igawa6/peanuts-native) and future native recompilation runtimes.

## Directory map

| Area | Files | What it covers |
|---|---|---|
| Overview | [vision-and-scope.md](00-overview/vision-and-scope.md), [glossary.md](00-overview/glossary.md) | Universal Mistel v2 scope, explicit non-goals, and core terminology |
| Architecture | [overview.md](01-architecture/overview.md), [repositories-and-boundaries.md](01-architecture/repositories-and-boundaries.md) | Crate/module layout, data flow, license split, and zero-game-data boundaries |
| Desktop App | [player-and-studio.md](02-desktop-app/player-and-studio.md), [projects-workbench.md](02-desktop-app/projects-workbench.md) | Native GPUI workbench, Player vs Studio Mode, themes, motion, and Projects Workbench |
| Formats & Kits | [formats-overview.md](03-formats-and-kits/formats-overview.md), [display-and-content.md](03-formats-and-kits/display-and-content.md) | `.mncf`, `.mncp`, `.pnk`, `.mnmf`, `mistel.toml`, `compat.toml`, Screen Fill, and Content Patching |
| Recompilation | [pipeline.md](04-recompilation/pipeline.md), [device-lab.md](04-recompilation/device-lab.md) | Target engine registry, managed toolchain, recomp pipeline, ADB Device Lab, and `DM_SAVE` isolation |
| CLI & MCP | [cli.md](05-cli-and-mcp/cli.md), [mcp.md](05-cli-and-mcp/mcp.md) | `mistel-cli` commands, `--json` output, and local stdio MCP server (`mistel-cli mcp`) |
| Security & Signing | [keys.md](06-security-and-signing/keys.md), [keys.toml](06-security-and-signing/keys.toml) | Offline Ed25519 signing keys, `mncf-keys/1` trust lists, revocation, and `kit.cert` 3-tier trust |
| Roadmap | [milestones.md](07-roadmap/milestones.md) | Mistel v2 Milestones 0 to 5, implemented work, and upcoming CLI and packaging milestones |

## Reading paths by role

- **Player**: Start with [vision-and-scope.md](00-overview/vision-and-scope.md), then [player-and-studio.md](02-desktop-app/player-and-studio.md) (Player Mode: Library, Packs & Kits, Devices) and [keys.md](06-security-and-signing/keys.md) to understand signature verification and trust tiers.
- **Kit / Recompilation Author**: Read [glossary.md](00-overview/glossary.md), [projects-workbench.md](02-desktop-app/projects-workbench.md), [formats-overview.md](03-formats-and-kits/formats-overview.md), [display-and-content.md](03-formats-and-kits/display-and-content.md), [pipeline.md](04-recompilation/pipeline.md), and [device-lab.md](04-recompilation/device-lab.md).
- **CLI & MCP User**: Read [cli.md](05-cli-and-mcp/cli.md) and [mcp.md](05-cli-and-mcp/mcp.md) for scriptable automation, `--json` reports, and safe stdio MCP tool integration.
- **Runtime / Emulator Integrator**: Read [overview.md](01-architecture/overview.md), [repositories-and-boundaries.md](01-architecture/repositories-and-boundaries.md), [formats-overview.md](03-formats-and-kits/formats-overview.md), plus the specifications in [`format/spec/mncf-1.md`](../format/spec/mncf-1.md) and [`targets/peanuts/spec/pnk-1.md`](../targets/peanuts/spec/pnk-1.md).
- **Contributor**: Read [repositories-and-boundaries.md](01-architecture/repositories-and-boundaries.md), [`CONTRIBUTING.md`](../CONTRIBUTING.md), [`SECURITY.md`](../SECURITY.md), [`AGENTS.md`](../AGENTS.md), and [milestones.md](07-roadmap/milestones.md).
