<script lang="ts">
  import { flip } from 'svelte/animate';
  import Button from '../components/Button.svelte';
  import Field from '../components/Field.svelte';
  import FitCell, { type Fit } from '../components/FitCell.svelte';
  import { MID, ease, ms } from '$lib/motion';
  import type { CheatView } from './api';
  import type { Doc } from './doc.svelte';

  /** The file's cheats by group, each with its square (fits, stays off somewhere, broken) and how it runs. */
  let { doc }: { doc: Doc } = $props();
  let find = $state('');

  const cheats = $derived(doc.model?.cheats ?? []);
  const groups = $derived.by(() => {
    const q = find.trim().toLowerCase();
    const out: { group: string; items: CheatView[] }[] = [];
    for (const c of cheats) {
      if (q && !c.name.toLowerCase().includes(q) && !c.id.toLowerCase().includes(q)) continue;
      const g = c.group ?? 'No group';
      let entry = out.find((e) => e.group === g);
      if (!entry) out.push((entry = { group: g, items: [] }));
      entry.items.push(c);
    }
    return out;
  });

  const fits = $derived.by(() => {
    const m = new Map<number, Fit>();
    for (const p of doc.check?.problems ?? []) {
      if (p.cheat === null) continue;
      if (p.severity === 'error') m.set(p.cheat, 'bad');
      else if (!m.has(p.cheat)) m.set(p.cheat, 'warn');
    }
    return m;
  });
  const words: Record<Fit, string> = { ok: 'Fits every version', warn: 'Stays off in some versions', bad: 'Breaks a rule of the format', off: '' };
</script>

<nav class="tree" aria-label="Cheats">
  <div class="find"><Field placeholder="{cheats.length} cheats" aria-label="Find a cheat" bind:value={find} /></div>
  {#each groups as g (g.group)}
    <div class="meta group">{g.group}</div>
    {#each g.items as c (c.index)}
      {@const fit = fits.get(c.index) ?? 'ok'}
      <button type="button" class="item" class:on={c.index === doc.sel} aria-current={c.index === doc.sel} onclick={() => doc.select(c.index)} animate:flip={{ duration: ms(MID), easing: ease }}>
        <FitCell {fit} size={9} label={words[fit]} />
        <span class="name">{c.name}</span>
        <span class="meta mono">{c.master ? 'master' : c.run}</span>
      </button>
    {/each}
  {/each}
  <div class="add">
    <Button keys="Ctrl N" style="width:100%" disabled={!doc.model || !!doc.error} onclick={() => { doc.view = 'form'; void doc.edit({ op: 'addCheat', group: cheats[doc.sel]?.group ?? null }); }}>Add cheat</Button>
  </div>
  {#if doc.model?.presets.length}
    <div class="presets">
      <div class="meta" style="font-weight:500;margin-bottom:6px">Presets</div>
      {#each doc.model.presets as p (p.value)}<span>{p.name}</span>{/each}
    </div>
  {/if}
</nav>

<style>
  .tree { border-right: 1px solid var(--rule); overflow: auto; padding: 12px 0; display: flex; flex-direction: column; min-height: 0; }
  .find { padding: 0 12px 8px; }
  .group { padding: 10px 16px 4px; font-weight: 500; }
  .item { display: flex; align-items: center; gap: 10px; width: 100%; min-height: 32px; padding: 0 16px; border: 0; text-align: left; cursor: pointer; font-size: 14px; background: transparent; transition: background-color var(--t-fast) var(--ease); }
  .item:hover { background: var(--wash); }
  .item.on { background: var(--sel); font-weight: 600; }
  .name { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .add { padding: 10px 12px; }
  .presets { margin-top: auto; padding: 12px 16px 0; border-top: 1px solid var(--rule); display: flex; flex-direction: column; gap: 4px; }
</style>
