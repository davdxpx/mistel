"""Tests of mistel port on made-up code modules: a build and a later one whose code moved, and cheats of each kind of
place."""
import contextlib
import io
import pathlib
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'tools'))
sys.path.insert(0, str(ROOT / 'format' / 'lib' / 'python' / 'tests'))

from mistel import cli, port  # noqa: E402  (finds the mncf library of this checkout)
import mncf  # noqa: E402
import synthetic as syn  # noqa: E402
from mncf.module import parse_nso  # noqa: E402

NEW_ID = 'FEDCBA9876543210'
OLD = syn.STR_W8                    # str w8, [x19, #0x10] in the old build
NEW = syn.STR_W8 + syn.SHIFT        # the same instruction in the new one

FILE = f'''format = "mncf/1"
name = "Port example"
extensions = {{ optional = ["raw/1"] }}

[game]
platform = "switch"
id = "{syn.GAME_ID}"

[builds."1.0.0"]
modules = {{ main = "{syn.BUILD_ID}" }}

[[cheat]]
id = "money"
name = "Money"
# a place in code with an offset for its build

  [[cheat.patch]]
  at = {{ module = "main", offsets = {{ "1.0.0" = 0x{OLD:X} }} }}
  expect = "68 12 00 B9"
  bytes = "69 12 00 B9"

[[cheat]]
id = "branch"
name = "Branch away"

  [[cheat.patch]]
  at = {{ module = "main", offset = 0x{syn.BL:X} }}
  expect = "40 00 00 94"
  bytes = "00 01 00 14"

[[cheat]]
id = "by-pattern"
name = "By pattern"

  [[cheat.patch]]
  at = {{ module = "main", find = "68 12 00 B9 40 00 00 94" }}
  expect = "68 12 00 B9"
  bytes = "69 12 00 B9"

[[cheat]]
id = "data-flag"
name = "Data flag"

  [[cheat.write]]
  at = {{ module = "main", offsets = {{ "1.0.0" = 0x{syn.DATA + 0x10:X} }} }}
  type = "u32"
  value = 1

[[cheat]]
id = "heap"
name = "Heap value"

  [[cheat.write]]
  at = {{ region = "heap", offset = 0x40 }}
  type = "u32"
  value = 65535

[[cheat]]
id = "raw-only"
name = "Raw only"

  [[cheat.raw]]
  syntax = "atmosphere"
  build = "1.0.0"
  code = "04000000 00001008 B9001269"
'''


def old_module():
    return parse_nso(syn.sample_nso())


def new_module(change=None):
    text, ro, data = syn.shifted_code()
    if change:
        text = bytearray(text)
        for at, word in change:
            text[at:at + 4] = syn.words(word)
        text = bytes(text)
    return parse_nso(syn.make_nso(text, ro, data, bss=0x400, build_id=NEW_ID))


def copied(change=None):
    """The old module with the code around the money place copied to 0x1400, so that no pattern finds it in the old
    main, and the new module made the same way, SHIFT bytes later (the words in change replaced there)."""
    text, ro, data = syn.sample_code()
    text = bytearray(text)
    text[0x1400:0x1400 + 0xC0] = text[syn.FUNCTION - 0x50:syn.FUNCTION + 0x70]
    later = bytearray(syn.words(*(syn.FILLER * 2)[:syn.SHIFT // 4]) + bytes(text[:syn.TEXT_SIZE - syn.SHIFT]))
    for at, word in change or ():
        later[at:at + 4] = syn.words(word)
    return (parse_nso(syn.make_nso(bytes(text), ro, data, bss=0x400)),
            parse_nso(syn.make_nso(bytes(later), ro, data, bss=0x400, build_id=NEW_ID)))


GLOBAL = syn.DATA + 0x10           # a place in the old build's data: a pointer to the game's state
NEW_DATA = 0x4000                   # where data starts in the new build, whose read-only data is a page longer
NEW_GLOBAL = NEW_DATA + 0x18        # the same place there, after a value the new build added before it
USERS = (0x1100, 0x1180)            # functions that use it: one loads the pointer, one takes its address


def adrp(reg, pc, target):
    imm = ((target & ~0xFFF) - (pc & ~0xFFF)) >> 12
    return 0x90000000 | (imm & 3) << 29 | (imm >> 2 & 0x7FFFF) << 5 | reg


def user(text, at, target, add=False, field=0x24):
    """A function at `at` that loads the pointer at target and reads a field of what it points to, or with add takes
    the address of the object at target and reads its field: adrp x8; ldr x8, [x8, #lo] or add x8, x8, #lo;
    ldr w0, [x8, #field]; ret."""
    lo = target & 0xFFF
    use = 0x91000108 | lo << 10 if add else 0xF9400108 | (lo // 8) << 10
    text[at:at + 28] = syn.words(0xA9BF7BFD, 0x910003FD, adrp(8, at + 8, target), use, 0xB9400100 | field // 4 << 10,
                                 0xA8C17BFD, 0xD65F03C0)


def with_data(targets=(NEW_GLOBAL, NEW_GLOBAL), gone=False, field=0x24):
    """The old module with USERS of GLOBAL, and a new one whose code moved by SHIFT and whose data moved to NEW_DATA,
    with USERS of targets there (or none, with gone), the second one reading the object's field at field."""
    text, ro, data = syn.sample_code()
    text = bytearray(text)
    for at, add in zip(USERS, (False, True)):
        user(text, at, GLOBAL, add)
    later = bytearray(syn.words(*(syn.FILLER * 2)[:syn.SHIFT // 4]) + bytes(text[:syn.TEXT_SIZE - syn.SHIFT]))
    for at, add, target in zip(USERS, (False, True), targets):
        if gone:
            later[at + syn.SHIFT:at + syn.SHIFT + 28] = syn.words(*([0xD503201F] * 7))
        else:
            user(later, at + syn.SHIFT, target, add, field if add else 0x24)
    return (parse_nso(syn.make_nso(bytes(text), ro, data, bss=0x400)),
            parse_nso(syn.make_nso(bytes(later), ro + bytes(0x1000), data, bss=0x400, build_id=NEW_ID)))


DATA_FILE = FILE.replace('''[[cheat]]
id = "heap"''', f'''[[cheat]]
id = "state"
name = "Through a pointer"

  [[cheat.write]]
  at = {{ module = "main", offset = 0x{GLOBAL:X}, path = [0x24] }}
  type = "u32"
  value = 9

[[cheat]]
id = "unused"
name = "A place no code uses"

  [[cheat.write]]
  at = {{ module = "main", offsets = {{ "1.0.0" = 0x{syn.DATA + 8:X} }} }}
  type = "u32"
  value = 1

[[cheat]]
id = "heap"''')


class PortTest(unittest.TestCase):
    def test_places_move_with_the_code(self):
        p = port.port(FILE.encode(), old_module(), new_module(), version='1.0.1')
        by = {c.id: c for c in p.cheats}
        self.assertEqual((p.old_key, p.new_key), ('1.0.0', '1.0.1'))
        self.assertEqual(by['money'].outcome, 'ported')
        self.assertEqual((by['money'].places[0].old, by['money'].places[0].new), (OLD, NEW))
        self.assertEqual(by['branch'].outcome, 'ported')
        self.assertEqual(by['by-pattern'].outcome, 'fits')
        self.assertEqual(by['data-flag'].outcome, 'data-unused')
        self.assertEqual(by['heap'].outcome, 'fits')
        self.assertTrue(by['raw-only'].raw)
        f = mncf.load(p.text.encode())
        self.assertEqual(f.builds['1.0.1'].modules, {'main': NEW_ID})
        money = f.cheat('money').ops[0].at
        self.assertEqual(money.offsets, {'1.0.0': OLD, '1.0.1': NEW})
        branch = f.cheat('branch').ops[0].at
        self.assertEqual(branch.offsets, {'1.0.0': syn.BL, '1.0.1': syn.BL + syn.SHIFT})   # a fixed offset that moved
        # the reader finds the ported places in the new build, with their original bytes
        ev = mncf.evaluate(f, mncf.Runtime('switch', modules={'main': new_module().reader_module()},
                                           regions={'heap': port.WHOLE}))
        states = {c.id: (c.state, c.reason) for c in ev.cheats}
        self.assertEqual(ev.build, '1.0.1')
        self.assertEqual(states['money'], ('off', ''))
        self.assertEqual(states['branch'], ('off', ''))
        self.assertEqual(states['data-flag'][1], 'build-unknown')
        self.assertEqual(states['raw-only'][1], 'build-unknown')

    def test_changed_code_is_not_taken(self):
        # the update changed the instruction itself (str w8 at another field now): the place is found by the code around it, but the
        # cheat would patch other code than it expects
        p = port.port(FILE.encode(), old_module(), new_module([(NEW, 0xB9001688)]), version='1.0.1')
        by = {c.id: c for c in p.cheats}
        self.assertEqual(by['money'].outcome, 'changed')
        self.assertEqual(by['by-pattern'].outcome, 'pattern-not-found')
        self.assertNotIn('1.0.1', mncf.load(p.text.encode()).cheat('money').ops[0].at.offsets)

    def test_code_around_the_place_is_gone(self):
        change = [(NEW - 8 + i, 0xD503201F) for i in range(0, 0x20, 4)]
        p = port.port(FILE.encode(), old_module(), new_module(change), version='1.0.1')
        self.assertEqual({c.id: c.outcome for c in p.cheats}['money'], 'not-found')

    def test_a_call_whose_target_moved_to_the_other_side(self):
        # the bl after the place called forward in the old build and calls backward in the new one: its top byte
        # changed with the sign of its offset, and the code around the place is found all the same
        new = new_module([(syn.BL + syn.SHIFT, 0x97FFFF00)])
        self.assertEqual(port._around(old_module(), new, OLD, 4), ('found', NEW))

    def test_copies_of_the_code(self):
        # the code around the place is in the old main twice: no pattern finds it, the unique code near it does, with
        # every byte between them the same
        old, new = copied()
        self.assertIsNone(port.make_pattern(old, OLD, cover=4))
        p = port.port(FILE.encode(), old, new, version='1.0.1')
        money = {c.id: c for c in p.cheats}['money']
        self.assertEqual(money.outcome, 'ported')
        self.assertEqual((money.places[0].old, money.places[0].new), (OLD, NEW))

    def test_copies_of_the_code_that_changed_between(self):
        # the same, but the new build changed an instruction between the place and the unique code on each side
        old, new = copied([(NEW - 0x30, 0xD503201F), (NEW + 0x50, 0xD503201F)])
        p = port.port(FILE.encode(), old, new, version='1.0.1')
        self.assertEqual({c.id: c.outcome for c in p.cheats}['money'], 'no-pattern')

    def test_a_place_in_data_found_by_the_code_that_uses_it(self):
        old, new = with_data()
        self.assertEqual(port._references(old, GLOBAL), [(USERS[0] + 8, USERS[0] + 12, None),
                                                         (USERS[1] + 8, USERS[1] + 12, None)])
        p = port.port(DATA_FILE.encode(), old, new, version='1.0.1')
        by = {c.id: c for c in p.cheats}
        self.assertEqual(by['data-flag'].outcome, 'ported')
        self.assertEqual((by['data-flag'].places[0].old, by['data-flag'].places[0].new), (GLOBAL, NEW_GLOBAL))
        self.assertEqual(by['state'].outcome, 'ported')
        self.assertTrue(by['state'].places[0].path)
        self.assertEqual(by['unused'].outcome, 'data-unused')
        f = mncf.load(p.text.encode())
        self.assertEqual(f.cheat('data-flag').ops[0].at.offsets, {'1.0.0': GLOBAL, '1.0.1': NEW_GLOBAL})
        state = f.cheat('state').ops[0].at
        self.assertEqual((state.offsets, state.path), ({'1.0.0': GLOBAL, '1.0.1': NEW_GLOBAL}, [0x24]))

    def test_a_field_of_an_object_in_data(self):
        # the second function takes the address of the object at GLOBAL and reads its field at 0x24; in the new build
        # that field is at 0x28. A place no code uses is found by the start of its object, as far into it as before.
        old, new = with_data(field=0x28)
        self.assertEqual(port._references(old, GLOBAL + 0x24), [(USERS[1] + 8, USERS[1] + 12, USERS[1] + 16)])
        self.assertEqual(port._data_search(old, new, GLOBAL + 0x24), ('found', NEW_GLOBAL + 0x28))
        self.assertEqual(port._references(old, GLOBAL + 0x30), [])
        self.assertEqual(port._data_search(old, new, GLOBAL + 0x30), ('object', NEW_GLOBAL + 0x30))
        self.assertEqual(port._data_search(old, new, syn.DATA + 8), ('data-unused', None))     # before the object
        field = DATA_FILE.replace(f'0x{syn.DATA + 8:X}', f'0x{GLOBAL + 0x30:X}')
        p = port.port(field.encode(), old, new, version='1.0.1')
        unused = {c.id: c for c in p.cheats}['unused']
        self.assertEqual((unused.outcome, unused.places[0].new, unused.places[0].inside), ('ported', NEW_GLOBAL + 0x30,
                                                                                          True))

    def test_code_that_uses_a_place_in_data_gives_two_places(self):
        # one of the functions uses another place in the new build: which one is the cheat's is not known
        old, new = with_data((NEW_GLOBAL, NEW_GLOBAL + 8))
        p = port.port(DATA_FILE.encode(), old, new, version='1.0.1')
        self.assertEqual({c.id: c.outcome for c in p.cheats}['data-flag'], 'data-ambiguous')

    def test_code_that_uses_a_place_in_data_is_gone(self):
        old, new = with_data(gone=True)
        p = port.port(DATA_FILE.encode(), old, new, version='1.0.1')
        self.assertEqual({c.id: c.outcome for c in p.cheats}['data-flag'], 'data-not-found')

    def test_the_search_finds_what_find_all_finds(self):
        m = old_module()
        whole = port.Module(None, 0, m.image, len(m.image), m.sections)
        for lo, hi, open_first in ((syn.FUNCTION, syn.FUNCTION + 8, False), (syn.FUNCTION - 4, syn.FUNCTION + 16, True),
                                   (0x400, 0x404, False), (0x1800, 0x1808, True), (0x200, 0x220, False)):
            items = list(m.image[lo:hi])
            if open_first:
                items[0] = None
            self.assertEqual(port._find(m, items, None, 5), port.find_all(whole, items, None, 5))

    def test_a_short_pattern_at_code_that_only_looks_alike(self):
        # the new build lost the money function, and the bytes of its pattern are in it once at other code: the pattern
        # finds them, but the code next to them is not the code next to the place, so the place is not taken
        old = old_module()
        p = port.make_pattern(old, OLD, cover=4)
        chunk = old.image[OLD - p.place:OLD - p.place + len(p.items)]
        self.assertLess(len(chunk), 4 * port.SURE)
        text, ro, data = syn.shifted_code()
        text = bytearray(text)
        text[syn.FUNCTION + syn.SHIFT:syn.FUNCTION + syn.SHIFT + 32] = syn.words(*([0xD503201F] * 8))
        text[0x1C00:0x1C00 + len(chunk)] = chunk
        new = parse_nso(syn.make_nso(bytes(text), ro, data, bss=0x400, build_id=NEW_ID))
        self.assertEqual(port._find(new, p.items), [0x1C00])
        got = port.port(FILE.encode(), old, new, version='1.0.1')
        self.assertEqual({c.id: c.outcome for c in got.cheats}['money'], 'not-found')

    def test_32_bit_code(self):
        # a game whose first build was 32-bit ARM code: no place can be found by code in a 64-bit later build
        text = syn.words(*([0xE3500000, 0xE12FFF1E, 0xE92D4010, 0xE8BD8010] * (syn.TEXT_SIZE // 16)))
        _, ro, data = syn.sample_code()
        arm = parse_nso(syn.make_nso(text, ro, data, bss=0x400))
        with self.assertRaisesRegex(port.PortError, '32-bit ARM'):
            port.port(FILE.encode(), arm, new_module())

    def test_the_build_must_be_known(self):
        other = FILE.replace(syn.BUILD_ID, '1111111111111111')
        with self.assertRaises(port.PortError):
            port.port(other.encode(), old_module(), new_module())
        p = port.port(other.encode(), old_module(), new_module(), old_key='1.0.0')
        self.assertEqual(p.new_key, NEW_ID)

    def test_a_build_the_file_has_already(self):
        twice = FILE.replace(f'[builds."1.0.0"]\nmodules = {{ main = "{syn.BUILD_ID}" }}\n',
                             f'[builds."1.0.0"]\nmodules = {{ main = "{syn.BUILD_ID}" }}\n\n'
                             f'[builds."1.0.1"]\nmodules = {{ main = "{NEW_ID}" }}\n')
        p = port.port(twice.encode(), old_module(), new_module())
        self.assertEqual(p.new_key, '1.0.1')
        self.assertEqual({c.id: c.outcome for c in p.cheats}['money'], 'ported')

    def test_cli(self):
        with tempfile.TemporaryDirectory() as d:
            d = pathlib.Path(d)
            (d / 'cheats.mncf').write_text(FILE, encoding='utf-8', newline='\n')
            (d / 'old.nso').write_bytes(syn.sample_nso())
            text, ro, data = syn.shifted_code()
            (d / 'new.nso').write_bytes(syn.make_nso(text, ro, data, bss=0x400, build_id=NEW_ID))
            out = io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
                code = cli.main(['port', str(d / 'cheats.mncf'), '--old', str(d / 'old.nso'), '--new', str(d / 'new.nso'),
                                 '--version', '1.0.1', '-v'])
            self.assertEqual(code, 0, out.getvalue())
            self.assertIn('2 ported, 2 fit as they are, 2 not', out.getvalue())
            self.assertIn('data-flag: no code in the old build uses its place in data, or the start', out.getvalue())
            self.assertIn('raw-only: only raw code, for the old build: not ported yet (step 3)', out.getvalue())
            self.assertTrue((d / 'cheats.ported.mncf').is_file())


if __name__ == '__main__':
    unittest.main()
