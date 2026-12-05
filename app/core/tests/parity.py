"""Runs the cases of the Python tool tests (tools/tests) through `python -m mistel` and through this crate's
`mistel` example, each in its own copy of the same made-up files, and compares them: the exit code, what each prints
(with the folder's path left out) and every file they write, byte for byte. Packs are compared entry by entry, as
the two use different deflate encoders.

    cargo build --example mistel
    python tests/parity.py ../target/debug/examples/mistel

Exits with 1 and names each difference where they differ.
"""
import contextlib
import io
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / 'tools'))
sys.path.insert(0, str(ROOT / 'tools' / 'tests'))
sys.path.insert(0, str(ROOT / 'format' / 'lib' / 'python' / 'tests'))

import synthetic as syn  # noqa: E402
from mistel import cli, keys  # noqa: E402
from mncf import convert, disasm  # noqa: E402
import test_port as tp  # noqa: E402
import test_release as tr  # noqa: E402

disasm.available = lambda: False         # the crate has no disassembler; the Python tools without Capstone are the same
tp.parse_nso = lambda data: data         # the test module's builders then give the bytes of their NSO files

SEED = bytes.fromhex('9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60')


def key_pair(folder, name, seed):
    saved = keys.repository_of
    keys.repository_of = lambda path: None
    try:
        keys.keygen(name, folder, seed=seed)
    finally:
        keys.repository_of = saved


def run_python(argv):
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = cli.main(argv)
    return code, out.getvalue(), err.getvalue()


def run_rust(binary, argv):
    p = subprocess.run([binary] + argv, capture_output=True)
    return p.returncode, p.stdout.decode('utf-8'), p.stderr.decode('utf-8')


def tree(d):
    out = {}
    for p in sorted(d.rglob('*')):
        if p.is_file():
            data = p.read_bytes()
            if p.suffix == '.mncp':
                try:
                    with zipfile.ZipFile(io.BytesIO(data)) as z:
                        data = [(i.filename, z.read(i.filename)) for i in z.infolist()]
                except zipfile.BadZipFile:
                    pass
            out[p.relative_to(d).as_posix()] = data
    return out


# ---- the cases: (name, setup(folder), [argv with {d} for the folder], paths whose bytes may differ)

def tools_files(d):
    (d / 'main.nso').write_bytes(syn.sample_nso())
    from mncf.module import parse_nso
    text = convert.from_atmosphere(convert.Source(syn.BUILD_ID, syn.CHEATS, version='1.0.0',
                                                  module=parse_nso(syn.sample_nso())), game_id=syn.GAME_ID).text
    (d / 'x.mncf').write_text(text, encoding='utf-8', newline='\n')
    code, ro, data = syn.sample_code()
    patched = code[:syn.STR_W8] + syn.words(0xB9001269) + code[syn.STR_W8 + 4:]
    (d / 'patched.nso').write_bytes(syn.make_nso(patched, ro, data, 0x400))
    (d / 'cave.nso').write_bytes(syn.make_nso(code + bytes(0x10) + syn.words(0x11111111), ro, data, 0x400))
    key_pair(d / 'keys', 'Test key', SEED)
    key_pair(d / 'keys', 'Zero', bytes(32))


TOOLS = [
    ['check', '{d}/x.mncf'],
    ['check', '{d}/x.mncf', '--module', '{d}/main.nso'],
    ['check', '{d}/x.mncf', '--module', '{d}/patched.nso'],
    ['check', '{d}/x.mncf', '--module', '{d}/cave.nso'],
    ['check', '{d}/x.mncf', '--module', 'main={d}/main.nso'],
    ['check', '{d}/missing.mncf'],
    ['sign', '{d}/x.mncf', '--key', '{d}/keys/Test-key.key'],
    ['sign', '{d}/x.mncf', '--key', '{d}/keys/Zero.key'],
    ['verify', '{d}/x.mncf', '--trust', '{d}/keys/Test-key.pub'],
    ['verify', '{d}/x.mncf'],
    ['check', '{d}/x.mncf', '--module', '{d}/main.nso', '--trust', '{d}/keys/Test-key.pub'],
    ['verify', '{d}/x.mncf', '--trust', '{d}/keys/Test-key.pub', '--revoked', 'KEYID'],
    ['pack', '{d}/p.mncp', '{d}/x.mncf', '--name', 'P', '--sign', '{d}/keys/Test-key.key'],
    ['verify', '{d}/p.mncp', '--trust', '{d}/keys/Test-key.pub'],
    ['sign', '{d}/p.mncp', '--key', '{d}/keys/Zero.key'],
    ['verify', '{d}/p.mncp', '--trust', '{d}/keys/Test-key.pub'],
    ['pack', '{d}/bad.mncp', '{d}/main.nso', '--name', 'P'],
    ['sign', '{d}/main.nso', '--key', '{d}/keys/Test-key.key', '-o', '{d}/never.mncf'],
]


def tampered(d):
    tools_files(d)


TAMPER = [
    ['sign', '{d}/x.mncf', '--key', '{d}/keys/Test-key.key', '-o', '{d}/signed.mncf'],
    ['__replace__', '{d}/signed.mncf', 'name = "Converted cheats"', 'name = "Changed"'],
    ['verify', '{d}/signed.mncf', '--trust', '{d}/keys/Test-key.pub'],
    ['check', '{d}/signed.mncf', '--trust', '{d}/keys/Test-key.pub'],
]


def release_files(d):
    (d / 'v1.mncf').write_bytes(tr.V1.encode())
    (d / 'example.mncf').write_bytes(tr.V2_CHEATS.encode())
    plain = tr.V1.replace('id = "example.org/someone/example"\nfile_version = "1"\n', '').replace(
        '[update]\nurl = "https://example.org/someone/example.mncf"\n\n', '')
    (d / 'plain.mncf').write_bytes(plain.encode())
    own = tr.V2_CHEATS.replace('file_version = "1"', 'file_version = "2"').replace(
        '[game]', '[[changes]]\nversion = "2"\ntext = "My own words."\nadded = ["shiny-odds"]\nremoved = ["speed"]\n'
                  'renamed = { max-iv = "max-ivs" }\n\n[game]')
    (d / 'own.mncf').write_bytes(own.encode())
    (d / 'own-other.mncf').write_bytes(own.replace('added = ["shiny-odds"]\n', '').encode())
    other = tr.V1.replace('example.org/someone/example', 'example.org/someone/other').replace(
        'file_version = "1"', 'file_version = "9"')
    (d / 'other.mncf').write_bytes(other.encode())
    key_pair(d / 'keys' / 'one', 'Key one', tr.KEY_ONE)
    key_pair(d / 'keys' / 'two', 'Key two', tr.KEY_TWO)
    (d / 'a.mncf').write_bytes(tr.V1.encode())
    (d / 'b.mncf').write_bytes(tr.V1.replace('example.org/someone/example', 'example.org/someone/b').encode())
    (d / 'c.mncf').write_bytes(tr.V1.replace('example.org/someone/example', 'example.org/someone/c').encode())


ONE, TWO = '{d}/keys/one/Key-one.key', '{d}/keys/two/Key-two.key'
RELEASE = [
    ['release', '{d}/example.mncf', '--previous', '{d}/v1.mncf', '--renamed', 'x=y'],
    ['release', '{d}/example.mncf', '--previous', '{d}/v1.mncf', '--version', '1.0'],
    ['release', '{d}/example.mncf', '--previous', '{d}/v1.mncf', '--version', 'v2'],
    ['release', '{d}/example.mncf', '--previous', '{d}/v1.mncf', '--renamed', 'max-iv'],
    ['release', '{d}/example.mncf', '--previous', '{d}/v1.mncf', '--fixed', 'shiny-odds', '--date', '2026-12-02'],
    ['release', '{d}/example.mncf', '--previous', '{d}/v1.mncf', '--date', '2026-12-2'],
    ['release', '{d}/example.mncf', '--previous', '{d}/v1.mncf', '--date', '2026-12-02', '-o', '{d}/hint.mncf'],
    ['release', '{d}/example.mncf', '--previous', '{d}/v1.mncf', '--text', 'Fits game version 1.0.3.', '--date',
     '2026-12-02', '--renamed', 'max-iv=max-ivs', '-o', '{d}/v2.mncf'],
    ['check', '{d}/v2.mncf'],
    ['update-check', '{d}/v1.mncf', '--new', '{d}/v2.mncf'],
    ['update-check', '{d}/v2.mncf', '--new', '{d}/v2.mncf'],
    ['update-check', '{d}/v2.mncf', '--new', '{d}/v1.mncf'],
    ['update-check', '{d}/v1.mncf', '--new', '{d}/other.mncf'],
    ['update-check', '{d}/plain.mncf', '--new', '{d}/v1.mncf'],
    ['update-check', '{d}/v1.mncf', '--new', '{d}/keys/one/Key-one.pub'],
    ['release', '{d}/plain.mncf', '--id', 'example.org/someone/example', '--url',
     'https://example.org/someone/example.mncf', '--text', 'First.', '--date', '2026-12-02'],
    ['release', '{d}/plain.mncf', '--url', 'http://example.org/x.mncf'],
    ['release', '{d}/plain.mncf', '--id', 'Example.org'],
    ['release', '{d}/own.mncf', '--previous', '{d}/v1.mncf'],
    ['release', '{d}/own-other.mncf', '--previous', '{d}/v1.mncf'],
    ['release', '{d}/v1.mncf', '--version', '1', '--sign', ONE, '--force', '--date', '2026-12-01'],
    ['check', '{d}/v1.mncf'],
    ['release', '{d}/example.mncf', '--previous', '{d}/v1.mncf', '--renamed', 'max-iv=max-ivs', '--sign', TWO, '--date',
     '2026-12-02'],
    ['release', '{d}/example.mncf', '--previous', '{d}/v1.mncf', '--renamed', 'max-iv=max-ivs', '--sign', ONE,
     '--sign', TWO, '--date', '2026-12-02'],
    ['__copy__', '{d}/example.mncf', '{d}/v3.mncf'],
    ['release', '{d}/v3.mncf', '--previous', '{d}/example.mncf', '--sign', TWO, '--text',
     'Signed with the new key only.', '--date', '2026-12-03'],
    ['update-check', '{d}/example.mncf', '--new', '{d}/v3.mncf'],
    ['update-check', '{d}/v1.mncf', '--new', '{d}/v3.mncf'],
    ['release', '{d}/v3.mncf', '--previous', '{d}/v1.mncf', '--sign', TWO, '--force', '-o', '{d}/forced.mncf',
     '--date', '2026-12-04'],
    ['sign', '{d}/a.mncf', '--key', ONE],
    ['sign', '{d}/a.mncf', '--key', TWO],
    ['verify', '{d}/a.mncf'],
    ['pack', '{d}/v1.mncp', '{d}/a.mncf', '{d}/b.mncf', '--name', 'Example pack', '--id', 'example.org/someone/pack',
     '--url', 'https://example.org/pack.mncp', '--file-version', '1', '--text', 'First.', '--date', '2026-12-01',
     '--sign', ONE],
    ['pack', '{d}/v2.mncp', '{d}/a.mncf', '{d}/c.mncf', '--name', 'Example pack', '--previous', '{d}/v1.mncp', '--text',
     'C instead of B.', '--date', '2026-12-02', '--sign', ONE],
    ['pack', '{d}/v3.mncp', '{d}/a.mncf', '--name', 'Example pack', '--previous', '{d}/v2.mncp'],
    ['pack', '{d}/v3.mncp', '{d}/a.mncf', '--name', 'Example pack', '--previous', '{d}/v2.mncp', '--file-version', '2',
     '--sign', ONE],
    ['pack', '{d}/v4.mncp', '{d}/a.mncf', '{d}/c.mncf', '--name', 'Example pack', '--previous', '{d}/v2.mncp',
     '--renamed', 'c.mncf=a.mncf', '--sign', ONE],
    ['pack', '{d}/x.mncp', '{d}/a.mncf', '--name', 'X', '--url', 'https://example.org/x.mncp', '--file-version', '1'],
    ['pack', '{d}/x.mncp', '{d}/a.mncf', '--name', 'X', '--text', 'No version.'],
    ['update-check', '{d}/v1.mncp', '--new', '{d}/v2.mncp'],
    ['update-check', '{d}/v2.mncp', '--new', '{d}/v1.mncp'],
    ['verify', '{d}/v2.mncp', '--trust', '{d}/keys/one/Key-one.pub'],
]


def port_files(d):
    (d / 'cheats.mncf').write_text(tp.FILE, encoding='utf-8', newline='\n')
    (d / 'data.mncf').write_text(tp.DATA_FILE, encoding='utf-8', newline='\n')
    field = tp.DATA_FILE.replace(f'0x{syn.DATA + 8:X}', f'0x{tp.GLOBAL + 0x30:X}')
    (d / 'field.mncf').write_text(field, encoding='utf-8', newline='\n')
    (d / 'other.mncf').write_text(tp.FILE.replace(syn.BUILD_ID, '1111111111111111'), encoding='utf-8', newline='\n')
    twice = tp.FILE.replace(f'[builds."1.0.0"]\nmodules = {{ main = "{syn.BUILD_ID}" }}\n',
                            f'[builds."1.0.0"]\nmodules = {{ main = "{syn.BUILD_ID}" }}\n\n'
                            f'[builds."1.0.1"]\nmodules = {{ main = "{tp.NEW_ID}" }}\n')
    (d / 'twice.mncf').write_text(twice, encoding='utf-8', newline='\n')
    (d / 'old.nso').write_bytes(tp.old_module())
    (d / 'new.nso').write_bytes(tp.new_module())
    (d / 'changed.nso').write_bytes(tp.new_module([(tp.NEW, 0xB9001688)]))
    (d / 'gone.nso').write_bytes(tp.new_module([(tp.NEW - 8 + i, 0xD503201F) for i in range(0, 0x20, 4)]))
    (d / 'flipped.nso').write_bytes(tp.new_module([(syn.BL + syn.SHIFT, 0x97FFFF00)]))
    old, new = tp.copied()
    (d / 'copied-old.nso').write_bytes(old)
    (d / 'copied-new.nso').write_bytes(new)
    (d / 'copied-changed.nso').write_bytes(tp.copied([(tp.NEW - 0x30, 0xD503201F), (tp.NEW + 0x50, 0xD503201F)])[1])
    for name, kw in (('data', {}), ('data-field', {'field': 0x28}), ('data-two', {'targets': (tp.NEW_GLOBAL,
                                                                                               tp.NEW_GLOBAL + 8)}),
                     ('data-gone', {'gone': True})):
        old, new = tp.with_data(**kw)
        (d / f'{name}-old.nso').write_bytes(old)
        (d / f'{name}-new.nso').write_bytes(new)
    text, ro, data = syn.shifted_code()
    text = bytearray(text)
    from mncf.module import parse_nso
    from mncf.pattern import make_pattern
    p = make_pattern(parse_nso(syn.sample_nso()), tp.OLD, cover=4)
    chunk = syn.sample_code()[0][tp.OLD - p.place:tp.OLD - p.place + len(p.items)]
    text[syn.FUNCTION + syn.SHIFT:syn.FUNCTION + syn.SHIFT + 32] = syn.words(*([0xD503201F] * 8))
    text[0x1C00:0x1C00 + len(chunk)] = chunk
    (d / 'alike.nso').write_bytes(syn.make_nso(bytes(text), ro, data, bss=0x400, build_id=tp.NEW_ID))
    arm = syn.words(*([0xE3500000, 0xE12FFF1E, 0xE92D4010, 0xE8BD8010] * (syn.TEXT_SIZE // 16)))
    _, ro, data = syn.sample_code()
    (d / 'arm.nso').write_bytes(syn.make_nso(arm, ro, data, bss=0x400))
    text, ro, data = syn.shifted_code()
    (d / 'plain.bin').write_bytes(text + ro + data)


def port(file, old, new, out, *more):
    return ['port', '{d}/' + file, '--old', '{d}/' + old, '--new', '{d}/' + new, '-o', '{d}/' + out, '-v'] + list(more)


PORT = [
    port('cheats.mncf', 'old.nso', 'new.nso', 'p1.mncf', '--version', '1.0.1'),
    ['check', '{d}/p1.mncf', '--module', '{d}/new.nso'],
    port('cheats.mncf', 'old.nso', 'changed.nso', 'p2.mncf', '--version', '1.0.1'),
    port('cheats.mncf', 'old.nso', 'gone.nso', 'p3.mncf', '--version', '1.0.1'),
    port('cheats.mncf', 'old.nso', 'flipped.nso', 'p4.mncf', '--version', '1.0.1'),
    port('cheats.mncf', 'copied-old.nso', 'copied-new.nso', 'p5.mncf', '--version', '1.0.1'),
    port('cheats.mncf', 'copied-old.nso', 'copied-changed.nso', 'p6.mncf', '--version', '1.0.1'),
    port('data.mncf', 'data-old.nso', 'data-new.nso', 'p7.mncf', '--version', '1.0.1'),
    ['check', '{d}/p7.mncf', '--module', '{d}/data-new.nso'],
    port('field.mncf', 'data-field-old.nso', 'data-field-new.nso', 'p8.mncf', '--version', '1.0.1'),
    port('data.mncf', 'data-two-old.nso', 'data-two-new.nso', 'p9.mncf', '--version', '1.0.1'),
    port('data.mncf', 'data-gone-old.nso', 'data-gone-new.nso', 'p10.mncf', '--version', '1.0.1'),
    port('cheats.mncf', 'old.nso', 'alike.nso', 'p11.mncf', '--version', '1.0.1'),
    port('cheats.mncf', 'arm.nso', 'new.nso', 'p12.mncf'),
    port('other.mncf', 'old.nso', 'new.nso', 'p13.mncf'),
    port('other.mncf', 'old.nso', 'new.nso', 'p14.mncf', '--from', '1.0.0'),
    port('twice.mncf', 'old.nso', 'new.nso', 'p15.mncf'),
    port('cheats.mncf', 'old.nso', 'new.nso', 'p16.mncf'),
    port('cheats.mncf', 'old.nso', 'new.nso', 'p17.mncf', '--build', '1.0.0'),
    port('cheats.mncf', 'old.nso', 'new.nso', 'p18.mncf', '--build', 'next', '--version', '1.0.1'),
    port('cheats.mncf', 'old.nso', 'plain.bin', 'p19.mncf'),
    port('p1.mncf', 'new.nso', 'old.nso', 'p20.mncf', '--version', '1.0.0'),
    ['port', '{d}/cheats.mncf', '--old', '{d}/old.nso', '--new', '{d}/new.nso', '--version', '1.0.1'],
]

CASES = [('tools', tools_files, TOOLS), ('tampered', tampered, TAMPER), ('release', release_files, RELEASE),
         ('port', port_files, PORT)]


# Where format/lib/rust itself words a message other than the Python library: the reason Python's UTF-8 decoder
# gives ("invalid continuation byte") is not in the Rust library's message. The code (`encoding`) is the same.
KNOWN = [(re.compile(r'the file is not UTF-8 \((invalid start byte|invalid continuation byte|unexpected end of data) '
                     r'at byte'), 'the file is not UTF-8 (at byte')]


def clean(text, d):
    """The text without the folder's path (also as Python's repr writes it on Windows), with / for \\."""
    text = text.replace(str(d).replace('\\', '\\\\'), '<d>').replace(str(d), '<d>').replace('\\', '/')
    for rx, to in KNOWN:
        text = rx.sub(to, text)
    return text


def step(argv, d, run):
    args = [a.replace('{d}', str(d)) for a in argv]
    if args[0] == '__replace__':
        p = pathlib.Path(args[1])
        p.write_bytes(p.read_bytes().replace(args[2].encode(), args[3].encode()))
        return 0, '', ''
    if args[0] == '__copy__':
        shutil.copyfile(args[1], args[2])
        return 0, '', ''
    return run(args)


def main(binary):
    failures, steps = [], 0
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        for name, setup, argvs in CASES:
            a, b = tmp / name / 'py', tmp / name / 'rs'
            for d in (a, b):
                d.mkdir(parents=True)
                setup(d)
            for argv in argvs:
                steps += 1
                pa = step(argv, a, run_python)
                pb = step(argv, b, lambda args: run_rust(binary, args))
                norm = [tuple(clean(x, d) if isinstance(x, str) else x for x in r) for r, d in ((pa, a), (pb, b))]
                if norm[0] != norm[1]:
                    failures.append(f'{name}: {" ".join(argv)}\n  python: {norm[0]!r}\n  rust:   {norm[1]!r}')
            ta, tb = tree(a), tree(b)
            for path in sorted(set(ta) | set(tb)):
                if ta.get(path) != tb.get(path):
                    failures.append(f'{name}: the file {path} differs')
    for f in failures:
        print(f)
    print(f'{steps} steps in {len(CASES)} cases, {len(failures)} differences')
    return 1 if failures else 0


if __name__ == '__main__':
    sys.exit(main(str(pathlib.Path(sys.argv[1]).resolve())))
