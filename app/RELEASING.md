# Releasing Mistel

How a release of the native GPUI Mistel desktop app (`mistel-app`) and `mistel` CLI is built, verified, and signed offline.

## What a release contains

A tag `app-v<version>` pushed to `main` triggers [App release](../.github/workflows/app-release.yml). It checks formatting, Clippy, tests, and version consistency across the workspace, builds native release binaries (`mistel-app` + `mistel`) on Windows and Linux, verifies installation and single-instance file handoff (`app/scripts/install-check.ps1` and `app/scripts/install-check.sh`), and opens a **draft** GitHub Release with:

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
4. Tag the release commit on `main` and push the tag:
   ```bash
   git fetch origin
   git tag -a app-v<version> origin/main -m "Mistel <version>"
   git push origin app-v<version>
   ```
5. Sign the release installers offline with your maintainer minisign key, generate `latest.json`, and upload signatures + manifest to the draft release:
   ```bash
   tag=app-v<version>
   out="$HOME/mistel-$tag"
   GODEBUG=tlsmlkem=0 gh release download "$tag" -R davdxpx/mistel -D "$out" \
     -p '*-setup.exe' -p '*-portable.zip' -p '*.deb' -p 'Mistel_*linux*.tar.gz'
   for f in "$out"/*; do minisign -S -s ~/.minisign/mistel-updater.key -m "$f"; done
   python app/scripts/update_manifest.py "$out" "$tag"
   GODEBUG=tlsmlkem=0 gh release upload "$tag" -R davdxpx/mistel "$out"/*.sig "$out/latest.json"
   ```
6. Publish the release with **Set as the latest release** enabled so `mistel-runtime::updater` resolves `releases/latest/download/latest.json`.

## In-app updater security

Mistel embeds the offline maintainer minisign public key (`mistel_runtime::updater::DEFAULT_UPDATE_PUBKEY`). Before saving or offering to launch any update binary, `mistel-runtime` enforces HTTPS (`rustls`), verifies strictly newer semantic versioning, validates safe filenames, and checks the cryptographic minisign signature. Private signing keys never enter GitHub Actions secrets.
