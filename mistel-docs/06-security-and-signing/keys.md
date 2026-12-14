# Mistel's Signing Keys and Trust Model

Mistel signs its own cheat packs (`.mncp`), cheat files (`.mncf`), and kits (`.pnk`), so that a runtime can verify origin and integrity ([`mncf/1` spec, section 12](../../format/spec/mncf-1.md#12-signatures-and-trust), [`pnk/1` spec, section 8](../../targets/peanuts/spec/pnk-1.md#8-signatures-and-3-tier-trust-model-kitsig)). For `.mncf` cheats, a signature is a mark of origin and an unsigned file is used like any other without a warning.

The keys a runtime may trust are listed in [`keys.toml`](keys.toml), a trust list in the format `mncf-keys/1`. A runtime can build it in or read it from here. Each `[[key]]` entry holds the name a runtime shows (`name`), its `public` key, and its `id`; `[[revoked]]` entries list key IDs that are no longer trusted.

| Name | Key id | Since | State |
|---|---|---|---|
| | | | No key is published yet |

## How a key is made and used

The maintainer makes and keeps the secret key offline. It never enters this repository, a pull request, an issue, a log, or a CI secret ([`AGENTS.md`](../../AGENTS.md)).

1. On the maintainer's own machine, in a folder outside every repository (an external drive is best):

   ```bash
   mistel keygen "Mistel" --out <that folder>
   ```

   This writes `Mistel.key` (secret) and `Mistel.pub`. `mistel keygen` refuses to write the secret key into this repository, or into any git work tree that does not ignore it.
2. The public key goes into `keys.toml` as a `[[key]]` with `name`, `public`, and `id` (the values in `Mistel.pub`), and into the table above, in a pull request.
3. Cheat packs and files are signed offline: `mistel pack <pack>.mncp <files> --name "<pack name>" --sign <folder>/Mistel.key`, or `mistel sign` for one file. `mistel verify --trust <folder>/Mistel.pub` checks them. In the desktop app, author keys live exclusively in the OS keychain (`mistel` service).

## `kit.cert` and 3-tier trust for `.pnk` kits

Peanuts Native Kits (`.pnk`) evaluate `kit.sig` (Ed25519 over `SHA-256(kit.toml)`) and optional `kit.cert` delegation certificates (`pnk-cert/1`) across three trust tiers:

1. **`official` (Tier 1)**: `kit.sig` verifies against an official release key, or against a valid, non-revoked, in-date `kit.cert` signed by an official root key (`official_catalog`, `trusted_ci`, or `maintainer` role within optional Title ID scope). All declared capabilities are allowed, and `meta` / `play` updates may apply silently.
2. **`trusted_creator` (Tier 2)**: `kit.sig` verifies against a key in the player's local `mncf-keys/1` trust list (`trusted.toml`). Safe and typed capabilities are allowed; `raw_code_cuts` requires a one-time notice naming the verified creator.
3. **`local_unsigned` (Tier 3)**: `kit.sig` is absent (`unsigned`) or signed only by an unrecognized key (`unknown-key`). Green capabilities auto-allow on confirm, Yellow capabilities (`runtime_tuning`, `typed_patches`, `anchors`) are highlighted, and Orange (`raw_code_cuts`) stays disabled unless explicitly opted in.

Invalid or revoked signatures, or expired/revoked `kit.cert` delegations, are always rejected. See [cli.md](../05-cli-and-mcp/cli.md) for `mistel-cli kit cert issue` and `mistel-cli kit cert inspect`.

## When a key must go

A key that was exposed, or whose secret file was lost, is revoked. Its ID goes into `keys.toml` as a `[[revoked]]` entry with the next release, and the table above says since when. A runtime then refuses every file signed with it (`revoked`). A new key is made as above. [`SECURITY.md`](../../SECURITY.md) explains how to report an exposed key privately.
