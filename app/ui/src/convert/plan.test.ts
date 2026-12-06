import { describe, expect, it } from 'vitest';
import type { CheatRow, DumpInfo, Found, JobResult, SourceFile } from './api';
import {
  AUTO, NONE, buildsOf, codeChoices, counts, kindHelp, plan, resolve, rowsOf, stemFor, titleFor, whatOf, type Choices,
} from './plan';

const GAME = '0100000000ABC000';
const B1 = '0123456789ABCDEF';
const B2 = '1122334455667788';

function src(over: Partial<SourceFile>): SourceFile {
  return {
    path: '/drop/x.txt', entry: null, name: 'x.txt', kind: 'atmosphere', buildId: B1, gameId: GAME, gameName: null,
    version: null, count: 3, sections: 0, ...over,
  };
}

function found(sources: SourceFile[], over: Partial<Found> = {}): Found {
  return { path: '/drop/x', name: 'x', container: 'file', sources, skipped: [], others: 0, error: null, ...over };
}

function dump(main: string, extra: [string, string][] = [], game: string | null = GAME): DumpInfo {
  return {
    path: `/dumps/${main}`, gameId: game, changed: false,
    modules: [{ name: 'main', buildId: main }, ...extra.map(([name, buildId]) => ({ name, buildId }))],
  };
}

const auto: Choices = { code: AUTO, version: '', gameId: '' };

describe('what a row holds', () => {
  it('names the kind and the count', () => {
    expect(whatOf(found([src({ count: 61, sections: 2 })]))).toBe('Atmosphère with EdiZon sections, 61 cheats');
    expect(whatOf(found([src({ kind: 'pchtxt', count: 4 })]))).toBe('IPSwitch, 4 patches');
    expect(whatOf(found([src({ kind: 'ips', count: 1 })]))).toBe('IPS, 1 patch');
    const two = found([src({}), src({ gameId: '0100000000DEF000', count: 5 })], { container: 'folder' });
    expect(whatOf(two)).toBe('Folder: 2 files for 2 games, 8 cheats');
    expect(whatOf(found([], { error: 'No cheat files in this ZIP' }))).toBe('No cheat files in this ZIP');
  });
});

describe('game code to check against', () => {
  it('offers the dump of each build, and none', () => {
    const f = found([src({ version: '1.0.2' })]);
    expect(codeChoices(f, auto, [dump(B1)])).toEqual([
      { value: AUTO, label: 'main of 1.0.2, from the dumps folder' },
      { value: NONE, label: 'None: keep cheats as written' },
    ]);
    expect(codeChoices(f, { ...auto, version: '1.0.3' }, [dump(B1)])[0].label).toBe('main of 1.0.3, from the dumps folder');
    expect(codeChoices(f, auto, [])[0].label).toBe('No dump of 1.0.2 in the dumps folders yet');
  });

  it('lists the dumps of the game for a file whose name does not say its build', () => {
    const f = found([src({ buildId: null })]);
    const other = dump(B2, [], '0100000000DEF000');
    expect(codeChoices(f, auto, [dump(B1), other]).map((c) => c.value)).toEqual([AUTO, `/dumps/${B1}`, NONE]);
    expect(codeChoices(found([]), auto, [])).toEqual([]);
  });

  it('names the module a patch file is for', () => {
    const f = found([src({ kind: 'ips', buildId: B2, version: '2.1.0' })]);
    expect(codeChoices(f, auto, [dump(B1, [['subsdk0', B2]])])[0].label).toBe('subsdk0 of 2.1.0, from the dumps folder');
  });

  it('reads .mncf files as they are', () => {
    expect(codeChoices(found([src({ kind: 'mncf' })]), auto, [])).toEqual([{ value: NONE, label: '.mncf files are read as they are' }]);
  });
});

describe('resolve', () => {
  it('checks each build against its own dump', () => {
    const r = resolve(found([src({})]), auto, [dump(B1)]);
    expect(r.need).toBeNull();
    expect(r.sources[0]).toMatchObject({ buildId: B1, dump: `/dumps/${B1}`, module: null });
    expect(resolve(found([src({})]), { ...auto, code: NONE }, [dump(B1)]).sources[0].dump).toBeNull();
  });

  it('says what a row still needs', () => {
    expect(resolve(found([src({ buildId: null })]), auto, []).need).toBe('Pick the game code it is for: its name does not say the build');
    expect(resolve(found([src({ kind: 'ips' })]), { ...auto, code: NONE }, []).need).toBe('Patch files need the game code they patch');
    expect(resolve(found([src({ kind: 'ips' })]), auto, []).need).toBe('Add the dump of 01234567: a patch needs the code it patches');
    expect(resolve(found([src({ gameId: null })]), auto, []).need).toBe('Name the title ID: the path does not say it');
    expect(resolve(found([src({ gameId: null })]), { ...auto, gameId: '0100zz' }, []).need).toBe('A title ID is 16 hexadecimal digits');
    expect(resolve(found([src({ gameId: null })]), { ...auto, gameId: GAME.toLowerCase() }, []).sources.length).toBe(1);
  });

  it('takes the build and the game from a picked dump', () => {
    const r = resolve(found([src({ buildId: null, gameId: null })]), { ...auto, code: `/dumps/${B1}` }, [dump(B1)]);
    expect(r.need).toBeNull();
    expect(r.sources[0]).toMatchObject({ buildId: B1, dump: `/dumps/${B1}` });
    expect(r.games[0]).toBe(GAME);
  });

  it('finds the module a patch file is for', () => {
    const r = resolve(found([src({ kind: 'ips', buildId: B2 })]), auto, [dump(B1, [['subsdk0', B2 + '00000000']])]);
    expect(r.sources[0]).toMatchObject({ dump: `/dumps/${B1}`, module: 'subsdk0' });
  });

  it('gives the typed version to a row with one build only', () => {
    expect(resolve(found([src({ version: '1.0.0' })]), { ...auto, version: '1.0.2' }, []).sources[0].version).toBe('1.0.2');
    const two = resolve(found([src({ version: '1.0.0' }), src({ buildId: B2, version: '1.0.1' })]), { ...auto, version: '9' }, []);
    expect(two.sources.map((s) => s.version)).toEqual(['1.0.0', '1.0.1']);
  });
});

describe('plan', () => {
  const row = (id: number, sources: SourceFile[]) => ({ id, resolved: resolve(found(sources), auto, []) });

  it('merges the builds of one game into the first row', () => {
    const jobs = plan([row(1, [src({})]), row(2, [src({ buildId: B2 })]), row(3, [src({ kind: 'mncf', buildId: null })])], true);
    expect(jobs.map((j) => [j.owner, j.items, j.sources.length, j.family])).toEqual([
      [1, [1, 2], 2, 'atmosphere'],
      [3, [3], 1, 'mncf'],
    ]);
    expect(jobs[0].refs).toEqual([{ item: 1, index: 0 }, { item: 2, index: 0 }]);
  });

  it('keeps two files of one build apart, patches apart, and every source apart without merge', () => {
    const rows = [row(1, [src({})]), row(2, [src({})]), row(3, [src({ kind: 'pchtxt' })])];
    expect(plan(rows, true).map((j) => j.items)).toEqual([[1], [2], [3]]);
    const other = [row(1, [src({}), src({ buildId: B2 })]), row(2, [src({ gameId: '0100000000DEF000', buildId: B2 })])];
    expect(plan(other, true).map((j) => j.items)).toEqual([[1], [2]]);
    expect(plan(other, false).map((j) => j.sources.length)).toEqual([1, 1, 1]);
  });
});

describe('the result of a row', () => {
  const rows: CheatRow[] = [
    { id: 'a', name: 'A', build: '1.0.2', outcome: 'pattern', why: '', notes: [] },
    { id: 'b', name: 'B', build: '1.0.2', outcome: 'raw', why: '', notes: [] },
    { id: 'a', name: 'A', build: '1.0.0', outcome: 'build', why: '', notes: [] },
    { id: '', name: 'C', build: '1.0.0', outcome: 'unreadable', why: '', notes: [] },
  ];
  const data: JobResult = {
    text: '', name: 'x', gameId: GAME, gameName: null, authors: [], warnings: [], notes: [], cheats: rows,
    builds: [
      { key: '1.0.2', buildId: B1, version: '1.0.2', checked: B1, excluded: 0, sources: [0] },
      { key: '1.0.0', buildId: B2, version: '1.0.0', checked: null, excluded: 0, sources: [1] },
    ],
  };
  const refs = [{ item: 1, index: 0 }, { item: 2, index: 0 }];

  it('shows each row the cheats of its own builds', () => {
    expect(buildsOf(data, refs, 2).map((b) => b.key)).toEqual(['1.0.0']);
    expect(rowsOf(data, refs, 1).map((r) => r.name)).toEqual(['A', 'B']);
    expect(counts(rowsOf(data, refs, 2))).toEqual({ pattern: 0, build: 1, raw: 0, restore: 1 });
  });

  it('says what the kinds mean', () => {
    const n = counts(rows);
    expect(kindHelp('all', n, data.builds, false)).toBe(
      '1 of 4 cheats now work on any game version that keeps their code. 1 more follow with a port. 1 runs only on 1.0.2 and 1.0.0.',
    );
    expect(kindHelp('raw', n, data.builds.slice(0, 1), false)).toBe('Atmosphère code Mistel cannot read into parts. It runs, but only on 1.0.2.');
  });

  it('names the file after the row, else the game', () => {
    expect(stemFor('lumen-drift 1.0.2.txt', data)).toBe('lumen-drift');
    expect(stemFor('Lumen Drift (v1.0.2).zip', data)).toBe('Lumen Drift');
    expect(stemFor(`${B1}.txt`, data)).toBe(GAME);
    expect(stemFor(`${B1}.txt`, { ...data, gameName: 'Lumen' })).toBe('Lumen');
    expect(titleFor(`${B1}.txt`)).toBeNull();
    expect(titleFor('harbor-kart.pchtxt')).toBe('harbor-kart');
  });
});
