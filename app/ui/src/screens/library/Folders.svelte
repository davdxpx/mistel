<script lang="ts">
  import { slide } from 'svelte/transition';
  import Button from '../../components/Button.svelte';
  import { MID, ease, ms } from '$lib/motion';
  import { baseName } from '$lib/library/model';
  import { library } from '$lib/library/store.svelte';
  import type { Config } from '$lib/library/types';

  /** The folders of the library, until the Settings screen keeps them: cheat files, dumps, and places the cheats run. */

  type List = 'folders' | 'dumpFolders' | 'targets';
  const LISTS: { key: List; title: string; about: string }[] = [
    { key: 'folders', title: 'Cheat files', about: 'Folders with .mncf files and .mncp packs' },
    { key: 'dumpFolders', title: 'Dumps', about: 'Dumps of your own games, to check each cheat against the code' },
    { key: 'targets', title: 'Places the cheats run', about: 'A device\'s cheats folder, an SD card, a folder on this PC' },
  ];

  const paths = (c: Config, k: List): string[] => (k === 'targets' ? c.targets.map((t) => t.path) : c[k]);

  async function add(k: List) {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({ directory: true, multiple: false, title: LISTS.find((l) => l.key === k)!.title });
    if (typeof picked !== 'string') return;
    const c = $state.snapshot(library.config) as Config;
    if (paths(c, k).includes(picked)) return;
    if (k === 'targets') c.targets.push({ name: baseName(picked) || picked, path: picked });
    else c[k].push(picked);
    await library.setConfig(c);
  }

  async function remove(k: List, at: number) {
    const c = $state.snapshot(library.config) as Config;
    if (k === 'targets') c.targets.splice(at, 1);
    else c[k].splice(at, 1);
    await library.setConfig(c);
  }
</script>

<div class="folders" transition:slide={{ duration: ms(MID), easing: ease }}>
  {#each LISTS as l (l.key)}
    <section>
      <span class="h3">{l.title}</span>
      <span class="meta">{l.about}</span>
      {#each paths(library.config, l.key) as p, i (p)}
        <div class="path"><span class="mono">{p}</span><button type="button" class="x" aria-label="Remove {p}" onclick={() => remove(l.key, i)}>Remove</button></div>
      {/each}
      <Button onclick={() => add(l.key)}>Add a folder</Button>
    </section>
  {/each}
</div>

<style>
  .folders { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 24px; padding: 16px 24px; border-bottom: 1px solid var(--rule); background: var(--wash); }
  section { display: flex; flex-direction: column; gap: 6px; align-items: flex-start; }
  .path { display: flex; gap: 8px; align-items: center; width: 100%; font-size: 13px; }
  .path .mono { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .x { border: 0; background: none; color: var(--ink3); cursor: pointer; font-size: 13px; padding: 2px 4px; }
  .x:hover { color: var(--bad); }
</style>
