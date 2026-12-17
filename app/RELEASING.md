# Releasing Mistel

How a release of the native GPUI Mistel desktop app (`mistel-app`) and `mistel` CLI is built, verified, and signed offline.

## What a release contains

A tag `app-v<version>` pushed to `main` triggers [App release](../.github/workflows/app-release.yml). It checks formatting, Clippy, tests, and version consistency across the workspace, builds native release binaries (`mistel-app` + `mistel`) on Windows and Linux, verifies installation and single-instance file handoff (`app/scripts/install-check.ps1` and `app/scripts/install-check.sh`), and uploads into the **draft** GitHub Release the maintainer created for the tag:

| Artifact | Purpose |
|---|---|
| `Mistel_<version>_x64-setup.exe` | Windows 10/11 per-user NSIS installer (`mistel-app.exe` + `mistel.exe`, no admin required) |
| `Mistel_<version>_x64-portable.zip` | Portable Windows bundle (`mistel-app.exe` + `mistel.exe`) |
| `Mistel_<version>_amd64.deb` | Debian / Ubuntu desktop + CLI package with MIME and `.desktop` integration |
| `Mistel_<version>-linux-x86_64.tar.gz` | Portable Linux archive (`mistel-app` + `mistel`) |
| `mistel-<version>-windows-x86_64.zip` | Standalone Windows `mistel.exe` CLI and stdio MCP server |
| `mistel-<version>-linux-x86_64.tar.gz` | Standalone Linux `mistel` CLI and stdio MCP server |
| `SHA256SUMS` | SHA-256 checksums for every release artifact |
| `latest.json` and `.sig` files | Signed update manifest read by `mistel-runtime::updater` after offline signing |

The same workflow can be triggered manually as a dry run (`workflow_dispatch`) from GitHub Actions without creating a release.

## Versioning

The single source of truth lives under `[workspace.package]` in `app/Cargo.toml`. `app/scripts/version.py` keeps all workspace crates and optional legacy manifests synchronized:

```bash
python app/scripts/version.py
python app/scripts/version.py set 0.3.0
python app/scripts/version.py check
python app/scripts/version.py check app-v0.3.0
```

## Release checklist

1. Verify everything targetable for release is merged onto `main` and CI checks are green.
2. Run a manual `App release` workflow dry run and verify installer smoke checks pass.
3. Bump version if needed (`python app/scripts/version.py set <version>`), commit, and merge to `main`.
4. Create the draft release yourself, so the release is yours (author, title, notes), then tag the release commit on `main` and push the tag. The workflow only uploads the files into this draft; without it the upload job stops and keeps the files as the `release-files` artifact (re-run the job after creating the draft):
   ```bash
   git fetch origin
   git tag -a app-v<version> origin/main -m "Mistel <version>"
   git push origin app-v<version>
   gh release create app-v<version> -R davdxpx/mistel --draft --verify-tag --title "Mistel <version>" --notes-file notes.md
   ```
   Write `notes.md` for players: what gets better and why, then which file to take (see the 0.3.0 and 0.3.1 releases). Create the draft right after pushing the tag; the build takes about 15 minutes before it uploads.
5. Sign the release installers offline with the native `mistel update sign` command (no Node, Tauri CLI, or external `minisign` binary needed), generating `.sig` files and `latest.json` directly:
   ```bash
   tag=app-v<version>
   out="$HOME/mistel-$tag"
   GODEBUG=tlsmlkem=0 gh release download "$tag" -R davdxpx/mistel -D "$out" \
     -p 'Mistel_*_x64-setup.exe' -p 'Mistel_*_x64-portable.zip' \
     -p 'Mistel_*_amd64.deb' -p 'Mistel_*-linux-x86_64.tar.gz'
   mistel update sign "$out" --tag "$tag" --key ~/.mistel/updater.key
   GODEBUG=tlsmlkem=0 gh release upload "$tag" -R davdxpx/mistel --clobber "$out"/*.sig "$out/latest.json"
   ```
   `mistel update sign` checks `$MISTEL_UPDATE_KEY`, `~/.mistel/updater.key`, and legacy `~/.tauri/mistel-updater.key` automatically, prompts once for the key password (or reads `$MISTEL_UPDATE_KEY_PASSWORD`), signs every installer in pure Rust, and writes `latest.json`.
6. Publish the release with **Set as the latest release** enabled so `mistel-runtime::updater` resolves `releases/latest/download/latest.json`.

## In-app updater security

Mistel embeds the offline maintainer minisign public key (`mistel_runtime::updater::DEFAULT_UPDATE_PUBKEY`). Before saving or offering to launch any update binary, `mistel-runtime` enforces HTTPS (`rustls`), verifies strictly newer semantic versioning, validates safe filenames, and checks the cryptographic minisign signature. Private signing keys never enter GitHub Actions secrets.
