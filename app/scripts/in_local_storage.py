"""in_local_storage.py <profile folder> <text>: exit 0 when the webview's local storage in the folder holds the text.

Mistel keeps its open tabs there (ui/src/lib/workspace.svelte.ts), so the install checks use it to see that a file
handed to the app opened in a tab. WebView2 (Windows) stores text as Latin-1, WebKitGTK (Linux) as UTF-16. Only the
local storage counts: the webview's caches can hold a file name without a tab for it.
"""
import sys
from pathlib import Path


def holds(profile, text):
    profile = Path(profile)
    needles = (text.encode('latin-1'), text.encode('utf-16-le'))
    for p in profile.rglob('*'):
        if 'localstorage' not in str(p.relative_to(profile)).lower().replace(' ', '') or not p.is_file():
            continue
        try:
            data = p.read_bytes()
        except OSError:
            continue  # the webview keeps some of its files locked
        if any(n in data for n in needles):
            return True
    return False


if __name__ == '__main__':
    sys.exit(0 if holds(sys.argv[1], sys.argv[2]) else 1)
