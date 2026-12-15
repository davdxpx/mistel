"""version.py: the version of the Mistel app, kept in one place.

The version lives in app/Cargo.toml ([workspace.package] version), which the app crate takes. Tauri takes
it from there too (tauri.conf.json has no version of its own). package.json, package-lock.json and the
app's entry in Cargo.lock carry copies that must agree.

  python app/scripts/version.py                  prints the version
  python app/scripts/version.py check [<tag>]    exit 1 when a copy differs, or the tag is not app-v<version>
  python app/scripts/version.py set <version>    writes the version everywhere
"""
import json
import re
import sys
from pathlib import Path

APP = Path(__file__).resolve().parent.parent
SEMVER = re.compile(r'\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?')
CARGO = re.compile(r'(\[workspace\.package\][^\[]*?\nversion = ")([^"]*)(")')
CORE_PACKAGES = ('mistel-app', 'mistel-core', 'mistel-runtime', 'mistel-cli')
OPTIONAL_LOCK_PACKAGES = ('mistel-tauri-legacy',)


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
    if (app / 'package.json').is_file():
        pkg = json.loads(read(app / 'package.json'))
        out['package.json'] = pkg.get('version')
    if (app / 'package-lock.json').is_file():
        lock = json.loads(read(app / 'package-lock.json'))
        out['package-lock.json'] = lock.get('version')
        out['package-lock.json packages[""]'] = lock.get('packages', {}).get('', {}).get('version')
    tauri_conf = app / 'src-tauri' / 'tauri.conf.json'
    if tauri_conf.is_file():
        tauri = json.loads(read(tauri_conf))
        # Tauri reads Cargo's version while tauri.conf.json has none; a version there would be a second source.
        out['src-tauri/tauri.conf.json'] = tauri.get('version', version(app))
    for name in CORE_PACKAGES:
        m = lock_rx(name).search(lock_text)
        out[f'Cargo.lock {name}'] = m.group(2) if m else None
    for name in OPTIONAL_LOCK_PACKAGES:
        m = lock_rx(name).search(lock_text)
        if m:
            out[f'Cargo.lock {name}'] = m.group(2)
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
    for pkg in CORE_PACKAGES:
        rx = lock_rx(pkg)
        if not rx.search(lock_text):
            raise SystemExit(f'app/Cargo.lock: the {pkg} version line is missing')
        lock_text = rx.sub(lambda m: m.group(1) + new + m.group(3), lock_text, count=1)
    for pkg in OPTIONAL_LOCK_PACKAGES:
        rx = lock_rx(pkg)
        if rx.search(lock_text):
            lock_text = rx.sub(lambda m: m.group(1) + new + m.group(3), lock_text, count=1)
    write(app / 'Cargo.lock', lock_text)
    for name in ('package.json', 'package-lock.json'):
        if not (app / name).is_file():
            continue
        data = json.loads(read(app / name))
        data['version'] = new
        if name == 'package-lock.json':
            data['packages']['']['version'] = new
        write(app / name, json.dumps(data, indent=2, ensure_ascii=False) + '\n')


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
