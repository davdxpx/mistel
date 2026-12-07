import { describe, expect, it, vi } from 'vitest';
import { DEFAULT_LOOK, LookStore, applyLook, parseLook } from './look.svelte';

function memory(): Storage {
  const m = new Map<string, string>();
  return {
    getItem: (k) => m.get(k) ?? null,
    setItem: (k, v) => void m.set(k, v),
    removeItem: (k) => void m.delete(k),
    clear: () => m.clear(),
    key: () => null,
    get length() {
      return m.size;
    },
  };
}

describe('the look', () => {
  it('reads what it can and keeps the default for the rest', () => {
    expect(parseLook(null)).toEqual(DEFAULT_LOOK);
    expect(parseLook('{ broken')).toEqual(DEFAULT_LOOK);
    expect(parseLook('[1,2]')).toEqual(DEFAULT_LOOK);
    expect(parseLook('{"theme":"dark","density":"compact","size":300,"motion":"reduced"}')).toEqual({
      ...DEFAULT_LOOK,
      density: 'compact',
      motion: 'reduced',
    });
  });

  it('applies at once and is there at the next start', () => {
    const storage = memory();
    const zoom = vi.fn(async () => {});
    const root = { dataset: {} as DOMStringMap };
    const a = new LookStore(storage, zoom);
    a.set({ theme: 'contrast', size: 110 });
    expect(zoom).toHaveBeenCalledWith(1.1);
    a.set({ density: 'compact' });
    expect(zoom).toHaveBeenCalledTimes(1);
    const b = new LookStore(storage, zoom);
    expect(b.current).toEqual({ theme: 'contrast', density: 'compact', motion: 'system', size: 110 });
    applyLook(b.current, root);
    expect(root.dataset).toMatchObject({ theme: 'contrast', density: 'compact', motion: 'system' });
  });

  it('never fails the start when the window cannot zoom', async () => {
    const s = new LookStore(memory(), async () => {
      throw new Error('no webview');
    });
    expect(() => s.set({ size: 125 })).not.toThrow();
    await Promise.resolve();
  });
});
