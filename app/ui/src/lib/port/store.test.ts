import { describe, expect, it } from 'vitest';
import { Ports, PortRun, type Ask, type Inputs } from './store.svelte';
import type { Backend, CheatView, PortProgress, PortView, RunRequest, Target, WriteRequest, Written } from './types';

const how = { by: 'code', alike: 9, function: false, via: null, agree: null, into: null };

function cheat(index: number, over: Partial<CheatView> = {}): CheatView {
  return {
    index, id: `c${index}`, name: `Cheat ${index}`, group: null, outcome: 'ported', words: 'ported', good: true, changes: true,
    fitBefore: false, fitAfter: true, reason: '', raw: false,
    places: [{
      op: 'patch', outcome: 'moved', old: '0x400', new: '0x1400', path: false, inside: false, how, section: 'code', expect: null,
      oldBytes: null, newBytes: null, listed: '', oldListing: [], newListing: [],
    }],
    ...over,
  };
}

function view(): PortView {
  return {
    file: 'lumen-drift.mncf', name: 'Lumen Drift', gameId: '0100000000ABC000', gameName: null, added: true, signed: false,
    old: { key: '1.0.2', version: '1.0.2', buildId: '0123456789ABCDEF' },
    new: { key: '1.1.0', version: '1.1.0', buildId: 'FEDCBA9876543210' },
    cheats: [cheat(0), cheat(1, { outcome: 'changed', good: false, fitAfter: false }), cheat(2), cheat(3, { outcome: 'fits', changes: false })],
    before: 0, fit: 3, total: 4,
  };
}

const INPUTS: Inputs = { source: { path: 'C:/cheats/lumen-drift.mncf', inPack: null }, old: 'D:/dumps/1.0.2', new: 'D:/dumps/1.1.0', from: null, version: '1.1.0' };

/** A made-up backend: runs end when the test says, writes are kept. */
function fake(target: Target = { path: 'C:/cheats/lumen-drift.mncf', exists: true, inPack: false }) {
  const runs: RunRequest[] = [];
  const writes: WriteRequest[] = [];
  const stops: string[] = [];
  let hear: ((p: PortProgress) => void) | null = null;
  let finish: ((v: PortView) => void) | null = null;
  let fail: ((e: unknown) => void) | null = null;
  const api: Backend = {
    file: async () => { throw new Error('not here'); },
    main: async () => { throw new Error('not here'); },
    run: (r) => {
      runs.push(r);
      return new Promise((res, rej) => ((finish = res), (fail = rej)));
    },
    stop: async (run) => {
      stops.push(run);
      fail?.({ kind: 'cancelled', code: null, message: 'cancelled' });
      return true;
    },
    forget: async () => {},
    target: async () => target,
    write: async (w): Promise<Written> => {
      writes.push(w);
      if (w.to.endsWith('locked.mncf')) throw { kind: 'io', code: null, message: 'locked.mncf: [Errno 13] Permission denied' };
      return { path: w.to, build: '1.1.0', version: '1.1.0', taken: w.take.filter(Boolean).length, fit: 3, total: 4 };
    },
    listen: async (h) => {
      hear = h;
      return () => (hear = null);
    },
  };
  return { api, runs, writes, stops, hear: (p: PortProgress) => hear?.(p), finish: (v: PortView) => finish?.(v), fail: (e: unknown) => fail?.(e) };
}

function asking(over: Partial<Ask> = {}): Ask & { asked: string[] } {
  const asked: string[] = [];
  return {
    asked,
    replace: async (p) => (asked.push(`replace ${p}`), 'replace'),
    saveAs: async (p) => (asked.push(`save ${p}`), p),
    blocked: () => null,
    ...over,
  };
}

async function done(f: ReturnType<typeof fake>, r: PortRun, v = view()) {
  const p = r.start(INPUTS);
  f.finish(v);
  await p;
}

describe('a port run', () => {
  it('runs, hears its progress, and starts at the first cheat that needs a hand', async () => {
    const f = fake();
    const ports = new Ports(f.api);
    const r = ports.of('t');
    await Promise.resolve();
    const p = r.start(INPUTS);
    expect(r.phase).toBe('running');
    f.hear({ run: 't', attempt: 1, stage: 'places', done: 2, total: 4 });
    f.hear({ run: 'other', attempt: 1, stage: 'places', done: 9, total: 9 });
    expect(r.progress).toEqual({ run: 't', attempt: 1, stage: 'places', done: 2, total: 4 });
    f.finish(view());
    await p;
    expect(r.phase).toBe('done');
    expect(r.sel).toBe(1);
    expect(f.runs[0]).toEqual({ run: 't', ...INPUTS, attempt: 1 });
  });

  it('stops: the run ends as stopped, nothing is written', async () => {
    const f = fake();
    const r = new PortRun('t', f.api);
    const p = r.start(INPUTS);
    await r.stop();
    await p;
    expect(r.phase).toBe('stopped');
    expect(f.stops).toEqual(['t']);
    expect(f.writes).toEqual([]);
    expect(await r.write(asking())).toBeNull();
  });

  it('a late progress event of a stopped run does not move the next one', async () => {
    const f = fake();
    const r = new PortRun('t', f.api);
    const first = r.start(INPUTS);
    await r.stop();
    await first;
    void r.start(INPUTS);
    r.hear({ run: 't', attempt: 1, stage: 'places', done: 3, total: 4 });
    expect(r.progress).toBeNull();
    r.hear({ run: 't', attempt: 2, stage: 'read', done: 1, total: 2 });
    expect(r.progress?.attempt).toBe(2);
  });

  it("a tab opened again for the same port ignores the stopped run's late events", async () => {
    const f = fake();
    const ports = new Ports(f.api);
    const first = ports.of('t');
    const running = first.start(INPUTS);
    await first.stop();
    await running;
    await ports.drop('t');
    const again = ports.of('t');
    void again.start(INPUTS);
    const [old, now] = [f.runs[0].attempt, f.runs[1].attempt];
    expect(now).not.toBe(old);
    again.hear({ run: 't', attempt: old, stage: 'places', done: 3, total: 4 });
    expect(again.progress).toBeNull();
    again.hear({ run: 't', attempt: now, stage: 'read', done: 1, total: 2 });
    expect(again.progress?.attempt).toBe(now);
  });

  it('a run that fails says why', async () => {
    const f = fake();
    const r = new PortRun('t', f.api);
    const p = r.start(INPUTS);
    f.fail({ kind: 'value', code: null, message: 'Both mains are build 0123456789ABCDEF: pick the dump of the new version' });
    await p;
    expect(r.phase).toBe('failed');
    expect(r.error).toMatch(/^Both mains/);
  });
});

describe('decisions', () => {
  it('accepts, leaves and moves on, and keeps them in the tab', async () => {
    const f = fake();
    const kept: unknown[] = [];
    const r = new PortRun('t', f.api, {}, (d) => kept.push(d));
    await done(f, r);
    r.sel = 0;
    expect(r.decide(0, 'accept')).toBe(true);
    expect(r.sel).toBe(1);
    expect(r.decide(1, 'accept')).toBe(false);
    expect(r.decide(3, 'leave')).toBe(false);
    expect(r.decide(1, 'leave')).toBe(true);
    expect(r.unsaved).toBe(true);
    expect(r.leaveRest()).toBe(1);
    expect(r.decisions).toEqual({ c0: 'accept', c1: 'leave', c2: 'leave' });
    expect(kept.at(-1)).toEqual({ c0: 'accept', c1: 'leave', c2: 'leave' });
  });

  it('drops decisions for cheats the file no longer has when it runs again', async () => {
    const f = fake();
    const r = new PortRun('t', f.api, { c0: 'leave', gone: 'accept' });
    await done(f, r);
    expect(r.decisions).toEqual({ c0: 'leave' });
  });

  it('keeps the selection in the filtered list', async () => {
    const f = fake();
    const r = new PortRun('t', f.api);
    await done(f, r);
    r.filter('changed');
    expect(r.sel).toBe(1);
    r.filter('code');
    expect(r.list.map((c) => c.index)).toEqual([0, 2]);
    expect(r.sel).toBe(0);
    r.move(1);
    expect(r.sel).toBe(2);
  });
});

describe('writing', () => {
  it('asks before it replaces the file, then writes what the player took', async () => {
    const f = fake();
    const r = new PortRun('t', f.api, { c2: 'leave' });
    await done(f, r);
    const a = asking();
    const w = await r.write(a);
    expect(a.asked).toEqual(['replace C:/cheats/lumen-drift.mncf']);
    expect(f.writes[0]).toEqual({ run: 't', take: [true, false, false, false], to: 'C:/cheats/lumen-drift.mncf', replace: true });
    expect(w?.taken).toBe(1);
    expect(r.phase).toBe('written');
    expect(r.unsaved).toBe(false);
    expect(r.decide(0, 'leave')).toBe(false);
  });

  it('saves as a new file beside the old one, or not at all', async () => {
    const f = fake();
    const r = new PortRun('t', f.api);
    await done(f, r);
    expect(await r.write(asking({ replace: async () => 'cancel' }))).toBeNull();
    expect(await r.write(asking({ replace: async () => 'save-as', saveAs: async () => null }))).toBeNull();
    expect(f.writes).toEqual([]);
    const a = asking({ replace: async () => 'save-as' });
    await r.write(a);
    expect(a.asked).toEqual(['save C:/cheats/lumen-drift-1.1.0.mncf']);
    expect(f.writes[0].to).toBe('C:/cheats/lumen-drift-1.1.0.mncf');
  });

  it('writes a file from a pack beside the pack, after the save dialog', async () => {
    const f = fake({ path: 'C:/packs/lumen.mncf', exists: false, inPack: true });
    const r = new PortRun('t', f.api);
    await done(f, r);
    const a = asking();
    await r.write(a);
    expect(a.asked).toEqual(['save C:/packs/lumen.mncf']);
    expect(f.writes[0].to).toBe('C:/packs/lumen.mncf');
  });

  it('never writes over a file with unsaved changes in the editor, and keeps the result after a failed write', async () => {
    const f = fake();
    const r = new PortRun('t', f.api);
    await done(f, r);
    expect(await r.write(asking({ blocked: () => 'lumen-drift.mncf has changes in the editor' }))).toBeNull();
    expect(r.writeError).toMatch(/changes in the editor/);
    expect(f.writes).toEqual([]);
    expect(await r.write(asking({ replace: async () => 'save-as', saveAs: async () => 'C:/cheats/locked.mncf' }))).toBeNull();
    expect(r.phase).toBe('done');
    expect(r.writeError).toMatch(/Permission denied/);
    expect(await r.write(asking())).not.toBeNull();
  });

  it('a second Ctrl S while the first write asks does not write twice', async () => {
    const f = fake();
    const r = new PortRun('t', f.api);
    await done(f, r);
    let answer: (a: 'replace') => void = () => {};
    const slow = asking({ replace: () => new Promise((res) => (answer = res)) });
    const first = r.write(slow);
    expect(await r.write(asking())).toBeNull();
    answer('replace');
    await first;
    expect(f.writes).toHaveLength(1);
  });

  it('no run starts while a write asks where to write', async () => {
    const f = fake();
    const r = new PortRun('t', f.api);
    await done(f, r);
    let answer: (a: 'replace') => void = () => {};
    const writing = r.write(asking({ replace: () => new Promise((res) => (answer = res)) }));
    await r.start(INPUTS);
    expect(f.runs).toHaveLength(1);
    answer('replace');
    expect(await writing).not.toBeNull();
    expect(r.phase).toBe('written');
  });

  it('a fix that is not written leaves the decision as it was', async () => {
    const f = fake();
    const r = new PortRun('t', f.api, { c1: 'leave' });
    await done(f, r);
    expect(await r.fix(1, asking({ replace: async () => 'cancel' }))).toBeNull();
    expect(r.decisions).toEqual({ c1: 'leave' });
    expect(await r.fix(0, asking({ replace: async () => 'cancel' }))).toBeNull();
    expect(r.decisions).toEqual({ c1: 'leave' });
    const w = await r.fix(0, asking());
    expect(w).not.toBeNull();
    expect(r.decisions.c0).toBe('fix');
  });

  it('fix takes what the port found, also for a cheat that needs a hand', async () => {
    const f = fake();
    const r = new PortRun('t', f.api);
    await done(f, r);
    expect(r.decide(1, 'fix', false)).toBe(true);
    await r.write(asking());
    expect(f.writes[0].take).toEqual([true, true, true, false]);
  });
});
