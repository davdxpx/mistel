import { describe, expect, it } from 'vitest';
import type { Index } from '../library/types';
import {
  afterCell, beforeCell, blockers, canAccept, canLeave, fileChoices, fitsAfter, howText, kindOf, kinds, pickFrom, pickTo,
  placeFacts, placeText, progressShare, progressText, samePath, savedName, shown, step, subLine, summary, tabKey, tabTitle, takeList,
  undecided, versionNamed, versionsFor, writeWords, type Version,
} from './model';
import type { CheatView, How, PlaceView, PortView } from './types';

const GAME = '0100000000ABC000';
const OLD = '0123456789ABCDEF';
const NEW = 'FEDCBA9876543210';

const how = (over: Partial<How> = {}): How => ({ by: '', alike: null, function: false, via: null, agree: null, into: null, ...over });

function place(over: Partial<PlaceView> = {}): PlaceView {
  return {
    op: 'patch', outcome: 'moved', old: '0x400', new: '0x1400', path: false, inside: false, how: how({ by: 'code', alike: 9 }),
    section: 'code', expect: '68 12 00 B9', oldBytes: '68 12 00 B9', newBytes: '68 12 00 B9', listed: 'place',
    oldListing: [], newListing: [], ...over,
  };
}

function cheat(index: number, over: Partial<CheatView> = {}): CheatView {
  return {
    index, id: `c${index}`, name: `Cheat ${index}`, group: null, outcome: 'ported', words: 'ported', good: true, changes: true,
    fitBefore: false, fitAfter: true, reason: '', raw: false, places: [place()], ...over,
  };
}

/** A made-up port: code, pattern, data, a cheat that fits as it is, code changed, a pool. */
function view(): PortView {
  const cheats = [
    cheat(0),
    cheat(1, { outcome: 'fits', changes: false, fitBefore: true, places: [place({ outcome: 'pattern', old: '0x800', new: '0x1800', how: how({ by: 'pattern' }) })] }),
    cheat(2, {
      places: [place({
        op: 'write', old: '0x31A8', new: '0x51A8', section: 'data', path: true, expect: null, listed: 'uses',
        how: how({ by: 'uses', via: ['0x300', '0x1300'], agree: [3, 12] }),
        newListing: [{ addr: '001300', text: 'adrp x8, $+0x4000', bytes: '', mark: false }, { addr: '001304', text: 'ldr x9, [x8, #0x1a8]', bytes: '', mark: true }],
      })],
    }),
    cheat(3, { outcome: 'fits', changes: false, fitBefore: true, places: [place({ outcome: 'has', how: how({ by: 'file' }) })] }),
    cheat(4, { outcome: 'changed', good: false, fitAfter: false, reason: 'expect-mismatch', words: 'its place is found, but the code there is not what it expects', places: [place({ outcome: 'changed', newBytes: '41 00 03 8B', how: how({ by: 'around', alike: 8 }) })] }),
    cheat(5, { outcome: 'data-unused', good: false, changes: false, fitAfter: false, reason: 'build-unknown', places: [place({ op: 'write', outcome: 'data-unused', new: null, section: 'data', how: how(), listed: '' })] }),
  ];
  return {
    file: 'lumen-drift.mncf', name: 'Lumen Drift', gameId: GAME, gameName: 'Lumen Drift', added: true, signed: false,
    old: { key: '1.0.2', version: '1.0.2', buildId: OLD }, new: { key: '1.1.0', version: '1.1.0', buildId: NEW },
    cheats, before: 2, fit: 4, total: 6,
  };
}

describe('the kinds a port shows', () => {
  it('names how each cheat was found, or what went wrong', () => {
    expect(view().cheats.map(kindOf)).toEqual(['code', 'pattern', 'data', 'as-is', 'changed', 'data-unused']);
  });

  it('counts every kind there is, good ones first', () => {
    const k = kinds(view());
    expect(k.map((x) => [x.value, x.count])).toEqual([
      ['all', 6], ['pattern', 1], ['code', 1], ['data', 1], ['as-is', 1], ['changed', 1], ['data-unused', 1],
    ]);
    expect(k.find((x) => x.value === 'changed')?.fit).toBe('bad');
    expect(k.find((x) => x.value === 'code')?.label).toBe('By the code around it');
  });

  it('filters the list and steps through it with J and K', () => {
    const v = view();
    expect(shown(v, 'changed').map((c) => c.index)).toEqual([4]);
    const all = shown(v, 'all');
    expect(step(all, 0, 1)).toBe(1);
    expect(step(all, 5, 1)).toBe(5);
    expect(step(all, 0, -1)).toBe(0);
    expect(step(shown(v, 'data'), 0, 1)).toBe(2);
  });
});

describe('decisions', () => {
  it('takes the cheats that fit and changed, unless the player leaves them out', () => {
    const v = view();
    expect(takeList(v, {})).toEqual([true, false, true, false, false, false]);
    expect(takeList(v, { c0: 'leave', c4: 'fix' })).toEqual([false, false, true, false, true, false]);
    expect(canAccept(v.cheats[1])).toBe(false);
    expect(canLeave(v.cheats[1])).toBe(false);
    expect(canAccept(v.cheats[4])).toBe(false);
  });

  it('waits only for cheats whose new places can be taken', () => {
    const v = view();
    expect(undecided(v, {}).map((c) => c.id)).toEqual(['c0', 'c2']);
    expect(undecided(v, { c0: 'accept' }).map((c) => c.id)).toEqual(['c2']);
  });

  it('draws the bands before and after, a left-out cheat grey', () => {
    const v = view();
    expect(v.cheats.map(beforeCell)).toEqual(['warn', 'ok', 'warn', 'ok', 'warn', 'warn']);
    expect(v.cheats.map((c) => afterCell(c, undefined))).toEqual(['ok', 'ok', 'ok', 'ok', 'bad', 'bad']);
    expect(afterCell(v.cheats[0], 'leave')).toBe('off');
    expect(fitsAfter(v.cheats[0], 'leave')).toBe(false);
  });

  it('counts what will fit and says what fitted before', () => {
    const v = view();
    expect(summary(v, {})).toEqual({ fit: 4, total: 6, note: 'cheats will fit 1.1.0, up from 2 that fit it before the port' });
    expect(summary(v, { c0: 'leave' }).fit).toBe(3);
    const patterns = { ...v, cheats: v.cheats.filter((c) => c.index !== 3) };
    expect(summary(patterns, {}).note).toBe('cheats will fit 1.1.0, up from 1 that found their place by a pattern alone');
    expect(summary({ ...v, cheats: [v.cheats[0]] }, {}).note).toBe('cheats will fit 1.1.0');
  });
});

describe('words of a row and the inspector', () => {
  it('names both mains in the line under the title', () => {
    expect(subLine(view())).toBe('lumen-drift.mncf, from main of 1.0.2 (01234567) to main of 1.1.0 (FEDCBA98)');
    expect(subLine(view(), 'C:\\packs\\lumen-set.mncp')).toMatch(/^lumen-drift.mncf in lumen-set.mncp, from/);
    expect(writeWords(view(), false)).toBe('Add 1.1.0 to the file');
    expect(writeWords({ ...view(), added: false }, false)).toBe('Update 1.1.0 in the file');
    expect(writeWords(view(), true)).toBe('Save the ported file');
  });

  it('shows offsets, patterns and none, as on the board', () => {
    const v = view();
    expect([placeText(v.cheats[0], 'old'), placeText(v.cheats[0], 'new')]).toEqual(['0x400', '0x1400']);
    expect([placeText(v.cheats[1], 'old'), placeText(v.cheats[1], 'new')]).toEqual(['pattern', 'pattern']);
    expect(placeText(v.cheats[4], 'new')).toBe('none');
    const two = cheat(9, { places: [place(), place({ old: '0x500', new: '0x1500' })] });
    expect(placeText(two, 'old')).toBe('0x400 +1');
  });

  it('says how each place was found', () => {
    const v = view();
    expect(v.cheats.map((c) => howText(c, '1.1.0'))).toEqual([
      '9 instructions around it match',
      'Pattern found once',
      'adrp and ldr give the new address',
      'The file has its place in 1.1.0',
      'Code around it found, the instruction changed',
      'No code uses it or the start of its object',
    ]);
    expect(howText(cheat(0, { places: [place({ how: how({ by: 'code', alike: 3, function: true }) })] }), '1.1.0')).toBe('Whole function matches');
    expect(howText(cheat(0, { places: [place({ how: how({ by: 'object', into: '0x40' }) })] }), '1.1.0')).toBe('Object starts 0x40 before it');
  });

  it('lists the facts under a place', () => {
    const v = view();
    const data = placeFacts(v.cheats[2], v.cheats[2].places[0], v.old, v.new);
    expect(data).toContainEqual({ k: 'Code that uses the place', v: '3 of 12 tried agree' });
    expect(data).toContainEqual({ k: 'Pointer path after it', v: 'kept as it was' });
    const changed = placeFacts(v.cheats[4], v.cheats[4].places[0], v.old, v.new);
    expect(changed).toContainEqual({ k: 'Expect in 1.1.0', v: 'other bytes there', cls: 'bad' });
    expect(changed).toContainEqual({ k: 'Bytes in 1.1.0', v: '41 00 03 8B' });
    const code = placeFacts(v.cheats[0], v.cheats[0].places[0], v.old, v.new);
    expect(code).toContainEqual({ k: 'Expect in 1.1.0', v: 'matches', cls: 'ok' });
    expect(code).toContainEqual({ k: 'Instructions alike around it', v: '9' });
  });

  it('says how far a run is', () => {
    expect(progressText(null)).toBe('Starting the port');
    expect(progressText({ stage: 'places', done: 12, total: 60 })).toBe('Finding the places of 12 of 60 cheats');
    expect(progressShare({ stage: 'read', done: 1, total: 2 })).toBeCloseTo(0.05);
    expect(progressShare({ stage: 'places', done: 30, total: 60 })).toBeCloseTo(0.5);
    expect(progressShare({ stage: 'check', done: 1, total: 1 })).toBe(1);
  });

  it('compares paths as the system does, whatever the slashes', () => {
    expect(samePath('C:\\cheats\\Lumen.mncf', 'c:/cheats/lumen.mncf')).toBe(true);
    expect(samePath('C:/cheats/', 'C:\\cheats')).toBe(true);
    expect(samePath('\\\\server\\share\\A.mncf', '//server/share/a.mncf')).toBe(true);
    expect(samePath('/srv/cheats/Lumen.mncf', '/srv/cheats/lumen.mncf')).toBe(false);
    expect(samePath('/srv/cheats/lumen.mncf', '/srv/cheats/lumen.mncf/')).toBe(true);
  });

  it('names tabs and the file saved beside the old one', () => {
    expect(tabKey('C:/games/lumen drift.mncf', null, '1.1.0')).toBe('C:/games/lumen drift.mncf to 1.1.0');
    expect(tabKey('C:/packs/set.mncp', 'games/one.mncf', '1.1.0')).toBe('C:/packs/set.mncp|games/one.mncf to 1.1.0');
    expect(tabTitle('C:\\games\\lumen.mncf', null, '1.1.0')).toBe('lumen.mncf, port to 1.1.0');
    expect(tabTitle('C:/packs/set.mncp', 'games/one.mncf', '1.1.0')).toBe('one.mncf in set.mncp, port to 1.1.0');
    expect(savedName('lumen-drift.mncf', '1.1.0')).toBe('lumen-drift-1.1.0.mncf');
    expect(savedName('Lumen.MNCF', 'v2 / beta?')).toBe('Lumen-v2-beta-.mncf');
  });
});

/** A made-up library: one game, a file with 1.0.2, a pack file, dumps of 1.0.2 and 1.1.0 and one with no name. */
function index(): Index {
  const file = (over: Partial<Index['files'][number]>): Index['files'][number] => ({
    path: 'C:/cheats/lumen-drift.mncf', in_pack: null, modified: 0, size: 1, error: null, name: 'Lumen Drift cheats',
    game_id: GAME, game_name: 'Lumen Drift', file_version: null, id: null, authors: [], signature: 'unsigned', key_ids: [],
    cheats: [], builds: [{ key: '1.0.2', version: '1.0.2', main: OLD }], warnings: [], fits: [], ...over,
  });
  return {
    files: [
      file({}),
      file({ path: 'C:/cheats/set.mncp', in_pack: 'games/lumen.mncf' }),
      file({ path: 'C:/cheats/broken.mncf', error: { kind: 'mncf', code: 'syntax', message: 'no' } }),
    ],
    packs: [],
    dumps: [
      { path: 'D:/dumps/0100000000ABC000/1.0.2/exefs', game_id: GAME, build_id: OLD, modules: ['main'] },
      { path: 'D:/dumps/0100000000ABC000/1.1.0/exefs', game_id: GAME, build_id: NEW, modules: ['main'] },
      { path: 'D:/dumps/0100000000ABC000/next/exefs', game_id: GAME, build_id: '2222222222222222', modules: ['main'] },
    ],
    games: [{
      game_id: GAME, name: 'Lumen Drift', files: [0, 1],
      versions: [
        { build_id: OLD, versions: ['1.0.2'], dump: 'D:/dumps/0100000000ABC000/1.0.2/exefs' },
        { build_id: NEW, versions: ['1.1.0'], dump: 'D:/dumps/0100000000ABC000/1.1.0/exefs' },
      ],
    }],
    problems: [],
  };
}

describe('the setup', () => {
  it('offers every readable file of the library, packs too', () => {
    const f = fileChoices(index());
    expect(f.map((x) => x.label)).toEqual(['lumen-drift.mncf', 'lumen.mncf in set.mncp']);
    expect(f[1].key).toBe('C:/cheats/set.mncp|games/lumen.mncf');
    expect(fileChoices(null)).toEqual([]);
  });

  it('knows the versions from the file, the library and the dumps', () => {
    const vs = versionsFor(index(), GAME, [{ key: '1.0.2', version: '1.0.2', main: OLD }]);
    expect(vs.map((v) => [v.label, v.named, v.inFile, !!v.dump])).toEqual([
      ['1.0.2', true, '1.0.2', true],
      ['1.1.0', true, null, true],
      ['22222222', false, null, true],
    ]);
  });

  it('finds the version a word names and picks both sides', () => {
    const vs = versionsFor(index(), GAME, [{ key: '1.0.2', version: '1.0.2', main: OLD }]);
    expect(versionNamed(vs, '1.1.0')?.buildId).toBe(NEW);
    expect(versionNamed(vs, '22222222')?.label).toBe('22222222');
    expect(versionNamed(vs, '1.0.2')?.inFile).toBe('1.0.2');
    expect(versionNamed(vs, 'unknown')).toBeNull();
    const to = pickTo(vs);
    expect(to?.label).toBe('22222222');
    expect(pickFrom(vs, versionNamed(vs, '1.1.0'))?.label).toBe('1.0.2');
    expect(pickFrom(vs, versionNamed(vs, '1.0.2'))).toBeNull();
  });

  it('says what keeps a port from running', () => {
    const vs = versionsFor(index(), GAME, [{ key: '1.0.2', version: '1.0.2', main: OLD }]);
    const [from, to] = [vs[0], vs[1]];
    const file = fileChoices(index())[0];
    const main = (v: Version) => ({ path: v.dump!, buildId: v.buildId });
    expect(blockers({ file: null, from: null, fromMain: null, to: null, toMain: null })).toEqual(['Pick a cheat file']);
    expect(blockers({ file, from, fromMain: main(from), to, toMain: main(to) })).toEqual([]);
    expect(blockers({ file, from, fromMain: null, to, toMain: main(to) })[0]).toMatch(/^No dump of 1.0.2/);
    expect(blockers({ file, from, fromMain: { path: 'x', buildId: NEW }, to, toMain: main(to) })).toContain(
      'The main you picked for 1.0.2 is build FEDCBA98, not 01234567',
    );
    expect(blockers({ file, from, fromMain: main(from), to: from, toMain: main(from) })).toContain(
      'Both sides are build 01234567: pick the version to port to',
    );
    expect(blockers({ file, from, fromMain: main(from), to, toMain: { path: 'x', buildId: null } })).toContain(
      'The new main has no build ID: pick the main module of a dump',
    );
  });
});
