// @vitest-environment svelte-client
import { describe, expect, it, vi } from 'vitest';
import type { Index } from '../library/types';
import type { KeyRow } from '../settings/api';
import type { Opened, ReleaseBackend } from './api';
import { ReleaseStore } from './store.svelte';

// Made up: Lumen Drift's file, signed by Mine, and two packs of Mine's that hold a copy.
const MINE: KeyRow = { name: 'Mine', key_id: '7f3a00000000c21e', public: 'AAAA', created: '2025-03-14', state: 'active', next: null, keychain: true };

const OPENED: Opened = {
  pack: false, path: '/cheats/lumen-drift.mncf', fileName: 'lumen-drift.mncf', name: 'Lumen drift cheats', version: '4',
  id: 'example.org/lumen', url: null, signature: 'verified', keyIds: [MINE.key_id], signers: [], gameId: '0100000000ABC000',
  gameName: 'Lumen Drift', authors: ['Mine'], about: null, cheats: [], files: [], unchanged: true, history: [],
};

const INDEX = {
  games: [], dumps: [], problems: [],
  files: ['good', 'forged'].map((n) => ({ path: `/packs/${n}.mncp`, in_pack: 'lumen.mncf', id: 'example.org/lumen', file_version: '3', error: null })),
  packs: ['good', 'forged'].map((n) => ({ path: `/packs/${n}.mncp`, error: null, key_ids: [MINE.key_id], signature: 'unknown-key', file_version: '3' })),
} as unknown as Index;

describe('the release store as the app runs it', () => {
  it('ticks the packs Rust finds sound once a file is opened', async () => {
    const opened = structuredClone(OPENED);
    const api: ReleaseBackend = {
      open: vi.fn(async () => opened),
      packs: vi.fn(async (paths: string[]) => paths.map((path) => ({ path, why: path.includes('forged') ? 'it is not signed by one of your keys' : null }))),
      preview: vi.fn(async () => { throw new Error('not needed'); }),
      write: vi.fn(async () => { throw new Error('not needed'); }),
    };
    const r = new ReleaseStore(api);
    await r.open(OPENED.path, [MINE], INDEX);
    // the browser build keeps a proxy, not what the backend gave: the case the app is in
    expect(r.opened).not.toBe(opened);
    await vi.waitFor(() => expect(r.packs).toEqual(['/packs/good.mncp']));
    expect(r.packUse['/packs/forged.mncp']).toBe('it is not signed by one of your keys');
  });
});
