# Vision and Scope

Mistel is an open-source toolkit for modding, tuning, verifying, and packaging console games that run natively through compatibility layers built on [nxnative](https://github.com/seedds/nxnative) (starting with [Peanuts Native](https://github.com/igawa6/peanuts-native)) and future native recompilation runtimes.

A mistletoe grows on a host tree without replacing it. Mistel attaches to a game's own code and assets in the same way: it describes cheats, typed runtime policies, typed binary patch operations, declarative content recipes, and screen-fill rules that apply cleanly to the player's own local game files at prepare time or runtime.

## Universal Mistel v2 vision

Mistel v2 unifies four layers around one shared Rust engine (`mistel-core`):

1. **Native desktop workbench (`app/native`)**: A GPU-accelerated GPUI desktop application with a tailored setup assistant, **Player Mode** for managing cheat libraries, packs, and Android test devices, and **Studio Mode** with a 3-pane Projects Workbench, multi-tab Cheat Editor, and conversion/port/release/verify tools.
2. **Portable cheats (`.mncf` and `.mncp`)**: One cheat file per game across builds and runtimes, separating guest memory and native code, matching byte patterns instead of fragile fixed addresses, verifying `expect` bytes before every write, and supporting Ed25519 signatures and carry-chain updates.
3. **Modular kits and mods (`.pnk` and `.mnmf`)**: Universal `mistel-project/1` (`mistel.toml`) workspaces that export deterministic `.pnk` game kits (`pnk/1` for Peanuts Native) and `.mnmf` content mod archives (`mnmf/1`), with canonical per-module SHA-256 verification, 3-tier trust, `kit.cert` delegation, `patch-ops/1` typed patch operations, `pnk-runtime/1` typed runtime profiles, `pnk-display/1` Native Screen Fill, and `mistel-content-patch/1` declarative content recipes.
4. **Local recompilation and Device Lab pipeline (`mistel-cli`, `mistel-core`, `mistel-runtime`)**: Managed local toolchain provisioning (`micromamba`, `nximport_cli`, target engine checkouts), local `.nsp`/`.xci`/`.nup` ingestion and surveying, ExeFS update porting, log diagnosis, and save-isolated (`DM_SAVE`) multi-aspect smoke testing on allowlisted debuggable Android test builds or desktop sandboxes.

## What Mistel never does

Mistel enforces hard scope and safety boundaries across code, specs, and distribution:

- **No game data in repositories or archives**: Mistel never ships copyrighted game code, RomFS assets, shaders, firmware, or console keys (`prod.keys`, `title.keys`, `dev.keys`), and never commits cheats or kits for real commercial games. Export and verification paths reject forbidden game extensions (`.nsp`, `.nsz`, `.xci`, `.xcz`, `.nca`, `.ncz`, `.nso`, `.nro`, `.nup`, `.keys`, `.key`, `.pem`, `.p12`, `.minisign`, `main.npdm`).
- **No key acquisition or piracy tooling**: Nothing in Mistel asks users where to obtain games, extracts keys from unauthorized sources, or bypasses ownership. Users supply their own local console dumps, firmware, and `prod.keys` strictly on their own machine.
- **No silent modification of a player's release install or primary saves**: Device testing and Device Lab smoke runs unconditionally refuse the release package `dev.nxnative.android.peanuts` and allow only debuggable test/dev builds (`dev.nxnative.android.test.peanuts` and `dev.nxnative.android.peanutsdev`) or isolated desktop sandboxes, running on a `DM_SAVE` copy rather than the player's primary save.
- **No private keys or signing secrets over MCP or in repositories**: Signing keys live offline or in the OS keychain (`mistel` service). `mistel-cli mcp` has zero access to signing, key generation, or keystore tools.
- **No blind writes when `expect` fails**: Both `.mncf` cheats and `patch-ops/1` operations verify original bytes before writing; on mismatch, only the failing cheat or patch disables itself with a diagnostic while the rest of the game continues safely.

See also [repositories-and-boundaries.md](../01-architecture/repositories-and-boundaries.md) and [`CONTRIBUTING.md`](../../CONTRIBUTING.md).
