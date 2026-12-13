# Releasing the app

How a release of the Mistel app is made, what it contains, how its updates are signed, and where Windows code signing stands.

## What a release is

A tag `app-v<version>` on `main` starts the [App release](../.github/workflows/app-release.yml) workflow. It builds the desktop installers and the `mistel-cli` binary on Windows and Linux, runs the app's checks (`npm run check`, `npm test`, `cargo fmt --check`, `cargo clippy`, `cargo test`, the version check), installs what it built (`scripts/install-check.ps1` for the setup.exe and the MSI, `scripts/install-check.sh` for the .deb and the AppImage: install, open a made-up cheat file the way a double click does and see it in a tab, open a second one while Mistel runs and see it go to the same window, uninstall, nothing left) and makes a **draft** GitHub Release with:

| File | For |
|---|---|
| `Mistel_<version>_x64-setup.exe` | Windows 10 and 11. Installs for the current user, no administrator rights needed |
| `Mistel_<version>_x64_en-US.msi` | Windows, installed for all users of the computer (needs an administrator); for managed computers |
| `Mistel_<version>_amd64.AppImage` | Any Linux with WebKitGTK 4.1. Runs without installing; does not register the file types |
| `Mistel_<version>_amd64.deb` | Debian 12 and later, Ubuntu 22.04 and later |
| `Mistel-<version>-1.x86_64.rpm` | Fedora, openSUSE and other RPM systems |
| `mistel-cli-<version>-windows-x86_64.zip` | Windows `mistel-cli.exe` command-line and local MCP server binary |
| `mistel-cli-<version>-linux-x86_64.tar.gz` | Linux `mistel-cli` command-line and local MCP server binary |
| `SHA256SUMS` | The SHA-256 of every file above |
| `latest.json` and one `.sig` per installer | Only once updates are on (see below): what the app's updater reads (desktop installers only) |

The release notes are GitHub's list of the pull requests merged since the last app release (all of them for the first release): for a version, since the version before it, so that its notes also hold what its pre-releases had; for a pre-release, since the tag just below it (`scripts/notes-start.sh`). The release stays a draft until it is published by hand.

The same workflow runs as a dry run, with the same files kept as workflow artifacts and no release: by hand (Actions, App release, Run workflow, any branch), and on every pull request that changes the packaging (the workflow, `app/scripts/`, `tauri.conf.json`, `src-tauri/linux/`, `src-tauri/windows/`).

## The version

The version lives in one place: `version` under `[workspace.package]` in `app/Cargo.toml`. The app crate takes it, and Tauri takes it from there (`tauri.conf.json` has no version). `package.json`, `package-lock.json` and the app's entry in `Cargo.lock` carry copies; `app/scripts/version.py` writes them and checks them:

```bash
python app/scripts/version.py                 # prints the version
python app/scripts/version.py set 0.2.0       # writes it everywhere
python app/scripts/version.py check           # exit 1 when a copy differs
python app/scripts/version.py check app-v0.2.0  # also checks a tag against it
```

CI runs the check on every pull request (job "Mistel app, one version everywhere"), and the release workflow refuses a tag that is not `app-v` plus the version.

## Checklist

1. Everything that should be in the release is merged on `main`, and the checks on `main` are green.
2. **Dry run:** Actions, App release, Run workflow, on `main`. The workflow installs and uninstalls each installer itself; download the artifact `release-files` and go through the install checks below by hand once on Windows and once on Linux, with a real double click.
3. **Version:** on a branch, `python app/scripts/version.py set <version>`, commit "Mistel app <version>", open a pull request, merge it.
4. **Tag** the merged commit on `main` and push the tag:
   ```bash
   git fetch origin
   git tag -a app-v<version> origin/main -m "Mistel <version>"
   git push origin app-v<version>
   ```
   A version with a suffix (`0.2.0-rc.1`) becomes a pre-release, which the updater never offers.
5. Wait for the workflow. If it fails, fix on `main`, delete the tag (`git push origin :refs/tags/app-v<version>` and `git tag -d app-v<version>`) and tag again.
6. **Updates, when signed offline:** sign the installers of the draft and add `latest.json` (commands below).
7. **The draft:** check that all files are there, compare one download against `SHA256SUMS`, and put a short paragraph at the top of the notes that says what players gain.
8. **Publish** with "Set as the latest release" ticked. The updater reads `releases/latest/download/latest.json`, so no release that is not an app release may ever be marked as the latest release of this repository (`gh release create --latest=false`); while one is, installed apps find no update.
9. Once updates are on: start the previous version and check that it offers the new one and installs it.

### Install checks

| | Windows (`-setup.exe`, `.msi`) | Linux (`.deb`, `.rpm`, `.AppImage`) |
|---|---|---|
| Install | Double click; the `.exe` must not ask for an administrator | `sudo apt install ./Mistel_<version>_amd64.deb`, `sudo dnf install ./Mistel-<version>-1.x86_64.rpm`, `chmod +x` the AppImage |
| Start | Start menu entry "Mistel" | Application menu entry "Mistel", or `mistel` in a terminal |
| Open a file | Double click a `.mncf`: Mistel starts and opens it in the editor. Double click another while Mistel runs: it opens in the same window | `xdg-open lumen-drift.mncf`, twice, as on Windows. `xdg-mime query filetype lumen-drift.mncf` says `application/x-mncf` |
| Uninstall | Settings, Apps, Mistel, Uninstall: the program folder, the Start menu entry and the file types are gone | `sudo apt remove mistel` or `sudo dnf remove mistel`: `/usr/bin/mistel`, the desktop entry and the file types are gone |

## Updates

**On.** The update key's public half is in `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`, so every build looks for updates once at every start (quietly: a note only when there is one) and from "Check for updates". Until the first release has a `latest.json`, the check finds nothing and says nothing.

**How it works once on.** At start, and from "Check for updates" in the command palette (Ctrl K), the app reads `https://github.com/davdxpx/mistel/releases/latest/download/latest.json`. When that names a newer version, a note offers "Update". The app downloads the installer of the same kind it was installed from (setup.exe, MSI, AppImage, deb or rpm), checks its signature against the public key built into the app, and also that the signature was made for that version (`requireSignedVersion`, so an old release cannot be served as a new one). Then it installs it and starts again. On Windows the installer runs with a progress bar only; a deb or rpm asks for the administrator password (pkexec).

### The key and signing (decided by the maintainer, 2026-12-06)

1. **One key pair**, made once with the Tauri CLI (a minisign key, protected by a password). Done: the maintainer keeps the private key and its password offline.
   ```bash
   cd app
   npx tauri signer generate -w ~/.tauri/mistel-updater.key
   ```
   This writes the private key `~/.tauri/mistel-updater.key` and the public key `~/.tauri/mistel-updater.key.pub`. Keep the private key and its password backed up offline: an app installed with this public key only ever accepts updates signed with this private key. A lost key means every user has to install the next version by hand.
2. **The public key in the app:** the one line in `mistel-updater.key.pub` is in `plugins.updater.pubkey` in `app/src-tauri/tauri.conf.json`. Every build looks for updates.
3. **Signing each release:** A is the way chosen; B stays written down only as the alternative that was not taken.

   **A. Offline, by hand (chosen).** No secret on GitHub, in line with the rule in [AGENTS.md](../AGENTS.md) that Mistel's private signing keys never become a CI secret. The workflow builds unsigned installers and says so; after the draft is made:
   ```bash
   cd app
   tag=app-v<version>
   out="$HOME/mistel-$tag"
   gh release download "$tag" -R davdxpx/mistel -D "$out" -p '*.exe' -p '*.msi' -p '*.AppImage' -p '*.deb' -p '*.rpm'
   for f in "$out"/*; do npx tauri signer sign -f ~/.tauri/mistel-updater.key --app-version "${tag#app-v}" "$f"; done
   python scripts/update_manifest.py "$out" "$tag"
   gh release upload "$tag" -R davdxpx/mistel "$out"/*.sig "$out/latest.json"
   ```
   The signer asks for the key's password for each file. `update_manifest.py` refuses a release where only some installers are signed.

   **B. In the workflow (not chosen).** Two repository secrets, then the workflow signs every tag build and writes `latest.json` itself:
   ```bash
   gh secret set TAURI_SIGNING_PRIVATE_KEY -R davdxpx/mistel < ~/.tauri/mistel-updater.key
   gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD -R davdxpx/mistel
   ```
   The secrets are never handed to pull request runs. This needs an exception to the AGENTS.md rule above.

## Windows code signing

**Unsigned today.** Windows SmartScreen shows "Windows protected your PC" for a downloaded installer without a known publisher; "More info", then "Run anyway" installs it. The warning goes away for a file once enough people have run it, and starts again with every new version. The Linux packages are not signed either, which is usual for packages from a GitHub release; `SHA256SUMS` is the check there.

**Decided (2026-12-06): SignPath Foundation.** The application is the maintainer's step; until it is accepted and wired into the workflow, the installers stay unsigned. The options that were compared:

| Option | Cost | What it needs | Shown as publisher |
|---|---|---|---|
| Stay unsigned | None | A line in the release notes on "More info", "Run anyway" | Unknown publisher |
| [SignPath Foundation](https://signpath.org) | Free for open source | An application; an OSI license (GPL-3.0 is one) and a public repository; multi-factor sign-in for every maintainer on GitHub and SignPath; a code signing policy page in the repository; installers built by GitHub Actions from this repository; each release approved by a maintainer in SignPath. The workflow gets SignPath's GitHub action and an API token as a secret | SignPath Foundation (the certificate is theirs, not the project's) |
| [Azure Artifact Signing](https://azure.microsoft.com/pricing/details/artifact-signing/) (was Trusted Signing) | A monthly fee for the Basic tier | An Azure subscription, an identity check of a person or company (check first whether a private person in your country can enroll), Microsoft's GitHub action with an Entra app's credentials as secrets | The checked name |
| [Certum Open Source Code Signing](https://shop.certum.eu/open-source-code-signing-on-simplysign.html) | A yearly fee | An identity check with documents; the key on a card with a reader, or in Certum's SimplySign cloud, both meant for signing on your own computer rather than in CI | "Open Source Developer" and your name |
| A standard certificate from another certificate authority | A few hundred a year | An identity check, the key in a hardware token or the authority's cloud | The checked name |

A signature does not end the SmartScreen warning at once either: reputation still builds over the first downloads, but it stays with the certificate instead of starting again with every version. Whichever is chosen plugs in as `bundle.windows.signCommand` in `tauri.conf.json`, which Tauri runs on the program and on both installers while it builds them, before the updater signature; the updater signature (above) is separate and needed either way.
