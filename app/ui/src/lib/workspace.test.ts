import { beforeAll, describe, expect, it } from 'vitest';
import { registerTabType } from './tabs/registry';
import { Workspace, type KeyValueStore } from './workspace.svelte';

class Memory implements KeyValueStore {
  data = new Map<string, string>();
  getItem(k: string) { return this.data.get(k) ?? null; }
  setItem(k: string, v: string) { this.data.set(k, v); }
}

const view = (() => {}) as never;
let refuse = false;

beforeAll(() => {
  registerTabType({ kind: 'mncf', label: 'Cheat file', icon: 'file', screen: 'editor', view, beforeClose: (t) => !(refuse && t.dirty) });
  registerTabType({ kind: 'pack', label: 'Pack', icon: 'pack', screen: 'packs', view });
});

const file = (w: Workspace, name: string) => w.open('mncf', name, name, { path: name });

describe('Workspace tabs', () => {
  it('opens a tab once per kind and key and lights its screen', () => {
    const w = new Workspace();
    const a = file(w, 'a.mncf');
    file(w, 'b.mncf');
    expect(file(w, 'a.mncf').id).toBe(a.id);
    expect(w.tabs).toHaveLength(2);
    expect(w.active).toBe(a.id);
    expect(w.place).toBe('editor');
    w.go('library');
    expect(w.active).toBeNull();
    expect(w.place).toBe('library');
  });

  it('closes to the right neighbour, then the left, then the screen', async () => {
    const w = new Workspace();
    const a = file(w, 'a'), b = file(w, 'b'), c = file(w, 'c');
    w.activate(b.id);
    await w.close(b.id);
    expect(w.active).toBe(c.id);
    await w.close(c.id);
    expect(w.active).toBe(a.id);
    await w.close(a.id);
    expect(w.active).toBeNull();
    expect(w.screen).toBe('editor');
  });

  it('reopens closed tabs where they were, last closed first', async () => {
    const w = new Workspace();
    const a = file(w, 'a'), b = file(w, 'b');
    file(w, 'c');
    await w.close(b.id);
    await w.close(a.id);
    expect(w.reopen()?.key).toBe('a');
    expect(w.reopen()?.key).toBe('b');
    expect(w.tabs.map((t) => t.key)).toEqual(['a', 'b', 'c']);
    expect(w.reopen()).toBeUndefined();
  });

  it('keeps a tab whose kind says no, unless forced', async () => {
    const w = new Workspace();
    const a = file(w, 'a');
    w.setDirty(a.id, true);
    refuse = true;
    expect(await w.close(a.id)).toBe(false);
    expect(await w.close(a.id, true)).toBe(true);
    refuse = false;
  });

  it('moves and cycles in strip order', () => {
    const w = new Workspace();
    const a = file(w, 'a'), b = file(w, 'b'), c = file(w, 'c');
    w.move(c.id, 0);
    expect(w.tabs.map((t) => t.key)).toEqual(['c', 'a', 'b']);
    w.activate(b.id);
    w.cycle(1);
    expect(w.active).toBe(c.id);
    w.cycle(-1);
    expect(w.active).toBe(b.id);
    w.go('library');
    w.cycle(1);
    expect(w.active).toBe(c.id);
    expect(a.id).toBeTruthy();
  });

  it('restores tabs, the front tab and the closed list, and drops what it cannot read', async () => {
    const store = new Memory();
    const w = new Workspace(store);
    file(w, 'a');
    const p = w.open('pack', 'p', 'favourites.mncp', { path: 'p' });
    const gone = file(w, 'gone');
    await w.close(gone.id);
    w.activate(p.id);
    w.setDirty(p.id, true);

    const saved = JSON.parse(store.getItem('mistel.workspace')!);
    saved.tabs.push({ id: 'x', kind: 'unknown', key: 'k', title: 't', dirty: false, data: {} }, null);
    store.setItem('mistel.workspace', JSON.stringify(saved));

    const r = new Workspace(store);
    r.restore();
    expect(r.tabs.map((t) => t.key)).toEqual(['a', 'p']);
    expect(r.activeTab?.title).toBe('favourites.mncp');
    expect(r.activeTab?.dirty).toBe(true);
    expect(r.place).toBe('packs');
    expect(r.reopen()?.key).toBe('gone');
  });

  it('ignores a broken saved state', () => {
    const store = new Memory();
    store.setItem('mistel.workspace', '{not json');
    const w = new Workspace(store);
    w.restore();
    expect(w.tabs).toEqual([]);
    expect(w.screen).toBe('library');
  });
});
