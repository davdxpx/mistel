import { describe, expect, it } from 'vitest';
import type { FileEntry, Index, KeyInfo, PackEntry } from '../library/types';
import type { Opened } from './api';
import { defaultPrevious, nextVersion, packPath, packsHolding, plainName, previousChoices, signedWords, subline, takeIns } from './model';

// Made up: Lumen Drift's cheat file at v4, a copy in a pack at v3, a history entry at v4.
const MINE: KeyInfo = { name: 'Mine', key_id: '7f3a00000000c21e', public: 'AAAA', created: '2026-11-30', state: 'active', next: null };

const entry = (path: string, version: string | null, inPack: string | null = null, keyIds = [MINE.key_id]): FileEntry => ({
  path, in_pack: inPack, modified: 0, size: 1, error: null, name: 'Lumen drift cheats', game_id: '0100000000ABC000',
  game_name: 'Lumen Drift', file_version: version, id: 'example.org/lumen', authors: [], signature: 'verified', key_ids: keyIds,
  cheats: [], builds: [], warnings: [], fits: [],
});
const pack = (path: string, version: string, keyIds = [MINE.key_id]): PackEntry => ({
  path, modified: 0, size: 1, error: null, name: 'Favourites', id: 'example.org/packs/favourites', file_version: version,
  signature: keyIds.length ? 'verified' : 'unsigned', key_ids: keyIds, files: [],
});

const opened = (over: Partial<Opened> = {}): Opened => ({
  pack: false, path: '/cheats/lumen-drift.mncf', fileName: 'lumen-drift.mncf', name: 'Lumen drift cheats', version: '4',
  id: 'example.org/lumen', url: null, signature: 'invalid', keyIds: [MINE.key_id], signers: [], gameId: '0100000000ABC000',
  gameName: 'Lumen Drift', authors: [], about: null, cheats: [], files: [], unchanged: false,
  history: [{ source: { path: '/data/released/lumen-v4.mncf' }, version: '4', date: '2026-11-30', keyIds: [MINE.key_id] }],
  ...over,
});

describe('release model', () => {
  it('offers every version players may have, newest first', () => {
    const index: Index = {
      games: [], dumps: [], problems: [],
      files: [
        entry('/cheats/lumen-drift.mncf', '4'),
        entry('/packs/favourites.mncp', '3', 'lumen-drift.mncf'),
        entry('/old/lumen-drift.mncf', '2'),
      ],
      packs: [pack('/packs/favourites.mncp', '3')],
    };
    const c = previousChoices(opened(), index);
    expect(c.map((x) => x.label)).toEqual([
      'v4, released with Mistel on 2026-11-30',
      'v3, in favourites.mncp',
      'v2, lumen-drift.mncf',
    ]);
    expect(defaultPrevious(c)?.source.path).toBe('/data/released/lumen-v4.mncf');
    // the file itself counts only when it was not changed since it was signed
    const self = previousChoices(opened({ unchanged: true, history: [], version: '5' }), null);
    expect(self.map((x) => x.label)).toEqual(['v5, this file as it is']);
    expect(defaultPrevious(previousChoices(opened({ history: [] }), null))).toBeNull();
  });

  it('finds own packs that hold the file, and newer copies a pack can take in', () => {
    const index: Index = {
      games: [], dumps: [], problems: [],
      files: [
        entry('/packs/favourites.mncp', '3', 'lumen-drift.mncf'),
        entry('/packs/theirs.mncp', '2', 'lumen-drift.mncf', ['ffffffffffffffff']),
        entry('/cheats/lumen-drift.mncf', '5'),
      ],
      packs: [pack('/packs/favourites.mncp', '3'), pack('/packs/theirs.mncp', '7', ['ffffffffffffffff'])],
    };
    expect(packsHolding(opened(), index, [MINE])).toEqual([{ path: '/packs/favourites.mncp', name: 'favourites.mncp', from: '3', to: '4' }]);
    // a pack whose signature line names your key but does not verify is not yours
    const broken = { ...index, packs: [{ ...pack('/packs/favourites.mncp', '3'), signature: 'invalid' }, index.packs[1]] };
    expect(packsHolding(opened(), broken, [MINE])).toEqual([]);
    expect(packsHolding(opened({ id: null }), index, [MINE])).toEqual([]);
    const t = takeIns([{ path: 'lumen-drift.mncf', from: { path: '/packs/favourites.mncp', inPack: 'lumen-drift.mncf' }, version: '4', id: 'example.org/lumen' }], index);
    expect(t).toEqual([{ path: 'lumen-drift.mncf', name: 'Lumen Drift', from: '4', to: '5', source: { path: '/cheats/lumen-drift.mncf', inPack: null } }]);
    // once taken in, it is not offered again
    expect(takeIns([{ path: 'lumen-drift.mncf', from: { path: '/cheats/lumen-drift.mncf', inPack: null }, version: '5', id: 'example.org/lumen' }], index)).toEqual([]);
  });

  it('counts versions as the core does and names pack files once', () => {
    expect(nextVersion('4')).toBe('5');
    expect(nextVersion('2.9')).toBe('2.10');
    expect(nextVersion('v3')).toBe('1');
    expect(nextVersion(null)).toBe('1');
    expect(nextVersion('99999999999999999999')).toBe('100000000000000000000');
    expect(packPath('C:\\cheats\\lumen.mncf', [])).toBe('lumen.mncf');
    expect(packPath('/other/lumen.mncf', ['lumen.mncf', 'lumen-2.mncf'])).toBe('lumen-3.mncf');
    // names a player's system cannot write are made plain where the screen shows them
    expect(plainName('a:b.mncf')).toBe('a-b.mncf');
    expect(plainName('con.mncf')).toBe('con-file.mncf');
    expect(plainName('COM1.MNCF')).toBe('COM1-file.mncf');
    expect(plainName('trail. .mncf')).toBe('trail.mncf');
    expect(plainName('notes.txt')).toBe('notes.txt.mncf');
    expect(plainName(':.mncf')).toBe('-.mncf');
    // Windows reads the device name before the first dot, with spaces at its end dropped; C1 controls are controls too
    expect(plainName('con.v2.mncf')).toBe('con-file.v2.mncf');
    expect(plainName('con .x.mncf')).toBe('con-file.x.mncf');
    expect(plainName('a\u0085b\u009f.mncf')).toBe('a-b-.mncf');
    // capitals aside, a name is taken once
    expect(packPath('/x/A.mncf', ['a.mncf'])).toBe('A-2.mncf');
  });

  it('says the file, its version and who signed it', () => {
    // about the version players have, not the file being changed (which no longer matches its old signature)
    expect(subline(opened(), '4', [MINE.key_id], [MINE])).toBe('lumen-drift.mncf, now v4, signed by Mine');
    expect(subline(opened(), '4', [], [MINE])).toBe('lumen-drift.mncf, now v4, not signed');
    expect(subline(opened(), '4', ['ffffffffffffffff'], [MINE])).toBe('lumen-drift.mncf, now v4, signed by a key that is not yours');
    expect(subline(opened(), null, [], [])).toBe('lumen-drift.mncf, v4 in the file, no version players have picked');
    expect(subline(null, null, [], [])).toBe('A new pack of your cheat files');
    expect(subline(opened(), '4', [MINE.key_id], [MINE], 'invalid')).toBe('lumen-drift.mncf, now v4, changed after it was signed');
    expect(signedWords('unknown-key', ['ffffffffffffffff'], [], [MINE])).toBe('signed by a key you do not know');
    expect(signedWords('verified', ['3f2a000000007a60'], ['riverbank'], [MINE])).toBe('signed by riverbank');
  });
});
