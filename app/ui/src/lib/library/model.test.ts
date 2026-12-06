import { describe, expect, it } from 'vitest';
import { cmpVersion, copiedWords, filterRows, finding, grid, initials, keepSelection, packFiles, packRows, placeState, rows, sameNames, staleInPack, tabCounts } from './model';
import type { FileEntry, FitState, Index, KeyInfo, PackDetails } from './types';

// Made-up games, builds and keys.
const A = '0100000000AAA000';
const B = '0100000000BBB000';
const OLD = '1111111111111111';
const NEW = '2222222222222222';
const MINE: KeyInfo[] = [{ name: 'Mine 2027', key_id: 'k-mine', public: '', created: '2027-01-01', state: 'active', next: null }];

type Fits = [string, FitState[], boolean?][];

function file(over: Omit<Partial<FileEntry>, 'fits'> & { fits?: Fits }): FileEntry {
  const states: Fits = over.fits ?? [];
  const n = states[0]?.[1].length ?? 0;
  return {
    path: 'cheats/x.mncf', in_pack: null, modified: 0, size: 10, error: null, name: 'X', game_id: A, game_name: null,
    file_version: '1', id: null, authors: [], signature: 'unsigned', key_ids: [], builds: [], warnings: [],
    ...over,
    cheats: Array.from({ length: n }, (_, i) => ({ id: `c${i}`, name: `Cheat ${i}`, group: null })),
    fits: states.map(([build_id, s, checked]) => ({ build_id, checked: !!checked, cheats: s.map((state: FitState, i: number) => ({ cheat: `c${i}`, state, reason: state === 'fits' ? '' : 'build-unknown' })) })),
  } as FileEntry;
}

function index(): Index {
  const files = [
    file({ path: 'cheats/lumen.mncf', game_id: A, game_name: 'Lumen Drift', key_ids: ['k-mine'], signature: 'unknown-key', id: 'ex/lumen', file_version: '5',
      fits: [[OLD, ['fits', 'fits', 'fits']], [NEW, ['fits', 'needs-port', 'needs-port'], true]] }),
    file({ path: 'cheats/harbor.mncf', game_id: B, game_name: 'Harbor Kart', id: 'ex/harbor', file_version: '7', authors: ['riverbank'], signature: 'unknown-key', key_ids: ['k-other'],
      fits: [[OLD, ['fits', 'fits']]] }),
    file({ path: 'packs/set.mncp', in_pack: 'harbor.mncf', game_id: B, game_name: 'Harbor Kart', id: 'ex/harbor', file_version: '8', fits: [[OLD, ['fits', 'fits']]] }),
    file({ path: 'packs/set.mncp', in_pack: 'lumen.mncf', game_id: A, game_name: 'Lumen Drift', id: 'ex/lumen', file_version: '4', fits: [[OLD, ['fits', 'fits', 'fits']]] }),
  ];
  return {
    files,
    games: [
      { game_id: A, name: 'Lumen Drift', files: [0, 3], versions: [{ build_id: NEW, versions: ['1.1.0'], dump: 'dumps/a' }, { build_id: OLD, versions: ['1.0.0'], dump: null }] },
      { game_id: B, name: 'Harbor Kart', files: [1, 2], versions: [{ build_id: OLD, versions: ['2.3.0'], dump: null }] },
    ],
    packs: [{ path: 'packs/set.mncp', modified: 0, size: 99, error: null, name: 'Set', id: 'ex/set', file_version: '3', signature: 'unknown-key', key_ids: ['k-mine'], files: [['harbor.mncf', 'ok'], ['lumen.mncf', 'ok']] }],
    dumps: [{ path: 'dumps/a', game_id: A, build_id: NEW, modules: ['main'] }],
    problems: [],
  };
}

describe('library rows', () => {
  const rs = rows(index(), MINE);
  const lumen = rs.find((r) => r.gameId === A)!;
  const harbor = rs.find((r) => r.gameId === B)!;

  it('takes the version with a dump and a file of its own over a copy in a pack', () => {
    expect(lumen.version).toBe('1.1.0');
    expect(lumen.file.in_pack).toBeNull();
    expect(lumen.fitting).toBe(1);
    expect(lumen.total).toBe(3);
  });

  it('names the state and who signed', () => {
    expect(lumen.state).toBe('port');
    expect(lumen.stateText).toBe('Needs a port to 1.1.0');
    expect(lumen.signer).toBe('Mine');
    expect(harbor.state).toBe('new');
    expect(harbor.stateText).toBe('Version v8 ready');
    expect(harbor.signer).toBe('riverbank');
  });

  it('counts and filters by tab and by words', () => {
    expect(tabCounts(rs)).toEqual({ all: 2, new: 1, port: 1, mine: 1 });
    expect(filterRows(rs, 'port', '').map((r) => r.gameId)).toEqual([A]);
    expect(filterRows(rs, 'mine', '').map((r) => r.gameId)).toEqual([A]);
    expect(filterRows(rs, 'all', 'harbor').map((r) => r.gameId)).toEqual([B]);
    expect(filterRows(rs, 'all', 'cheat 2').map((r) => r.gameId)).toEqual([A]);
    expect(filterRows(rs, 'all', A.toLowerCase()).map((r) => r.gameId)).toEqual([A]);
    expect(filterRows(rs, 'new', 'lumen')).toEqual([]);
  });

  it('keeps the selection while it is shown, else takes the first row', () => {
    expect(keepSelection(rs, B)).toBe(B);
    expect(keepSelection(filterRows(rs, 'port', ''), B)).toBe(A);
    expect(keepSelection([], A)).toBeNull();
  });

  it('draws one square per cheat per version, oldest first', () => {
    const g = grid(index(), lumen);
    expect(g.map((x) => x.label)).toEqual(['1.0.0', '1.1.0']);
    expect(g[1].cells).toEqual(['ok', 'warn', 'warn']);
    expect(g[1].checked).toBe(true);
    expect(finding(lumen)).toBe('1 cheats already fit 1.1.0. The other 2 need a port before they run.');
    expect(finding(harbor)).toMatch(/^Every cheat fits/);
  });
});

describe('packs', () => {
  it('groups by signer and finds what a new version would take in', () => {
    const ix = index();
    const [p] = packRows(ix, MINE);
    expect(p.mine).toBe(true);
    expect(p.what).toBe('2 games, v3');
    const d: PackDetails = {
      path: 'packs/set.mncp', size: 99, name: 'Set', about: null, authors: [], id: 'ex/set', fileVersion: '3', signature: 'unknown-key', signers: [],
      keyIds: ['k-mine'], updateUrl: null, changes: [], warnings: [],
      files: [
        { path: 'harbor.mncf', sha256: '', status: 'ok', size: 1, gameId: B, gameName: 'Harbor Kart', fileVersion: '8', signature: 'unsigned', keyIds: [], authors: [] },
        { path: 'lumen.mncf', sha256: '', status: 'ok', size: 1, gameId: A, gameName: 'Lumen Drift', fileVersion: '4', signature: 'unsigned', keyIds: [], authors: [] },
        { path: 'gone.mncf', sha256: '', status: 'missing', size: 0, gameId: null, gameName: null, fileVersion: null, signature: null, keyIds: [], authors: [] },
      ],
    };
    const fs = packFiles(d, ix, MINE);
    expect(fs.map((f) => [f.fit, f.cell])).toEqual([['Fits 2.3.0', 'ok'], ['Not your version', 'off'], ['Missing in the pack', 'bad']]);
    expect(staleInPack(d, ix)).toEqual([{ name: 'Lumen Drift', version: 'v5' }]);
  });
});

describe('small words', () => {
  it('orders versions by their numbers', () => {
    expect(['v13', 'v8', '1.10.0', '1.9.2'].sort(cmpVersion)).toEqual(['1.9.2', '1.10.0', 'v8', 'v13']);
  });
  it('makes initials and place words', () => {
    expect(initials('Lumen Drift')).toBe('LD');
    expect(initials('mossgrove')).toBe('MO');
    expect(placeState(['same', 'same']).text).toBe('Up to date');
    expect(placeState(['same', 'missing']).text).toBe('Some there');
    expect(placeState(['differs', 'missing']).cls).toBe('warn');
    expect(placeState(['same', 'newer']).text).toBe('Newer copy there');
    expect(placeState([]).text).toBe('Not yet');
  });
});

describe('adding and copying files', () => {
  it('finds picked files that would land on one name', () => {
    expect(sameNames(['a/lumen.mncf', 'b/harbor.mncf'])).toEqual([]);
    expect(sameNames(['a/lumen.mncf', 'b\\Lumen.MNCF', 'c/harbor.mncf'])).toEqual(['lumen.mncf']);
  });

  it('says what a copy did, also when it stopped', () => {
    const r = { written: 2, kept: [], others: [], stopped: false };
    expect(copiedWords(r, 2, 'Added 2 files')).toBe('Added 2 files');
    expect(copiedWords({ ...r, written: 1, kept: ['x'], others: ['y', 'z'] }, 4, 'Added 1 file')).toBe(
      'Added 1 file; 1 newer copy left as it was; 2 files of the same name left as they were',
    );
    expect(copiedWords({ ...r, written: 1, stopped: true }, 3, 'Added 1 file')).toBe('Copy stopped after 1 of 3 files');
  });
});
