#!/usr/bin/env python3
"""Fetch SIL OFL fonts (Familjen Grotesk and IBM Plex Mono) into app/native/.fonts/.

The .fonts directory is gitignored so no binary font files are committed to git.
"""

from pathlib import Path
import sys
import urllib.request

ROOT = Path(__file__).resolve().parent.parent / ".fonts"

FONTS = {
    "FamiljenGrotesk-Regular.ttf": (
        "https://github.com/google/fonts/raw/main/ofl/familjengrotesk/FamiljenGrotesk%5Bwght%5D.ttf"
    ),
    "IBMPlexMono-Regular.ttf": (
        "https://github.com/google/fonts/raw/main/ofl/ibmplexmono/IBMPlexMono-Regular.ttf"
    ),
    "IBMPlexMono-Medium.ttf": (
        "https://github.com/google/fonts/raw/main/ofl/ibmplexmono/IBMPlexMono-Medium.ttf"
    ),
    "IBMPlexMono-SemiBold.ttf": (
        "https://github.com/google/fonts/raw/main/ofl/ibmplexmono/IBMPlexMono-SemiBold.ttf"
    ),
}


def main() -> int:
    ROOT.mkdir(parents=True, exist_ok=True)
    for name, url in FONTS.items():
        dest = ROOT / name
        if dest.is_file() and dest.stat().st_size > 10_000:
            print(f"ok (cached): {dest.name}")
            continue
        print(f"downloading: {name}")
        req = urllib.request.Request(url, headers={"User-Agent": "mistel-font-fetch/1.0"})
        with urllib.request.urlopen(req, timeout=30) as resp:
            data = resp.read()
        if len(data) < 10_000:
            raise RuntimeError(f"Unexpectedly small font file for {name}: {len(data)} bytes")
        tmp = dest.with_suffix(".part")
        tmp.write_bytes(data)
        tmp.replace(dest)
        print(f"saved: {dest.name} ({len(data)} bytes)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
