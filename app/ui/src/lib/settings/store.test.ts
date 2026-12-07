import { describe, expect, it, vi } from 'vitest';
import { library } from '../library/store.svelte';
import { status } from '../status.svelte';
import { DEFAULT_SETTINGS, type KeyRow, type Settings, type SettingsBackend } from './api';
import { SettingsStore } from './store.svelte';

// Made up: one key, one trusted author, settings kept in memory.
const MINE: KeyRow = { name: 'Mine', key_id: '7f3a00000000c21e', public: 'AAAA', created: '2026-11-30', state: 'active', next: null, keychain: true };

function backend(over: Partial<SettingsBackend> = {}): SettingsBackend & { file: Settings } {
  const b: SettingsBackend & { file: Settings } = {
    file: { ...DEFAULT_SETTINGS, folders: ['C:/Cheats'] } as Settings,
    read: vi.fn(async () => structuredClone(b.file)),
    patch: vi.fn(async (c) => (b.file = { ...structuredClone(b.file), ...c })),
    folders: vi.fn(async () => ({ config: '/config', data: '/data' })),
    keychain: vi.fn(async () => ({ ok: true, message: null })),
    keys: vi.fn(async () => [MINE]),
    create: vi.fn(async (name: string) => ({ ...MINE, name })),
    importKey: vi.fn(async () => ({ ...MINE, was: null })),
    publicText: vi.fn(async () => 'algorithm = "ed25519"'),
    savePublic: vi.fn(async () => {}),
    rotate: vi.fn(async () => MINE),
    finish: vi.fn(async () => MINE),
    revoke: vi.fn(async () => MINE),
    backup: vi.fn(async () => {}),
    restore: vi.fn(async () => ({ ...MINE, was: null })),
    trust: vi.fn(async () => ({ keys: [{ name: 'riverbank', key_id: '3f2a000000007a60', public: 'BBBB' }], revoked: [] })),
    trustPreview: vi.fn(async () => ({ keys: [], revoked: [] })),
    trustAdd: vi.fn(async () => []),
    trustRemove: vi.fn(async () => {}),
    signature: vi.fn(async () => 'unknown-key'),
    ...over,
  };
  return b;
}

describe('settings store', () => {
  it('reads everything once and tells the Library and the status bar the keys', async () => {
    const api = backend();
    const s = new SettingsStore(api);
    await s.load();
    await s.load();
    expect(api.read).toHaveBeenCalledTimes(1);
    expect(api.keys).toHaveBeenCalledTimes(2);
    expect(s.trusted.keys[0].name).toBe('riverbank');
    expect(library.keys).toEqual([MINE]);
    expect(status.signingKey).toBe('Mine');
  });

  it('changes only what it names and keeps folders the Library wrote meanwhile', async () => {
    const api = backend();
    const s = new SettingsStore(api);
    await s.load();
    api.file.dumpFolders = ['D:/Dumps']; // written by the Library meanwhile
    expect(await s.patch({ author: 'Mine' })).toBe(true);
    expect(api.patch).toHaveBeenCalledWith({ author: 'Mine' });
    expect(api.file).toMatchObject({ author: 'Mine', folders: ['C:/Cheats'], dumpFolders: ['D:/Dumps'] });
    expect(s.settings.dumpFolders).toEqual(['D:/Dumps']);
  });

  it('a late answer about a key text is dropped', async () => {
    let first: (t: { keys: never[]; revoked: string[] }) => void = () => {};
    const api = backend({
      trustPreview: vi.fn()
        .mockImplementationOnce(() => new Promise((r) => (first = r)))
        .mockImplementationOnce(async () => ({ keys: [], revoked: ['new'] })),
    });
    const s = new SettingsStore(api);
    const old = s.previewTrust({ text: 'old' });
    expect(await s.previewTrust({ text: 'new' })).toEqual({ keys: [], revoked: ['new'] });
    first({ keys: [], revoked: ['old'] });
    expect(await old).toBeUndefined();
  });

  it('says why a key step failed and reads the keys again', async () => {
    const api = backend({ create: vi.fn(async () => Promise.reject({ kind: 'keychain', code: null, message: 'the keychain did not take the key' })) });
    const s = new SettingsStore(api);
    await s.load();
    const before = (api.keys as ReturnType<typeof vi.fn>).mock.calls.length;
    expect(await s.create('Mine 2027')).toBeNull();
    expect(s.busy).toBeNull();
    expect((api.keys as ReturnType<typeof vi.fn>).mock.calls.length).toBe(before + 1);
    expect(await s.backup(MINE.key_id, 'correct horse', '/backups/Mine.mistel-key')).toBe(true);
  });

  it('a broken settings file is said, not taken as empty', async () => {
    const s = new SettingsStore(backend({ read: vi.fn(async () => Promise.reject({ kind: 'value', code: null, message: 'settings.json: expected value' })) }));
    await s.load();
    expect(s.error).toContain('settings.json');
  });

  it('asks before cheats of an unknown key go to a device, only when asked to', async () => {
    const api = backend();
    const s = new SettingsStore(api);
    const ask = vi.fn(async (_text: string) => false);
    expect(await s.mayPush('/cheats/theirs.mncf', ask)).toBe(false);
    expect(ask.mock.calls[0][0]).toContain('theirs.mncf is signed by a key that is neither yours nor one you trust');
    (api.signature as ReturnType<typeof vi.fn>).mockResolvedValueOnce('verified');
    expect(await s.mayPush('/cheats/mine.mncf', ask)).toBe(true);
    // a revoked key, a file changed after signing, or a check that failed: asked too
    for (const [sig, words] of [['revoked', 'a key that is revoked'], ['invalid', 'changed after it was signed']] as const) {
      (api.signature as ReturnType<typeof vi.fn>).mockResolvedValueOnce(sig);
      expect(await s.mayPush('/cheats/x.mncf', ask)).toBe(false);
      expect(ask.mock.calls.at(-1)![0]).toContain(words);
    }
    (api.signature as ReturnType<typeof vi.fn>).mockRejectedValueOnce(new Error('no file'));
    expect(await s.mayPush('/cheats/gone.mncf', ask)).toBe(false);
    expect(ask.mock.calls.at(-1)![0]).toContain('could not be checked');
    await s.patch({ askUnknownKeys: false });
    expect(await s.mayPush('/cheats/theirs.mncf', ask)).toBe(true);
    expect(ask).toHaveBeenCalledTimes(4);
  });
});

describe('folders', () => {
  it('two quick removals both stay removed', async () => {
    // a Library whose writes take a while, as the Rust side does
    const lib = {
      config: { folders: ['/a', '/b', '/c'], dumpFolders: [], targets: [] } as { folders: string[]; dumpFolders: string[]; targets: { name: string; path: string }[] },
      loadConfig: vi.fn(async () => {}),
      setConfig: vi.fn(async (c: typeof lib.config) => {
        await new Promise((r) => setTimeout(r, 5));
        lib.config = c;
      }),
    };
    const s = new SettingsStore(backend(), lib);
    await Promise.all([
      s.setFolders((n) => ({ folders: n.folders.filter((x) => x !== '/a') })),
      s.setFolders((n) => ({ folders: n.folders.filter((x) => x !== '/b') })),
    ]);
    expect(lib.config.folders).toEqual(['/c']);
    expect(lib.setConfig).toHaveBeenCalledTimes(2);
  });
});
