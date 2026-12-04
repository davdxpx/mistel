"""`mistel port`: a file's cheats for a new build of the game, from the old build's code.

Step one, the places in the main module's code and read-only data. For each such place that a cheat names by an offset
for the old build, the original bytes around it in the old build's main, with the bytes that move between builds left
open (branch and page offsets), are searched in the new build's main. Where they are found exactly once, that is the
place in the new build, and the cheat gets its offset there, checked against `expect`. A place found by a pattern needs
nothing; the tool checks that the pattern still finds one place.

Step two, the places in main's data, such as the pointer a pointer path starts at. Such a place has no code of its own:
it is found by the code that uses it, an ADRP and the ADD, load or store that give its address, or the start of the
object it lies in and the field there. That code is searched like a place in code, and the address the same code gives
in the new build is the place there. A pointer path after the place is kept as it was.

Places in regions or at addresses, places in other modules, and raw code stay as they are and are named in the report.

Only the code modules of the player's own dump are read: the old and the new build's main, as NSO files or plain
images. Nothing else of the game, and no keys.
"""
import copy
import re
from dataclasses import dataclass, field

import mncf
from mncf import arm64
from mncf import write as writer
from mncf.evaluate import Module, find_all
from mncf.pattern import make_pattern
from mncf.values import integer, parse_bytes, parse_pattern

WHOLE = (0, 1 << 64)
OPS = (('patch', 'at'), ('write', 'at'), ('override', 'function'), ('read', 'at'), ('when', 'at'))


class PortError(ValueError):
    pass


@dataclass
class Place:
    """What became of one place of a cheat."""
    op: str                 # patch, write, override, read, when
    outcome: str            # pattern, same, moved, has, not-found, ambiguous, changed, no-pattern, data-unused,
                            # data-not-found, data-ambiguous, outside, region, address, module, no-offset,
                            # pattern-not-found, pattern-ambiguous
    old: int = None
    new: int = None
    path: bool = False      # a pointer path follows the place: kept as it was, the tool does not check it
    inside: bool = False    # a place in data found by the start of its object: as far into it as before


@dataclass
class CheatPort:
    id: str
    name: str
    places: list = field(default_factory=list)
    raw: bool = False       # it has raw code for the old build and none for the new one (kept for the old build)

    @property
    def outcome(self):
        """fits (nothing to change), ported (new offsets), or the first problem of its places"""
        bad = [p.outcome for p in self.places if p.outcome not in ('pattern', 'same', 'moved', 'has', 'region-fixed')]
        if bad:
            return bad[0]
        if self.raw and not self.places:
            return 'raw'
        return 'ported' if any(p.outcome == 'moved' for p in self.places) else 'fits'


@dataclass
class Port:
    text: str                   # the new file
    old_key: str
    new_key: str
    cheats: list                # CheatPort for each cheat, in file order
    fit: int = 0                # cheats the reader finds fit for the new build with the new main
    total: int = 0

    def count(self, outcome):
        return sum(1 for c in self.cheats if c.outcome == outcome)


def build_key(f, build_id):
    """The file's build whose main module is this build ID, or None."""
    for b in f.builds.values():
        main = b.modules.get('main')
        if main and f.platform.module_id_matches(main, build_id):
            return b.key
    return None


def _length(kind, op):
    for key in ('expect', 'bytes'):
        if isinstance(op.get(key), str) and parse_bytes(op[key]) is not None:
            return len(parse_bytes(op[key]))
    return 4


def _in_code(module, offset):
    return module.section_of(offset) in ('code', 'rodata')


def _find(module, items, section=None, limit=2):
    """Where the pattern is, up to limit places, as find_all gives them: found by the pattern's longest run of fixed
    bytes and then checked whole, which is much faster than a regular expression over a main of 50 MB."""
    m = Module(None, 0, module.image, len(module.image), module.sections)
    a0 = a1 = 0
    i = 0
    while i < len(items):
        if items[i] is None:
            i += 1
            continue
        j = i
        while j < len(items) and items[j] is not None:
            j += 1
        if j - i > a1 - a0:
            a0, a1 = i, j
        i = j
    if a1 - a0 < 4:
        return find_all(m, items, section, limit)
    # from the longest run on, as a regular expression that starts with it, so that the engine looks for that run
    # and checks the rest; the bytes before it are checked here, for the few places found
    image = module.image
    rx = re.compile(b''.join(b'.' if b is None else re.escape(bytes([b])) for b in items[a0:]), re.DOTALL)
    found, seen = [], set()
    for start, end in m.search_ranges(section):
        end = min(end, len(image))
        pos = start + a0
        while True:
            hit = rx.search(image, pos, end)
            if hit is None:
                break
            h = hit.start() - a0
            if h not in seen and all(b is None or image[h + n] == b for n, b in enumerate(items[:a0])):
                seen.add(h)
                found.append(h)
                if len(found) >= limit:
                    return found
            pos = hit.start() + 1
    return found


def _arm32(module):
    """Whether the module's code is 32-bit ARM rather than AArch64: more of ARM's function returns (bx lr, pop with pc)
    than of AArch64's ret in it."""
    end = min(len(module.image), module.text_size or module.sections.get('code', (0, len(module.image)))[1])
    code = bytes(module.image[:end])
    a64 = code.count(RET)
    a32 = code.count(bytes.fromhex('1eff2fe1')) + len(re.findall(rb'[\x80-\xff]\xbd\xe8', code))
    return a32 > a64


def _branch_signs(image, lo, hi):
    """The top bytes of B and BL in [lo, hi): their low bits are the top of the branch offset, which flips when the
    target moves to the other side of the branch."""
    out = set()
    for off in range(lo & ~3, hi, 4):
        if off + 4 <= len(image) and lo <= off + 3 < hi and (image[off + 3] & 0x7C) == 0x14:
            out.add(off + 3)
    return out


def _search(old, new, offset, length):
    """The offset in the new main of the place at `offset` in the old one: (outcome, new offset)."""
    if not _in_code(old, offset):
        return _in_data(old, new, offset, length) if old.section_of(offset) == 'data' else ('outside', None)
    p = make_pattern(old, offset, cover=min(length, 4))
    if p is None:
        n = _by_neighbour(old, new, offset, length)
        return ('found', n) if n is not None else ('no-pattern', None)
    hits = _find(new, p.items)
    if not hits:
        return _around(old, new, offset, length)
    if len(hits) > 1 or not _confirmed(old, new, offset, hits[0] + p.place, length):
        n = _by_neighbour(old, new, offset, length)
        if n is not None:
            return 'found', n
        return ('ambiguous' if len(hits) > 1 else 'not-found'), None
    return 'found', hits[0] + p.place


SURE = 7            # instructions the same next to a place (before and after it, the place left out) for a find to count
RET = bytes.fromhex('c0035fd6')


def _alike(old_image, new_image, o, n):
    """Whether the old word at o and the new one at n are the same instruction where only what moves between builds
    differs: an ADRP or ADR the same kind into the same register, a B or BL the same kind, and otherwise the bytes that
    do not move the same."""
    a, b = old_image[o:o + 4], new_image[n:n + 4]
    if len(a) < 4 or len(b) < 4:
        return False
    if a == b:
        return True
    wa, wb = int.from_bytes(a, 'little'), int.from_bytes(b, 'little')
    if (wa & 0x1F000000) == 0x10000000:                     # ADR, ADRP: the whole word but its kind and register
        return (wa & 0x9F00001F) == (wb & 0x9F00001F)
    if (wa & 0x7C000000) == 0x14000000:                     # B, BL
        return (wa & 0xFC000000) == (wb & 0xFC000000)
    x, y = _masked(old_image, o, o + 4), _masked(new_image, n, n + 4)
    return all(i is None or j is None or i == j for i, j in zip(x, y))


def _same_word(old, new, o, n):
    if o < 0 or n < 0:
        return False
    return _alike(old.image, new.image, o, n)


def _confirmed(old, new, offset, n, length):
    """Whether the code next to a place found at n is the same as next to it in the old main: SURE instructions or
    more before and after it together, or the whole function, from the return before it to the one after it. A short
    pattern can be unique in the old main and found once in the new one at code that only looks alike."""
    counts = []
    for step, o0, n0 in ((-4, offset - 4, n - 4), (4, offset + length, n + length)):
        k, end = 0, False
        while k <= SURE and _same_word(old, new, o0 + step * k, n0 + step * k):
            k += 1
            if old.image[o0 + step * (k - 1):o0 + step * (k - 1) + 4] == RET:
                end = True
                break
        counts.append((k, end))
    (before, start), (after, stop) = counts
    return before + after >= SURE or (start and stop)


NEAR = 1024         # how far from a place the code that finds it may be, in bytes
ANCHOR = 32         # the length of that code


def _masked(image, lo, hi):
    """The bytes [lo, hi) with the ones that move between builds left open."""
    moving = arm64.moving_bytes(image, lo, hi) | _branch_signs(image, lo, hi)
    return [None if i in moving else image[i] for i in range(lo, hi)]


def _same(old, new, o_lo, o_hi, n_lo):
    """Whether the old main's bytes [o_lo, o_hi) are the new main's from n_lo on, bytes that move left open."""
    n_hi = n_lo + o_hi - o_lo
    if o_lo >= o_hi:
        return True
    if n_lo < 0 or n_hi > len(new.image):
        return False
    if o_lo % 4 == 0 and n_lo % 4 == 0 and (o_hi - o_lo) % 4 == 0:
        return all(_alike(old.image, new.image, o_lo + i, n_lo + i) for i in range(0, o_hi - o_lo, 4))
    a, b = _masked(old.image, o_lo, o_hi), _masked(new.image, n_lo, n_hi)
    return all(x is None or y is None or x == y for x, y in zip(a, b))


def _by_neighbour(old, new, offset, length):
    """The place found through code near it, for a place whose own code is in the old main more than once (copies of
    a function) or is found more than once in the new one: the nearest ANCHOR bytes within NEAR bytes, in the same
    section, that are found once in the old main and once in the new one, where every byte between them and the place
    is the same in both. The place is then as far from them as before."""
    section = old.section_of(offset)
    start, end = old.sections[section]
    if section == 'code' and old.text_size is not None:
        end = min(end, old.text_size)
    end = min(end, len(old.image))
    for d in range(ANCHOR, NEAR + ANCHOR, ANCHOR):
        for lo in (offset - d, offset + length + d - ANCHOR):
            hi = lo + ANCHOR
            if lo < start or hi > end:
                continue
            items = _masked(old.image, lo, hi)
            if sum(1 for b in items if b is not None) < ANCHOR // 2 or _find(old, items) != [lo]:
                continue
            hits = _find(new, items)
            if len(hits) != 1:
                continue
            n = hits[0] + offset - lo
            if lo < offset:
                between = _same(old, new, hi, offset, hits[0] + ANCHOR)
            else:
                between = _same(old, new, offset + length, lo, n + length)
            if between:
                return n
    return None


def _around(old, new, offset, length):
    """The place found by the code around it alone, its own bytes left open: where an update changed the instruction a
    cheat expects but not the code around it, so that the report can say the code there changed."""
    start, end = old.sections[old.section_of(offset)]
    for w in (8, 16, 24, 32, 48, 64):
        lo, hi = max(start, offset - w), min(end, len(old.image), offset + length + w)
        moving = arm64.moving_bytes(old.image, lo, hi) | _branch_signs(old.image, lo, hi)
        items = [None if i in moving or offset <= i < offset + length else old.image[i] for i in range(lo, hi)]
        while items and items[0] is None:
            items.pop(0)
            lo += 1
        while items and items[-1] is None:
            items.pop()
        if sum(1 for b in items if b is not None) < 8 or _find(old, items) != [lo]:
            continue
        hits = _find(new, items)
        if len(hits) == 1 and _confirmed(old, new, offset, hits[0] + offset - lo, length):
            return 'found', hits[0] + offset - lo
        return 'not-found', None
    return 'not-found', None


REACH = 16          # instructions after an ADRP in which the code adds the low bits of the address to its page
FIELDS = 16         # instructions after that in which it uses the fields of an object there
FIELD = 0x8000      # how far a field may lie after the start of its object, in bytes (an LDR of 8 bytes reaches 32 KB)
OBJECT = 0x1000     # how far a place in data may lie after the start of the object it is found by, in bytes
REFERENCES = 12     # code that uses a place in data, at most, looked for in the new main
AGREE = 3           # places of that code in the new main that give the same new place, for the search to end early
_ADRP = re.compile(rb'[\x90\xb0\xd0\xf0]')      # the top byte of an ADRP


def _adrps(module):
    """Every ADRP in the module's code, by the page it gives: {page: [(offset, register)]}. Made once per module."""
    pages = module.__dict__.get('_adrps')
    if pages is not None:
        return pages
    pages = {}
    image = module.image
    start, end = module.sections.get('code', (0, len(image)))
    if module.text_size is not None:
        end = min(end, module.text_size)
    for m in _ADRP.finditer(image, start + 3, min(end, len(image))):
        off = m.start() - 3
        if off % 4:
            continue
        w = arm64.word(image, off)
        pages.setdefault(arm64.pc_relative_target(w, off), []).append((off, w & 31))
    module.__dict__['_adrps'] = pages
    return pages


def _signed(value, bits):
    return value - (1 << bits) if value & (1 << (bits - 1)) else value


def _is_add(w):
    return (w & 0x7F800000) == 0x11000000 and not w & (1 << 22)       # ADD (immediate), not shifted


def _offset(w):
    """(base register, offset, the bits of the word that hold the offset) of an instruction that adds an offset to a
    base register: ADD (immediate, not shifted), and loads and stores with an unsigned, an unscaled or a pair offset.
    None for any other instruction."""
    if _is_add(w):
        return (w >> 5) & 31, (w >> 10) & 0xFFF, 0xFFF << 10
    if (w & 0x3B000000) == 0x39000000:                      # LDR, STR and their kinds, unsigned offset
        scale = 4 if w & (1 << 26) and w & (1 << 23) else w >> 30
        return (w >> 5) & 31, ((w >> 10) & 0xFFF) << scale, 0xFFF << 10
    if (w & 0x3B200C00) == 0x38000000:                      # LDUR, STUR and their kinds
        return (w >> 5) & 31, _signed((w >> 12) & 0x1FF, 9), 0x1FF << 12
    if (w & 0x3B800000) == 0x29000000:                      # LDP, STP, signed offset
        scale = 2 + (w >> 30) if w & (1 << 26) else 2 + (w >> 31)
        return (w >> 5) & 31, _signed((w >> 15) & 0x7F, 7) << scale, 0x7F << 15
    return None


def _is_branch(w):
    return (w & 0x7C000000) == 0x14000000 or (w & 0xFE000000) == 0x54000000 or \
        (w & 0x7E000000) in (0x34000000, 0x36000000) or (w & 0xFE000000) == 0xD6000000


def _sets(w, reg):
    """Whether the instruction sets reg, as far as these tools need it: its low five bits name reg, and it is not a
    store (loads and stores have bit 27 set and bit 25 clear, and a store has bit 22 clear)."""
    return (w & 31) == reg and not ((w & 0x0A000000) == 0x08000000 and not w & (1 << 22))


def _use(image, adrp, reg):
    """(offset, low bits) of the instruction after the ADRP at adrp that adds the low bits of an address to its page in
    reg: an ADD, or a load or store with an unsigned offset. None where reg is set anew or a branch comes first."""
    for off in range(adrp + 4, min(adrp + 4 * (REACH + 1), len(image) - 3), 4):
        w = arm64.word(image, off)
        o = _offset(w)
        if o is not None and o[0] == reg and (_is_add(w) or (w & 0x3B000000) == 0x39000000):
            return off, o[1]
        if _is_branch(w) or _sets(w, reg):
            return None
    return None


def _fields(image, add):
    """(offset, field offset) of each load or store after the ADD at add that takes its result as the base, until that
    register is set anew or a branch comes."""
    reg = arm64.word(image, add) & 31
    out = []
    for off in range(add + 4, min(add + 4 * (FIELDS + 1), len(image) - 3), 4):
        w = arm64.word(image, off)
        o = _offset(w)
        if o is not None and o[0] == reg and not _is_add(w):
            out.append((off, o[1]))
        if _is_branch(w) or _sets(w, reg):
            break
    return out


def _references(module, target):
    """The code in the module that gives the address target: (offset of the ADRP, offset of the instruction that adds
    the low bits, offset of the load or store that adds the offset of a field, or None), for every ADRP to its page
    that is used for it, and every ADRP and ADD that give the start of an object whose field at target is used."""
    out = []
    image = module.image
    for page in range(max(0, target - FIELD) & ~0xFFF, (target & ~0xFFF) + 0x1000, 0x1000):
        for adrp, reg in _adrps(module).get(page, ()):
            use = _use(image, adrp, reg)
            if use is None:
                continue
            at = page + use[1]
            if at == target:
                out.append((adrp, use[0], None))
            elif at < target and _is_add(arm64.word(image, use[0])):
                for field, k in _fields(image, use[0]):
                    if at + k == target:
                        out.append((adrp, use[0], field))
                        break
    out.sort(key=lambda ref: ref[2] is not None)          # the code that gives the address itself first
    return out


def _object_of(module, target):
    """The start of the object a place in data lies in, as far as the code shows it: the last address before it, less
    than OBJECT bytes before it, that an ADRP and an ADD give. None where there is none."""
    best = None
    for page in range(max(0, target - OBJECT) & ~0xFFF, (target & ~0xFFF) + 0x1000, 0x1000):
        for adrp, reg in _adrps(module).get(page, ()):
            use = _use(module.image, adrp, reg)
            if use is not None and _is_add(arm64.word(module.image, use[0])) and \
                    target - OBJECT < page + use[1] < target and (best is None or page + use[1] > best):
                best = page + use[1]
    return best


def _reference_in(old, new, adrp, use, field):
    """The address that the code at adrp..use (..field) of the old main gives in the new one, where that code is found
    there and is the same ADRP and the same kinds of instructions, with the same registers; or None."""
    end = (use if field is None else field) + 4
    outcome, n = _search(old, new, adrp, end - adrp)
    if n is None or n + end - adrp > len(new.image):
        return None
    a0, a1 = arm64.word(old.image, adrp), arm64.word(new.image, n)
    if not arm64.is_adrp(a1) or (a0 & 31) != (a1 & 31):
        return None
    address = arm64.pc_relative_target(a1, n)
    for at in (use, field):
        if at is None:
            continue
        w0, w1 = arm64.word(old.image, at), arm64.word(new.image, n + at - adrp)
        o0, o1 = _offset(w0), _offset(w1)
        if o1 is None or (w0 & ~o0[2]) != (w1 & ~o1[2]):
            return None
        address += o1[1]
    return address


def _in_data(old, new, offset, length):
    """A place in main's data found by the code that uses it: each ADRP and ADD or load or store that gives its address
    in the old main, or the start of an object and the field at the place, is searched in the new one like a place in
    code, and the address the same code gives there is the place in the new build, where every such code that is found
    gives the same. Where no code uses the place, the start of the object it lies in is found the same way, and the
    place is as far into it as before (outcome object). Many cheats start at the same place (a pointer to the game's
    state), so each place is searched once per pair of mains."""
    memo = new.__dict__.setdefault('_in_data', {})
    if offset not in memo or memo[offset][0] is not old:
        memo[offset] = old, _data_search(old, new, offset)
    outcome, n = memo[offset][1]
    if n is not None and (new.section_of(n) != 'data' or new.section_of(n + length - 1) != 'data'):
        return 'data-not-found', None
    return outcome, n


def _agree(old, new, refs):
    found = {}
    for ref in refs[:REFERENCES]:
        n = _reference_in(old, new, *ref)
        if n is not None:
            found[n] = found.get(n, 0) + 1
            if len(found) > 1:
                return 'data-ambiguous', None
            if found[n] >= AGREE:
                break
    if not found:
        return 'data-not-found', None
    return 'found', next(iter(found))


def _data_search(old, new, offset):
    refs = _references(old, offset)
    if refs:
        return _agree(old, new, refs)
    start = _object_of(old, offset)
    if start is None:
        return 'data-unused', None
    outcome, n = _agree(old, new, _references(old, start))
    return ('object', n + offset - start) if n is not None else (outcome, None)


def _expect_at(new, offset, op):
    """Whether the new main holds a patch's or an override's `expect` at offset (writes and reads have none to check)."""
    want = parse_bytes(op.get('expect')) if isinstance(op.get('expect'), str) else None
    if want is None:
        return True
    have = new.image[offset:offset + len(want)]
    done = parse_bytes(op.get('bytes')) if isinstance(op.get('bytes'), str) else None
    return have == want or (done is not None and have == done)


def _place(kind, op, key, old, new, old_key, new_key, keys):
    """Ports one location table op[key] in place; returns its Place."""
    loc = op.get(key)
    if not isinstance(loc, dict):
        return Place(kind, 'no-offset')
    if 'address' in loc:
        return Place(kind, 'address')
    if 'region' in loc:
        return Place(kind, 'region' if 'offsets' in loc else 'region-fixed')
    if loc.get('module') != 'main':
        return Place(kind, 'module')
    if 'find' in loc:
        items = parse_pattern(loc['find'])
        hits = _find(new, items, loc.get('section')) if items else []
        return Place(kind, 'pattern' if len(hits) == 1 else 'pattern-not-found' if not hits else 'pattern-ambiguous')
    length = 8 if 'path' in loc else _length(kind, op)     # a pointer path starts with a pointer
    path = 'path' in loc
    if 'offsets' in loc:
        offsets = loc['offsets']
        if new_key in offsets:
            return Place(kind, 'has', offsets.get(old_key), offsets[new_key])
        if old_key not in offsets:
            return Place(kind, 'no-offset')
        o = integer(offsets[old_key])
        outcome, n = _search(old, new, o, length)
        if n is None:
            return Place(kind, outcome, o)
        if kind in ('patch', 'override') and not _expect_at(new, n, op):
            return Place(kind, 'changed', o, n)
        offsets[new_key] = n
        return Place(kind, 'moved' if n != o else 'same', o, n, path, outcome == 'object')
    o = integer(loc.get('offset', 0))
    if kind in ('patch', 'override') and _in_code(new, o) and _expect_at(new, o, op) and \
            old.image[o:o + length] == new.image[o:o + length]:
        return Place(kind, 'same', o, o)
    outcome, n = _search(old, new, o, length)
    if n is None:
        return Place(kind, outcome, o)
    if kind in ('patch', 'override') and not _expect_at(new, n, op):
        return Place(kind, 'changed', o, n)
    if n == o:
        return Place(kind, 'same', o, n, path, outcome == 'object')
    # a fixed offset that moved: per build from now on, the same for every build the file had
    loc.pop('offset', None)
    rest = {k: v for k, v in loc.items() if k != 'module'}
    loc.clear()
    loc['module'] = 'main'
    loc['offsets'] = {**{k: o for k in keys}, new_key: n}
    loc.update(rest)
    return Place(kind, 'moved', o, n, path, outcome == 'object')


def port(data, old, new, old_key=None, new_key=None, version=None):
    """The file of bytes `data` for the build of the code module `new`, from the build of `old` (CodeModule each)."""
    f = mncf.load(data)
    if not new.short_id:
        raise PortError('the new main names no build ID: give an NSO file')
    for which, m in (('old', old), ('new', new)):
        if _arm32(m):
            raise PortError(f'the {which} main is 32-bit ARM code: mistel port finds places in AArch64 code only (a game '
                            f'that moved from 32 to 64 bits in an update was compiled anew, and no place can be found by '
                            f'its code)')
    old_key = old_key or (build_key(f, old.short_id) if old.short_id else None)
    if old_key is None or old_key not in f.builds:
        raise PortError('the file has no build of the old main' + (f' ({old.short_id})' if old.short_id else '') +
                        ': give --from with the build key')
    doc = copy.deepcopy(f.doc)
    have = build_key(f, new.short_id)
    if have is not None:
        new_key = have
    else:
        new_key = new_key or version or new.short_id
        if new_key in f.builds:
            raise PortError(f'the file has a build {new_key!r} for another main already: give --build')
        entry = {'modules': {'main': new.short_id}}
        if version and version != new_key:
            entry = {'version': version, **entry}
        doc.setdefault('builds', {})[new_key] = entry
    keys = list(f.builds)
    cheats = []
    for c, table in zip(f.cheats, doc['cheat']):
        cp = CheatPort(c.id, c.name or c.id)
        if c.problem:
            cp.places.append(Place('cheat', 'invalid'))
            cheats.append(cp)
            continue
        for kind, key in OPS:
            for op in table.get(kind, []):
                cp.places.append(_place(kind, op, key, old, new, old_key, new_key, keys))
                if kind == 'when' and isinstance(op.get('value'), dict) and 'at' in op['value']:
                    cp.places.append(_place(kind, op['value'], 'at', old, new, old_key, new_key, keys))
        raws = {r.build for r in c.raw}
        cp.raw = old_key in raws and new_key not in raws
        cheats.append(cp)
    text = writer.dumps(doc)
    ported = mncf.load(text.encode())
    rt = mncf.Runtime(ported.platform.name, modules={'main': new.reader_module()},
                      regions={r: WHOLE for r in ported.platform.regions})
    ev = mncf.evaluate(ported, rt)
    fit = sum(1 for r in ev.cheats if r.state != 'refused')
    return Port(text, old_key, new_key, cheats, fit, len(ev.cheats))


WORDS = {
    'fits': 'fits as it is',
    'ported': 'ported',
    'not-found': 'the code around its place is not in the new build',
    'ambiguous': 'the code around its place is in the new build more than once',
    'changed': 'its place is found, but the code there is not what it expects',
    'no-pattern': 'the code around its place is not unique even in the old build',
    'data-unused': 'no code in the old build uses its place in data, or the start of an object it lies in (a place in a '
                   'memory pool, for example)',
    'data-not-found': 'the code that uses its place in data is not in the new build',
    'data-ambiguous': 'the code that uses its place in data gives other places in the new build',
    'outside': 'its place is outside the old main',
    'region': 'a place in a region with an offset for each build: not ported',
    'address': 'a fixed address: not ported',
    'module': 'a place in a module other than main: not ported',
    'no-offset': 'no offset for the old build',
    'pattern-not-found': 'its pattern is not in the new build',
    'pattern-ambiguous': 'its pattern is in the new build more than once',
    'invalid': 'the cheat breaks a rule of the spec',
    'raw': 'only raw code, for the old build: not ported yet (step 3)',
}
