import { describe, expect, it, vi, type Mock } from 'vitest';
import type { KeyRow } from '../settings/api';
import type { Draft, Opened, Outcome, Preview, ReleaseBackend } from './api';
import { ReleaseStore } from './store.svelte';

// Made up: Lumen Drift's file, released v4 by Mine, which hands over to Mine 2027.
const MINE: KeyRow = { name: 'Mine', key_id: '7f3a00000000c21e', public: 'AAAA', created: '2025-03-14', state: 'handing-over', next: 'b9040000000011d0', keychain: true };
const NEW: KeyRow = { name: 'Mine 2027', key_id: 'b9040000000011d0', public: 'BBBB', created: '2026-11-30', state: 'active', next: null, keychain: true };

const OPENED: Opened = {
  pack: false, path: '/cheats/lumen-drift.mncf', fileName: 'lumen-drift.mncf', name: 'Lumen drift cheats', version: '4',
  id: 'example.org/lumen', url: 'https://example.org/cheats/lumen-drift.mncf', signature: 'invalid', keyIds: [MINE.key_id],
  signers: [], gameId: '0100000000ABC000', gameName: 'Lumen Drift', authors: ['Mine'], about: null, cheats: [], files: [],
  unchanged: false, history: [{ source: { path: '/data/lumen-v4.mncf' }, version: '4', date: null, keyIds: [MINE.key_id] }],
};

const preview = (over: Partial<Preview> = {}): Preview => ({
  version: '5', previousVersion: '4', previousKeyIds: [MINE.key_id], previousSignature: 'verified', changes: [], hints: [], kept: [], checks: [], problems: 0,
  notes: [], keyNote: { text: 'Signed with both', state: 'ok' }, id: 'example.org/lumen', url: null, fileName: 'lumen-drift.mncf', ...over,
});

const written: Outcome = { outcome: 'written', path: '/cheats/lumen-drift.mncf', copy: null, version: '5', signedBy: ['Mine', 'Mine 2027'], lines: [], packs: [], packErrors: [], copyError: null };

type Api = { open: Mock<ReleaseBackend['open']>; packs: Mock<ReleaseBackend['packs']>; preview: Mock<ReleaseBackend['preview']>; write: Mock<ReleaseBackend['write']> };

function backend(over: Partial<Api> = {}): Api {
  return {
    open: vi.fn(async () => structuredClone(OPENED)),
    packs: vi.fn(async (paths: string[]) => paths.map((path) => ({ path, why: null }))),
    preview: vi.fn(async (_: Draft) => preview()),
    write: vi.fn(async (_d: Draft, _f: string | null, _r: boolean): Promise<Outcome> => written),
    ...over,
  };
}

describe('release store', () => {
  it('opens a file with the version players have and the keys a runtime wants', async () => {
    const api = backend();
    const r = new ReleaseStore(api);
    expect(await r.open(OPENED.path, [MINE, NEW], null)).toBe(true);
    expect(r.previous?.path).toBe('/data/lumen-v4.mncf');
    expect(r.keys).toEqual([MINE.key_id, NEW.key_id]);
    expect(r.url).toBe(OPENED.url);
    const d = api.preview.mock.calls.at(-1)![0];
    expect(d).toMatchObject({ path: OPENED.path, pack: false, previous: { path: '/data/lumen-v4.mncf' }, keys: [MINE.key_id, NEW.key_id] });
    expect(r.ready).toBe(true);
  });

  it('a newer preview wins over an older one still on its way', async () => {
    let first: (p: Preview) => void = () => {};
    const api = backend({
      preview: vi.fn()
        .mockImplementationOnce(async () => preview())
        .mockImplementationOnce(() => new Promise<Preview>((res) => (first = res)))
        .mockImplementationOnce(async () => preview({ version: '6' })),
    });
    const r = new ReleaseStore(api);
    await r.open(OPENED.path, [MINE, NEW], null);
    const slow = r.refresh();
    await r.refresh();
    first(preview({ version: 'stale' }));
    await slow;
    expect(r.preview?.version).toBe('6');
  });

  it('marks, keys and the version players have go into the draft', async () => {
    const api = backend();
    const r = new ReleaseStore(api);
    await r.open(OPENED.path, [MINE, NEW], null);
    r.markRenamed('max-item', 'max-items');
    r.markRenamed('max-item', 'max-items-2');
    r.markFixed('jump', true);
    r.flipKey(MINE.key_id, false);
    r.text = 'Moon jump works again.';
    await r.refresh();
    expect(r.draft).toMatchObject({ renamed: [['max-item', 'max-items-2']], fixed: ['jump'], keys: [NEW.key_id], text: 'Moon jump works again.' });
    // another version players have: the marks were for the old one, and the keys the player chose stay
    r.setPrevious(null, [MINE, NEW]);
    expect(r.draft).toMatchObject({ previous: null, renamed: [], fixed: [], keys: [NEW.key_id] });
  });

  it('problems or an error keep it from being written', async () => {
    const api = backend({ preview: vi.fn(async () => preview({ problems: 1 })) });
    const r = new ReleaseStore(api);
    await r.open(OPENED.path, [MINE, NEW], null);
    expect(r.ready).toBe(false);
    expect(await r.release(null, async () => true)).toBeNull();
    expect(api.write).not.toHaveBeenCalled();
    const broken = new ReleaseStore(backend({ preview: vi.fn(async () => Promise.reject({ kind: 'release', code: null, message: 'not a version' })) }));
    await broken.open(OPENED.path, [MINE, NEW], null);
    expect(broken.error).toBe('Not a version');
    expect(broken.ready).toBe(false);
  });

  it('asks before it replaces a file and writes only on a yes', async () => {
    const api = backend({
      write: vi.fn()
        .mockResolvedValueOnce({ outcome: 'exists', path: '/out/lumen-drift.mncf', version: '4' })
        .mockResolvedValueOnce(written)
        .mockResolvedValueOnce({ outcome: 'exists', path: '/out/lumen-drift.mncf', version: '5' }),
    });
    const r = new ReleaseStore(api);
    await r.open(OPENED.path, [MINE, NEW], null);
    const ask = vi.fn(async (_path: string, version: string | null) => version === '4');
    expect((await r.release('/out', ask))?.version).toBe('5');
    expect(ask).toHaveBeenCalledWith('/out/lumen-drift.mncf', '4');
    expect(api.write.mock.calls.map((c) => [c[1], c[2]])).toEqual([['/out', false], ['/out', true]]);
    expect(r.result?.signedBy).toEqual(['Mine', 'Mine 2027']);
    expect(await r.release('/out', ask)).toBeNull();
    expect(api.write).toHaveBeenCalledTimes(3);
  });

  it('one release at a time', async () => {
    let done: (o: Outcome) => void = () => {};
    const api = backend({ write: vi.fn(() => new Promise<Outcome>((res) => (done = res))) });
    const r = new ReleaseStore(api);
    await r.open(OPENED.path, [MINE, NEW], null);
    const first = r.release(null, async () => true);
    await vi.waitFor(() => expect(api.write).toHaveBeenCalledTimes(1));
    expect(await r.release(null, async () => true)).toBeNull();
    done(written);
    expect((await first)?.version).toBe('5');
    expect(api.write).toHaveBeenCalledTimes(1);
  });

  it('a new pack started while a file is read wins', async () => {
    let read: (o: Opened) => void = () => {};
    const api = backend({ open: vi.fn(() => new Promise<Opened>((res) => (read = res))) });
    const r = new ReleaseStore(api);
    const opening = r.open(OPENED.path, [MINE, NEW], null);
    r.startPack([], [MINE, NEW], '');
    read(structuredClone(OPENED));
    expect(await opening).toBe(false);
    expect(r.creating).toBe(true);
    expect(r.opened).toBeNull();
  });

  it('a new pack starts with its files and the newest key', async () => {
    const api = backend({ preview: vi.fn(async () => preview({ version: '1', previousVersion: null, fileName: 'Favourites.mncp' })) });
    const r = new ReleaseStore(api);
    r.startPack(['C:\\cheats\\lumen.mncf', '/other/lumen.mncf', 'C:\\cheats\\lumen.mncf'], [MINE, NEW], 'Mine');
    expect(r.files.map((f) => f.path)).toEqual(['lumen.mncf', 'lumen-2.mncf']);
    r.name = 'Favourites';
    r.authors = 'Mine, , riverbank ';
    await r.refresh();
    expect(r.draft).toMatchObject({ path: null, pack: true, name: 'Favourites', authors: ['Mine', 'riverbank'], keys: [MINE.key_id, NEW.key_id] });
    r.removeFile('lumen.mncf');
    expect(r.draft.files).toEqual([{ path: 'lumen-2.mncf', from: { path: '/other/lumen.mncf', inPack: null } }]);
    r.close();
    expect(r.active).toBe(false);
  });
});

describe('packs that hold the file', () => {
  it('only the ones Rust finds sound are ticked, the others say why', async () => {
    const index = {
      games: [], dumps: [], problems: [],
      files: [
        { path: '/packs/good.mncp', in_pack: 'lumen.mncf', id: 'example.org/lumen', file_version: '3', error: null },
        { path: '/packs/forged.mncp', in_pack: 'lumen.mncf', id: 'example.org/lumen', file_version: '3', error: null },
      ],
      packs: [
        { path: '/packs/good.mncp', error: null, key_ids: [MINE.key_id], signature: 'unknown-key', file_version: '3' },
        { path: '/packs/forged.mncp', error: null, key_ids: [MINE.key_id], signature: 'unknown-key', file_version: '3' },
      ],
    } as unknown as import('../library/types').Index;
    const api = backend({
      packs: vi.fn(async (paths: string[]) => paths.map((path) => ({ path, why: path.includes('forged') ? 'it is not signed by one of your keys' : null }))),
    });
    const r = new ReleaseStore(api);
    await r.open(OPENED.path, [MINE, NEW], index);
    await vi.waitFor(() => expect(r.packs).toEqual(['/packs/good.mncp']));
    expect(r.packUse['/packs/forged.mncp']).toBe('it is not signed by one of your keys');
    r.flipPack('/packs/forged.mncp', true);
    // a pack that is not sound cannot be ticked
    expect(r.packs).toEqual(['/packs/good.mncp']);
  });
});

describe('a file from Port', () => {
  it('goes into the pack in place of the file it was ported from, whatever its name', async () => {
    const row = (path: string, id: string) => ({ path, source: { path: '/packs/fav.mncp', inPack: path }, name: path, id, version: '4', gameId: null, status: 'ok' });
    // two files of one name in two folders, and another file
    const pack: Opened = {
      ...OPENED, pack: true, path: '/packs/fav.mncp', fileName: 'fav.mncp', cheats: [],
      files: [row('a/lumen.mncf', 'example.org/lumen-a'), row('b/lumen.mncf', 'example.org/lumen-b'), row('atlas.mncf', 'example.org/atlas')],
    };
    const opened = async (takeIn: { file: string; inPack: string | null }) => {
      const r = new ReleaseStore(backend({ open: vi.fn(async () => structuredClone(pack)) }));
      await r.open('/packs/fav.mncp', [MINE, NEW], null, takeIn);
      return r.files.map((f) => [f.path, f.from.path, f.from.inPack ?? null]);
    };
    expect(await opened({ file: 'C:\\packs\\lumen.mncf', inPack: 'b/lumen.mncf' })).toEqual([
      ['a/lumen.mncf', '/packs/fav.mncp', 'a/lumen.mncf'],
      ['b/lumen.mncf', 'C:\\packs\\lumen.mncf', null],
      ['atlas.mncf', '/packs/fav.mncp', 'atlas.mncf'],
    ]);
    // saved under another name: still in place of the file it came from, never a second copy beside it
    expect(await opened({ file: '/packs/lumen (1.2.0).mncf', inPack: 'a/lumen.mncf' })).toEqual([
      ['a/lumen.mncf', '/packs/lumen (1.2.0).mncf', null],
      ['b/lumen.mncf', '/packs/fav.mncp', 'b/lumen.mncf'],
      ['atlas.mncf', '/packs/fav.mncp', 'atlas.mncf'],
    ]);
    // a file the pack does not hold is added
    expect((await opened({ file: '/packs/new-one.mncf', inPack: null })).map(([p]) => p)).toEqual(['a/lumen.mncf', 'b/lumen.mncf', 'atlas.mncf', 'new-one.mncf']);
  });
});
