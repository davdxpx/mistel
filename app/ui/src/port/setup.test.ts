import { describe, expect, it } from 'vitest';
import type { Index } from '$lib/library/types';
import type { Backend, FileFacts, MainFacts } from '$lib/port/types';
import { Setup } from './setup.svelte';

const GAME = '0100000000ABC000';
const OLD = '0123456789ABCDEF';
const NEW = 'FEDCBA9876543210';
const LATER = '3333333333333333';

/** A made-up library: a file with 1.0.2, and dumps of 1.0.2 and 1.1.0. */
function index(): Index {
  return {
    files: [{
      path: 'C:/cheats/lumen-drift.mncf', in_pack: null, modified: 0, size: 1, error: null, name: 'Lumen Drift cheats',
      game_id: GAME, game_name: 'Lumen Drift', file_version: null, id: null, authors: [], signature: 'unsigned', key_ids: [],
      cheats: [], builds: [{ key: '1.0.2', version: '1.0.2', main: OLD }], warnings: [], fits: [],
    }],
    packs: [],
    dumps: [
      { path: 'D:/dumps/1.0.2/exefs', game_id: GAME, build_id: OLD, modules: ['main'] },
      { path: 'D:/dumps/1.1.0/exefs', game_id: GAME, build_id: NEW, modules: ['main'] },
    ],
    games: [{
      game_id: GAME, name: 'Lumen Drift', files: [0],
      versions: [
        { build_id: OLD, versions: ['1.0.2'], dump: 'D:/dumps/1.0.2/exefs' },
        { build_id: NEW, versions: ['1.1.0'], dump: 'D:/dumps/1.1.0/exefs' },
      ],
    }],
    problems: [],
  };
}

function backend(mains: Record<string, MainFacts>, files: Record<string, FileFacts> = {}): Backend {
  const no = async () => { throw new Error('not here'); };
  return {
    file: async (s) => {
      const f = files[s.path];
      if (!f) throw { kind: 'io', code: null, message: `[Errno 2] No such file or directory: '${s.path}'` };
      return f;
    },
    main: async (p) => mains[p] ?? Promise.reject({ kind: 'io', code: null, message: 'not there' }),
    run: no, stop: no, forget: no, target: no, write: no,
    listen: async () => () => {},
  };
}

describe('the Port setup', () => {
  it("picks both sides from the library: from the file's version with a dump, to the newest dump it lacks", () => {
    const s = new Setup(backend({}), index);
    s.choose('C:/cheats/lumen-drift.mncf');
    expect([s.fromVersion?.label, s.toVersion?.label, s.version]).toEqual(['1.0.2', '1.1.0', '1.1.0']);
    expect(s.problems).toEqual([]);
    expect(s.toWord).toBe('1.1.0');
    expect(s.inputs()).toEqual({
      source: { path: 'C:/cheats/lumen-drift.mncf', inPack: null },
      old: 'D:/dumps/1.0.2/exefs', new: 'D:/dumps/1.1.0/exefs', from: '1.0.2', version: '1.1.0',
    });
  });

  it('takes the version the Library names, and says what is missing', async () => {
    const s = new Setup(backend({}), index);
    await s.load('C:/cheats/lumen-drift.mncf', null, '1.0.2');
    expect(s.toVersion?.label).toBe('1.0.2');
    expect(s.problems).toContain('Pick the version the file has');
    expect(s.inputs()).toBeNull();
    s.pickTo(NEW);
    expect(s.problems).toContain('Pick the version the file has');
    s.from = OLD;
    expect(s.problems).toEqual([]);
  });

  it('takes a main picked by hand: one the file has for From, a new version for To', async () => {
    const mains = {
      'E:/old/main': { path: 'E:/old/main', buildId: OLD, size: 1 },
      'E:/later': { path: 'E:/later/exefs/main', buildId: LATER, size: 1 },
      'E:/plain.bin': { path: 'E:/plain.bin', buildId: null, size: 1 },
    };
    const s = new Setup(backend(mains), () => ({ ...index(), dumps: [], games: [] }));
    s.choose('C:/cheats/lumen-drift.mncf');
    expect(s.problems[0]).toMatch(/^No dump of 1.0.2/);
    await s.addMain('from', 'E:/old/main');
    expect(s.mainOf(s.fromVersion)?.path).toBe('E:/old/main');
    await s.addMain('from', 'E:/later');
    expect(s.note).toBe('The file has no build for that main (build 33333333)');
    await s.addMain('to', 'E:/plain.bin');
    expect(s.note).toMatch(/has no build ID/);
    await s.addMain('to', 'E:/later');
    expect(s.toVersion?.label).toBe('33333333');
    expect(s.version).toBe('');
    expect(s.toWord).toBe('33333333');
    s.version = '1.2.0';
    expect(s.toWord).toBe('1.2.0');
    expect(s.inputs()?.new).toBe('E:/later/exefs/main');
    expect(s.inputs()?.version).toBe('1.2.0');
  });

  it('reads a file outside the library, and says when it cannot', async () => {
    const facts: FileFacts = {
      file: 'mine.mncf', name: 'Mine', gameId: GAME, gameName: null, cheats: 2, signature: 'unsigned',
      builds: [{ key: '1.0.2', version: '1.0.2', main: OLD }],
    };
    const s = new Setup(backend({}, { 'E:/mine.mncf': facts }), index);
    await s.addFile('E:/mine.mncf');
    expect(s.file?.label).toBe('mine.mncf, outside the library');
    expect(s.files).toHaveLength(2);
    expect(s.toVersion?.label).toBe('1.1.0');
    await expect(s.addFile('E:/gone.mncf')).rejects.toMatchObject({ kind: 'io' });
  });
});
