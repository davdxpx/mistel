import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Backend, CheatView, Check, Edit, Model, Parsed } from './api';
import { CHECK_WAIT, Doc, PARSE_WAIT } from './doc.svelte';

/**
 * A made-up backend: a "file" is one cheat name per line, a line starting with "!" does not read.
 * Form changes rename a cheat; each call is logged so the tests can see what reached Rust.
 */
function cheat(index: number, name: string): CheatView {
  return {
    index, id: `c${index}`, name, about: null, group: null, tags: [], master: false, run: 'on', duration: null,
    hold: null, toggle: null, press: null, requires: [], excludes: [], radio: null, problem: null, values: [],
  };
}

function parse(text: string): Parsed {
  const lines = text.split('\n').filter(Boolean);
  if (lines.some((l) => l.startsWith('!'))) return { model: null, error: { code: 'toml', message: 'broken line' } };
  const model: Model = { name: 'Made up', gameId: '0100000000ABC000', gameName: null, builds: [], cheats: lines.map((l, i) => cheat(i, l)), presets: [] };
  return { model, error: null };
}

function fake(files: Record<string, string>) {
  const log: string[] = [];
  const api: Backend = {
    read: async (path) => {
      if (!(path in files)) throw new Error(`${path}: not found`);
      return { text: files[path], modified: 1000 };
    },
    parse: async (text) => {
      log.push(`parse ${JSON.stringify(text)}`);
      return parse(text);
    },
    edit: async (text, e: Edit) => {
      log.push(`edit ${JSON.stringify(text)}`);
      const lines = text.split('\n').filter(Boolean);
      if (e.op === 'set' && e.value?.t === 'str') lines[e.cheat] = e.value.v;
      if (e.op === 'addCheat') lines.push('New cheat');
      const out = lines.join('\n') + '\n';
      return { text: out, parsed: parse(out), cheat: e.op === 'set' ? e.cheat : lines.length - 1, reformatted: false };
    },
    check: async (r) => {
      log.push(`check ${r.cheat} ${r.build}`);
      return { errors: 0, warnings: 0, problems: [], builds: [], checked: null, places: [], detail: [], note: null } as Check;
    },
    save: async (path, text) => {
      log.push(`save ${path}`);
      files[path] = text;
    },
  };
  return { api, log, files };
}

function store() {
  const m = new Map<string, string>();
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), removeItem: (k: string) => void m.delete(k), m };
}

const rename = (cheat: number, v: string): Edit => ({ op: 'set', cheat, key: ['name'], value: { t: 'str', v } });

describe('Doc', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('opens a file into the form', async () => {
    const { api } = fake({ 'a.mncf': 'Run speed\nMoon jump\n' });
    const dirty: boolean[] = [];
    const d = new Doc('a.mncf', api, { onDirty: (x) => dirty.push(x) });
    await d.ready;
    expect(d.status).toBe('ready');
    expect(d.model?.cheats.map((c) => c.name)).toEqual(['Run speed', 'Moon jump']);
    expect(d.dirty).toBe(false);
    expect(dirty).toEqual([false]);
    expect(d.savedAt).toBe(1000);
  });

  it('says why a file does not open', async () => {
    const d = new Doc('gone.mncf', fake({}).api);
    await d.ready;
    expect(d.status).toBe('failed');
    expect(d.failure).toContain('not found');
  });

  it('a form change becomes the source text, and the source reads back into the form', async () => {
    const { api } = fake({ 'a.mncf': 'Run speed\n' });
    const d = new Doc('a.mncf', api);
    await d.ready;
    await d.edit(rename(0, 'Run faster'));
    expect(d.text).toBe('Run faster\n');
    expect(d.model?.cheats[0].name).toBe('Run faster');
    expect(d.dirty).toBe(true);

    d.setText('Run faster\nTime stops\n');
    expect(d.model?.cheats).toHaveLength(1); // the form waits for typing to pause
    await vi.advanceTimersByTimeAsync(PARSE_WAIT);
    expect(d.model?.cheats.map((c) => c.name)).toEqual(['Run faster', 'Time stops']);
  });

  it('keeps the last form while the source does not read', async () => {
    const { api } = fake({ 'a.mncf': 'Run speed\n' });
    const d = new Doc('a.mncf', api);
    await d.ready;
    d.setText('Run speed\n!oops\n');
    await vi.advanceTimersByTimeAsync(PARSE_WAIT);
    expect(d.error?.code).toBe('toml');
    expect(d.model?.cheats[0].name).toBe('Run speed');
    d.setText('Run speed\n');
    await vi.advanceTimersByTimeAsync(PARSE_WAIT);
    expect(d.error).toBeNull();
  });

  it('runs form changes one after another on the latest text', async () => {
    const { api } = fake({ 'a.mncf': 'A\nB\n' });
    const d = new Doc('a.mncf', api);
    await d.ready;
    const a = d.edit(rename(0, 'A2'));
    const b = d.edit(rename(1, 'B2'));
    await Promise.all([a, b]);
    expect(d.text).toBe('A2\nB2\n');
  });

  it('a form change lands on source typing that was not read yet', async () => {
    const { api, log } = fake({ 'a.mncf': 'A\n' });
    const d = new Doc('a.mncf', api);
    await d.ready;
    d.setText('A\nB\n');
    await d.edit(rename(1, 'B2'));
    expect(log).toContain('edit "A\\nB\\n"');
    expect(d.text).toBe('A\nB2\n');
  });

  it('saves the text after pending changes and is clean again', async () => {
    const { api, files } = fake({ 'a.mncf': 'A\n' });
    const dirty: boolean[] = [];
    const d = new Doc('a.mncf', api, { onDirty: (x) => dirty.push(x) });
    await d.ready;
    void d.edit(rename(0, 'A2'));
    expect(await d.save()).toBe(true);
    expect(files['a.mncf']).toBe('A2\n');
    expect(d.dirty).toBe(false);
    expect(dirty.at(-1)).toBe(false);
  });

  it('a failed save keeps the changes and says so', async () => {
    const { api } = fake({ 'a.mncf': 'A\n' });
    api.save = async () => { throw new Error('disk full'); };
    const errors: string[] = [];
    const d = new Doc('a.mncf', api, { onError: (m) => errors.push(m) });
    await d.ready;
    await d.edit(rename(0, 'A2'));
    expect(await d.save()).toBe(false);
    expect(d.dirty).toBe(true);
    expect(errors[0]).toContain('disk full');
  });

  it('keeps unsaved text as a draft and brings it back', async () => {
    const drafts = store();
    const { api } = fake({ 'a.mncf': 'A\n' });
    const d = new Doc('a.mncf', api, { drafts });
    await d.ready;
    await d.edit(rename(0, 'A2'));
    await vi.advanceTimersByTimeAsync(CHECK_WAIT);
    expect(drafts.m.get('mistel.draft:a.mncf')).toBe('A2\n');

    const again = new Doc('a.mncf', api, { drafts });
    await again.ready;
    expect(again.text).toBe('A2\n');
    expect(again.dirty).toBe(true);

    again.discard();
    expect(drafts.m.size).toBe(0);
  });

  it('checks again after edits, a new cheat in front and another build', async () => {
    const { api, log } = fake({ 'a.mncf': 'A\nB\n' });
    const d = new Doc('a.mncf', api);
    await d.ready;
    await vi.advanceTimersByTimeAsync(CHECK_WAIT);
    expect(log.filter((l) => l.startsWith('check'))).toEqual(['check 0 null']);
    d.select(1);
    await vi.advanceTimersByTimeAsync(0);
    d.pickBuild('1.0.2');
    await vi.advanceTimersByTimeAsync(0);
    expect(log.filter((l) => l.startsWith('check')).slice(1)).toEqual(['check 1 null', 'check 1 1.0.2']);
    expect(d.checkedCheat).toBe(1);
  });

  it('a new cheat comes to the front', async () => {
    const { api } = fake({ 'a.mncf': 'A\n' });
    const d = new Doc('a.mncf', api);
    await d.ready;
    await d.edit({ op: 'addCheat', group: null });
    expect(d.sel).toBe(1);
    expect(d.model?.cheats[1].name).toBe('New cheat');
  });
});
