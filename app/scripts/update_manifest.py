"""update_manifest.py <folder> <tag> [<repo>]: the latest.json of an app release, read by the in-app updater.

Takes the installers in <folder> and their .sig files (made by the Tauri bundler, or offline with
`tauri signer sign`) and writes <folder>/latest.json, with one entry per installer kind
(windows-x86_64-nsis, linux-x86_64-deb, ...) and one per system for older clients. Writes nothing when no
installer is signed (the release is then signed offline, see RELEASING.md), and refuses a release where only some are.
<repo> defaults to $GITHUB_REPOSITORY, else davdxpx/mistel.
"""
import json
import os
import re
import sys
from datetime import datetime, timezone
from pathlib import Path
from urllib.parse import quote

# (end of the file name, system, installer kind as the updater names it)
KINDS = [
    ('-setup.exe', 'windows', 'nsis'),
    ('.msi', 'windows', 'msi'),
    ('.AppImage', 'linux', 'appimage'),
    ('.deb', 'linux', 'deb'),
    ('.rpm', 'linux', 'rpm'),
]
# What a client gets that looks for {os}-{arch} only.
PLAIN = {'windows': 'nsis', 'linux': 'appimage'}


def arch(name):
    n = name.lower()
    if re.search(r'aarch64|arm64', n):
        return 'aarch64'
    if re.search(r'x64|amd64|x86_64', n):
        return 'x86_64'
    raise SystemExit(f'{name}: no architecture in the file name')


def manifest(folder, tag, repo, now):
    installers = [(f, system, kind) for f in sorted(Path(folder).iterdir())
                  for end, system, kind in KINDS if f.name.endswith(end)]
    signed = [i for i in installers if i[0].with_name(i[0].name + '.sig').is_file()]
    if not signed:
        return None
    if len(signed) != len(installers):
        missing = sorted({f.name for f, _, _ in installers} - {f.name for f, _, _ in signed})
        raise SystemExit(f'not every installer is signed, missing: {", ".join(missing)}')
    platforms = {}
    for f, system, kind in signed:
        entry = {
            'signature': f.with_name(f.name + '.sig').read_text(encoding='utf-8').strip(),
            'url': f'https://github.com/{repo}/releases/download/{tag}/{quote(f.name)}',
        }
        target = f'{system}-{arch(f.name)}'
        platforms[f'{target}-{kind}'] = entry
        if PLAIN[system] == kind:
            platforms[target] = entry
    return {
        'version': tag.removeprefix('app-v'),
        'notes': f'https://github.com/{repo}/releases/tag/{tag}',
        'pub_date': now,
        'platforms': platforms,
    }


def main(args):
    if len(args) not in (2, 3):
        print(__doc__)
        return 2
    folder, tag = Path(args[0]), args[1]
    repo = args[2] if len(args) == 3 else os.environ.get('GITHUB_REPOSITORY', 'davdxpx/mistel')
    now = datetime.now(timezone.utc).strftime('%Y-%m-%dT%H:%M:%SZ')
    data = manifest(folder, tag, repo, now)
    if data is None:
        print('update_manifest: no signed installer, no latest.json (sign the release offline: app/RELEASING.md)')
        return 0
    (folder / 'latest.json').write_text(json.dumps(data, indent=2) + '\n', encoding='utf-8', newline='\n')
    print(f'update_manifest: latest.json for {", ".join(sorted(data["platforms"]))}')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
