import { describe, expect, it } from 'vitest';
import { fuzzy, rank } from './fuzzy';

describe('fuzzy', () => {
  it('matches letters in order and leaves out the rest', () => {
    expect(fuzzy('lib', 'Library')).not.toBeNull();
    expect(fuzzy('bil', 'Library')).toBeNull();
    expect(fuzzy('', 'Library')).toEqual({ score: 0, hits: [] });
  });

  it('prefers word starts', () => {
    expect(fuzzy('ic', 'Import and convert')!.hits).toEqual([0, 11]);
  });

  it('ranks word starts and runs first', () => {
    const items = ['Test on a device', 'Import and convert', 'Port'];
    expect(rank('ic', items, (s) => s).map((r) => r.item)[0]).toBe('Import and convert');
    expect(rank('port', items, (s) => s).map((r) => r.item)).toEqual(['Port', 'Import and convert']);
  });

  it('keeps the given order for an empty query', () => {
    expect(rank(' ', ['b', 'a'], (s) => s).map((r) => r.item)).toEqual(['b', 'a']);
  });
});
