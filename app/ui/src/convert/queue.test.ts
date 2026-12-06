import { describe, expect, it } from 'vitest';
import type { Backend, DumpInfo, Found, Job, JobResult, Progress, SaveRequest, SourceFile } from './api';
import { AUTO, NONE } from './plan';
import { DEFAULTS, Queue } from './queue.svelte';

const GAME = '0100000000ABC000';
const B1 = '0123456789ABCDEF';
const B2 = '1122334455667788';

function src(over: Partial<SourceFile>): SourceFile {
  return {
    path: '/drop/x.txt', entry: null, name: 'x.txt', kind: 'atmosphere', buildId: B1, gameId: GAME, gameName: null,
    version: null, count: 2, sections: 0, ...over,
  };
}

/** Made-up drops: each path holds what this table says. */
const DROPS: Record<string, SourceFile[]> = {
  '/drop/lumen-drift 1.0.2.txt': [src({ path: '/drop/lumen-drift 1.0.2.txt', name: 'lumen-drift 1.0.2.txt', version: '1.0.2' })],
  '/drop/lumen-drift 1.0.0.txt': [src({ path: '/drop/lumen-drift 1.0.0.txt', name: 'lumen-drift 1.0.0.txt', buildId: B2, version: '1.0.0' })],
  '/drop/harbor-kart.pchtxt': [src({ path: '/drop/harbor-kart.pchtxt', name: 'harbor-kart.pchtxt', kind: 'pchtxt', gameId: null, count: 4 })],
  '/drop/both': [
    src({ path: '/drop/both/a.txt', name: 'both/a.txt' }),
    src({ path: '/drop/both/b.txt', name: 'both/b.txt', gameId: '0100000000DEF000', buildId: B2 }),
  ],
  '/drop/fav.mncf': [src({ path: '/drop/fav.mncf', name: 'fav.mncf', kind: 'mncf', buildId: null })],
  '/drop/readme.txt': [],
};

function result(job: Job): JobResult {
  const keys = job.sources.map((s) => s.version ?? s.buildId ?? '');
  return {
    text: `made from ${job.sources.map((s) => s.file.name).join(', ')}\n`, name: job.name ?? 'x', gameId: job.gameId,
    gameName: null, authors: job.author ? [job.author] : [], warnings: [], notes: [],
    builds: keys.map((key, i) => ({ key, buildId: job.sources[i].buildId, version: key, checked: null, excluded: 0, sources: [i] })),
    cheats: keys.map((key) => ({ id: 'c', name: 'Coins', build: key, outcome: 'pattern', why: '', notes: [] })),
  };
}

function fake(over: Partial<Backend> = {}) {
  const log: string[] = [];
  const saved: SaveRequest[] = [];
  let hear: ((p: Progress) => void) | null = null;
  let release: (() => void) | null = null;
  const api: Backend = {
    inspect: async (paths) =>
      paths.map((p): Found => ({
        path: p, name: p.split('/').pop()!, container: p.endsWith('both') ? 'folder' : 'file', sources: DROPS[p] ?? [],
        skipped: [], others: 0, error: DROPS[p]?.length ? null : 'Not a cheat file Mistel reads',
      })),
    dumps: async () => [] as DumpInfo[],
    run: async (job) => {
      log.push(`run ${job.sources.map((s) => s.file.name).join(' + ')}`);
      hear?.({ job: job.id, done: 1, total: 2 });
      if (job.sources.some((s) => s.file.name.includes('slow'))) await new Promise<void>((r) => (release = r));
      return result(job);
    },
    stop: async () => {
      log.push('stop');
      release?.();
      return true;
    },
    save: async (req) => {
      saved.push(req);
      return { path: `${req.folder ?? '/drop'}/${req.name}.mncf`, written: true };
    },
    back: async () => ({ rows: [], conflicts: [] }),
    progress: async (on) => {
      hear = on;
      return () => (hear = null);
    },
    ...over,
  };
  return { api, log, saved, progressSeen: () => hear };
}

function memory() {
  const m = new Map<string, string>();
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), m };
}

describe('the queue', () => {
  it('looks into what is dropped, once per path', async () => {
    const { api } = fake();
    const q = new Queue(api, null, () => []);
    await q.add(['/drop/lumen-drift 1.0.2.txt', '/drop/readme.txt']);
    expect(q.items.map((i) => [i.name, i.state, i.message])).toEqual([
      ['lumen-drift 1.0.2.txt', 'idle', null],
      ['readme.txt', 'failed', 'Not a cheat file Mistel reads'],
    ]);
    expect(q.selected).toBe(q.items[0].id);
    await q.add(['/drop/readme.txt']);
    expect(q.items.length).toBe(2);
    expect(q.selected).toBe(q.items[1].id);
  });

  it('converts one file after another: Done, Merged in, and rows that still need something wait', async () => {
    const { api, log, saved } = fake();
    const q = new Queue(api, null, () => []);
    q.settings.author = ' Mine ';
    await q.add(['/drop/lumen-drift 1.0.2.txt', '/drop/lumen-drift 1.0.0.txt', '/drop/harbor-kart.pchtxt']);
    expect(q.ready.map((i) => i.name)).toEqual(['lumen-drift 1.0.2.txt', 'lumen-drift 1.0.0.txt']);
    expect(q.need(q.items[2])).toBe('Add the dump of 01234567: a patch needs the code it patches');
    await q.run();
    expect(log).toEqual(['run lumen-drift 1.0.2.txt + lumen-drift 1.0.0.txt']);
    expect(q.items.map((i) => i.state)).toEqual(['done', 'merged', 'idle']);
    expect(q.items[1].mergedInto).toBe(q.items[0].id);
    const [r] = q.results;
    expect(r.job).toMatchObject({ gameId: GAME, name: 'lumen-drift', origin: 'lumen-drift 1.0.2.txt', author: 'Mine', values: true });
    expect(r.saved).toBe('/drop/lumen-drift.mncf');
    expect(saved[0]).toMatchObject({ beside: '/drop/lumen-drift 1.0.2.txt', folder: null, name: 'lumen-drift' });
    expect(q.resultsOf(q.items[1])).toEqual([r]);
    expect(q.running).toBe(false);
  });

  it('makes one file per version without merge, and saves into the chosen folder', async () => {
    const { api, log, saved } = fake();
    const q = new Queue(api, null, () => []);
    Object.assign(q.settings, { merge: false, saveTo: 'folder', folder: '/out' });
    await q.add(['/drop/lumen-drift 1.0.2.txt', '/drop/lumen-drift 1.0.0.txt']);
    await q.run();
    expect(log.length).toBe(2);
    expect(q.items.map((i) => i.state)).toEqual(['done', 'done']);
    expect(saved.map((s) => [s.folder, s.beside])).toEqual([['/out', null], ['/out', null]]);
  });

  it('names each file of a row with several games by its game', async () => {
    const { api, saved } = fake();
    const q = new Queue(api, null, () => []);
    await q.add(['/drop/both']);
    await q.run();
    expect(saved.map((s) => s.name)).toEqual([`both ${GAME}`, 'both 0100000000DEF000']);
    expect(q.items[0].results.length).toBe(2);
  });

  it('reads a .mncf file where it is, without saving a copy', async () => {
    const { api, saved } = fake();
    const q = new Queue(api, null, () => []);
    await q.add(['/drop/fav.mncf']);
    await q.run();
    expect(q.results[0].saved).toBe('/drop/fav.mncf');
    expect(saved).toEqual([]);
  });

  it('shows progress while a file converts', async () => {
    const { api } = fake();
    const q = new Queue(api, null, () => []);
    await q.add(['/drop/lumen-drift 1.0.2.txt']);
    let seen: unknown = null;
    const run = api.run;
    api.run = async (job) => {
      const r = run(job);
      await Promise.resolve();
      seen = { ...q.items[0].progress };
      return r;
    };
    await q.run();
    expect(seen).toEqual({ done: 1, total: 2 });
    expect(q.items[0].progress).toBeNull();
  });

  it('can be stopped: the file that runs stops, the rest waits as stopped', async () => {
    DROPS['/drop/slow.txt'] = [src({ path: '/drop/slow.txt', name: 'slow.txt', gameId: '0100000000DEF000' })];
    let started = () => {};
    const begun = new Promise<void>((r) => (started = r));
    const { api, log } = fake({
      run: async (job) => {
        log.push(`run ${job.sources[0].file.name}`);
        if (job.sources[0].file.name === 'slow.txt') {
          started();
          await new Promise<void>((r) => setTimeout(r, 5));
          throw { code: 'stopped', message: 'Stopped' };
        }
        return result(job);
      },
    });
    const q = new Queue(api, null, () => []);
    await q.add(['/drop/slow.txt', '/drop/lumen-drift 1.0.2.txt']);
    const running = q.run();
    await begun;
    expect(q.running).toBe(true);
    q.stop();
    await running;
    expect(log).toEqual(['run slow.txt', 'stop']);
    expect(q.items.map((i) => i.state)).toEqual(['stopped', 'stopped']);
    expect(q.ready.length).toBe(2);
  });

  it('names what failed and goes on with the next file', async () => {
    const { api } = fake({
      run: async (job) => {
        if (job.sources[0].buildId === B1) throw { code: 'convert', message: 'the file has no cheat with code' };
        return result(job);
      },
    });
    const q = new Queue(api, null, () => []);
    q.settings.merge = false;
    await q.add(['/drop/lumen-drift 1.0.2.txt', '/drop/lumen-drift 1.0.0.txt']);
    await q.run();
    expect(q.items.map((i) => [i.state, i.message])).toEqual([
      ['failed', 'the file has no cheat with code'],
      ['done', null],
    ]);
  });

  it('keeps a file that did not save, and saves it again', async () => {
    let fails = true;
    const { api } = fake({
      save: async (req) => {
        if (fails) throw { code: 'error', message: '/drop is not a folder' };
        return { path: `/out/${req.name}.mncf`, written: true };
      },
    });
    const q = new Queue(api, null, () => []);
    await q.add(['/drop/lumen-drift 1.0.2.txt']);
    await q.run();
    expect(q.items[0].state).toBe('done');
    expect(q.results[0]).toMatchObject({ saved: null, saveError: '/drop is not a folder' });
    fails = false;
    await q.retrySave(q.results[0]);
    expect(q.results[0]).toMatchObject({ saved: '/out/lumen-drift.mncf', saveError: null });
  });

  it('converts a row again after a choice changes, and takes rows out', async () => {
    const { api, log } = fake();
    const q = new Queue(api, null, () => []);
    await q.add(['/drop/lumen-drift 1.0.2.txt', '/drop/lumen-drift 1.0.0.txt']);
    await q.run();
    q.choose(q.items[0].id, { code: NONE });
    expect(q.items[0].state).toBe('idle');
    expect(q.ready.map((i) => i.name)).toEqual(['lumen-drift 1.0.2.txt']);
    await q.run();
    expect(log.length).toBe(2);
    q.remove(q.items[0].id);
    expect(q.items.map((i) => i.name)).toEqual(['lumen-drift 1.0.0.txt']);
    expect(q.selected).toBe(q.items[0].id);
  });

  it('keeps its settings, and ignores broken ones', () => {
    const store = memory();
    const q = new Queue(fake().api, store, () => []);
    Object.assign(q.settings, { author: 'Mine', asm: false });
    q.saveSettings();
    expect(new Queue(fake().api, store, () => []).settings).toEqual({ ...DEFAULTS, author: 'Mine', asm: false });
    store.setItem('mistel.convert', '{"merge":"yes","saveTo":"cloud","values":false}');
    expect(new Queue(fake().api, store, () => []).settings).toEqual({ ...DEFAULTS, values: false });
    store.setItem('mistel.convert', '{broken');
    expect(new Queue(fake().api, store, () => []).settings).toEqual(DEFAULTS);
  });

  it('asks the dumps folders for the game code', async () => {
    const d: DumpInfo = { path: '/dumps/a', gameId: GAME, changed: false, modules: [{ name: 'main', buildId: B1 }] };
    const asked: string[][] = [];
    const { api } = fake({ dumps: async (f) => (asked.push(f), [d]) });
    const q = new Queue(api, null, () => ['/dumps']);
    await q.add(['/drop/harbor-kart.pchtxt']);
    expect(q.need(q.items[0])).toBe('Add the dump of 01234567: a patch needs the code it patches');
    await q.refreshDumps();
    expect(asked).toEqual([['/dumps']]);
    expect(q.need(q.items[0])).toBeNull();
    expect(q.items[0].choices.code).toBe(AUTO);
  });
});
