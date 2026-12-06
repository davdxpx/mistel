import { beforeAll, describe, expect, it } from 'vitest';
import { openHanded } from './opened';
import { registerBuiltinTabTypes } from './tabs/builtin';
import { workspace } from './workspace.svelte';

beforeAll(registerBuiltinTabTypes);

describe('Files the system hands to Mistel', () => {
  it('opens cheat files in the editor and packs in their tab, and nothing else', () => {
    openHanded(['/games/Lumen-Drift.MNCF', 'C:\\packs\\favourites.mncp', '/notes/readme.txt']);
    expect(workspace.tabs.map((t) => [t.kind, t.title])).toEqual([
      ['mncf', 'Lumen-Drift.MNCF'],
      ['pack', 'favourites.mncp'],
    ]);
    expect(workspace.activeTab?.kind).toBe('pack');
  });

  it('brings a file that is open already to the front instead of a second tab', () => {
    openHanded(['/games/Lumen-Drift.MNCF']);
    expect(workspace.tabs).toHaveLength(2);
    expect(workspace.activeTab?.title).toBe('Lumen-Drift.MNCF');
  });
});
