"""version.py: the version of the Mistel app and CLI, kept in one place.

The version lives in app/Cargo.toml ([workspace.package] version). All workspace
crates inherit it and app/Cargo.lock records each workspace package copy.

  python app/scripts/version.py                  prints the version
  python app/scripts/version.py check [<tag>]    exit 1 when a copy differs, or the tag is not app-v<version>
  python app/scripts/version.py set <version>    writes the version everywhere
"""
import re
import sys
from pathlib import Path

APP = Path(__file__).resolve().parent.parent
SEMVER = re.compile(r'\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?')
CARGO = re.compile(r'(\[workspace\.package\][^\[]*?\nversion = ")([^"]*)(")')
LOCK_PACKAGES = ('mistel-app', 'mistel-core', 'mistel-runtime', 'mistel-cli')


def lock_rx(pkg):
    return re.compile(rf'(\[\[package\]\]\nname = "{re.escape(pkg)}"\nversion = ")([^"]*)(")')


def read(path):
    return path.read_text(encoding='utf-8')


def write(path, text):
    path.write_text(text, encoding='utf-8', newline='\n')


def version(app=APP):
    m = CARGO.search(read(app / 'Cargo.toml'))
    if not m:
        raise SystemExit('app/Cargo.toml: no version under [workspace.package]')
    return m.group(2)


def copies(app=APP):
    """Every place that carries the version, with what it says there."""
    lock_text = read(app / 'Cargo.lock')
    out = {}
    for name in LOCK_PACKAGES:
        m = lock_rx(name).search(lock_text)
        out[f'Cargo.lock {name}'] = m.group(2) if m else None
    return out


def check(tag=None, app=APP):
    """The problems, as lines; empty when everything agrees."""
    v = version(app)
    found = [f'{where} says {got}, app/Cargo.toml says {v}' for where, got in copies(app).items() if got != v]
    if not SEMVER.fullmatch(v):
        found.append(f'{v} is not a version of the form 1.2.3')
    if tag and tag != f'app-v{v}':
        found.append(f'the tag {tag} is not app-v{v}')
    return found


def set_version(new, app=APP):
    if not SEMVER.fullmatch(new):
        raise SystemExit(f'{new} is not a version of the form 1.2.3')
    cargo_text = read(app / 'Cargo.toml')
    if not CARGO.search(cargo_text):
        raise SystemExit('app/Cargo.toml: the version line is missing')
    write(app / 'Cargo.toml', CARGO.sub(lambda m: m.group(1) + new + m.group(3), cargo_text, count=1))
    lock_text = read(app / 'Cargo.lock')
    for pkg in LOCK_PACKAGES:
        rx = lock_rx(pkg)
        if not rx.search(lock_text):
            raise SystemExit(f'app/Cargo.lock: the {pkg} version line is missing')
        lock_text = rx.sub(lambda m: m.group(1) + new + m.group(3), lock_text, count=1)
    write(app / 'Cargo.lock', lock_text)


def main(args):
    if not args:
        print(version())
        return 0
    if args[0] == 'check' and len(args) <= 2:
        found = check(args[1] if len(args) == 2 and args[1] else None)
        for line in found:
            print(f'version: {line}')
        if not found:
            print(f'version: {version()} everywhere')
        return 1 if found else 0
    if args[0] == 'set' and len(args) == 2:
        set_version(args[1])
        print(f'version: {args[1]} written; run "python app/scripts/version.py check" to see it')
        return 0
    print(__doc__)
    return 2


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
