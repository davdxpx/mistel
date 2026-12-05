<script lang="ts">
  import { fade, scale } from 'svelte/transition';
  import { tick } from 'svelte';
  import { commands, palette } from '$lib/commands.svelte';
  import { rank } from '$lib/fuzzy';
  import type { IconName } from '$lib/icons';
  import { FAST, MID, ease, ms } from '$lib/motion';
  import { screens } from '$lib/screens';
  import { tabType } from '$lib/tabs/registry';
  import { workspace } from '$lib/workspace.svelte';
  import Icon from './Icon.svelte';
  import Kbd from './Kbd.svelte';

  /** Ctrl K: one fuzzy search over the screens, the open tabs and the commands. */
  interface Item {
    id: string;
    group: 'Open tabs' | 'Screens' | 'Commands';
    label: string;
    icon: IconName;
    keys?: string;
    run: () => void;
  }

  let query = $state('');
  let at = $state(0);
  let input: HTMLInputElement | undefined = $state();
  let list: HTMLElement | undefined = $state();

  const items = $derived.by((): Item[] => [
    ...workspace.tabs.map((t) => ({
      id: `tab:${t.id}`, group: 'Open tabs' as const, label: t.title, icon: tabType(t.kind)?.icon ?? 'file',
      run: () => workspace.activate(t.id),
    })),
    ...screens.map((s) => ({ id: `go:${s.id}`, group: 'Screens' as const, label: s.label, icon: s.icon, run: () => workspace.go(s.id) })),
    ...commands.available().filter((c) => c.id !== 'palette').map((c) => ({
      id: `cmd:${c.id}`, group: 'Commands' as const, label: c.label, icon: 'cmd' as const, keys: c.keys, run: c.run,
    })),
  ]);
  // Each group stays together, groups in the order of their best match.
  const results = $derived.by(() => {
    const ranked = rank(query, items, (i) => i.label).slice(0, 50);
    const order = [...new Set(ranked.map((r) => r.item.group))];
    return ranked.sort((a, b) => order.indexOf(a.item.group) - order.indexOf(b.item.group));
  });

  $effect(() => {
    if (palette.open) {
      query = '';
      at = 0;
      tick().then(() => input?.focus());
    }
  });
  $effect(() => {
    void query;
    at = 0;
  });

  function choose(i: number) {
    const r = results[i];
    if (!r) return;
    palette.open = false;
    r.item.run();
  }

  async function key(e: KeyboardEvent) {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const n = results.length;
      if (!n) return;
      at = (at + (e.key === 'ArrowDown' ? 1 : -1) + n) % n;
      await tick();
      list?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
    } else if (e.key === 'Enter') {
      e.preventDefault();
      choose(at);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      palette.open = false;
    }
  }

  function parts(label: string, hits: number[]) {
    const set = new Set(hits);
    return [...label].map((ch, i) => ({ ch, hit: set.has(i) }));
  }
</script>

{#if palette.open}
  <div class="scrim" transition:fade={{ duration: ms(FAST) }} onpointerdown={() => (palette.open = false)} aria-hidden="true"></div>
  <div class="pal" role="dialog" aria-modal="true" aria-label="Command palette" transition:scale={{ start: 0.97, opacity: 0, duration: ms(MID), easing: ease }}>
    <div class="q">
      <Icon name="find" />
      <input
        bind:this={input}
        bind:value={query}
        onkeydown={key}
        placeholder="Search games, cheats or run a command"
        role="combobox"
        aria-expanded="true"
        aria-controls="pal-list"
        aria-activedescendant={results[at] ? `pal-${at}` : undefined}
        spellcheck="false"
        autocomplete="off"
      />
      <Kbd keys="Esc" />
    </div>
    <div class="list" id="pal-list" role="listbox" bind:this={list}>
      {#each results as r, i (r.item.id)}
        {#if i === 0 || results[i - 1].item.group !== r.item.group}<div class="grp">{r.item.group}</div>{/if}
        <div
          id="pal-{i}"
          class="it"
          class:on={i === at}
          role="option"
          tabindex="-1"
          aria-selected={i === at}
          onpointermove={() => (at = i)}
          onclick={() => choose(i)}
          onkeydown={() => {}}
        >
          <Icon name={r.item.icon} />
          <span class="label">{#each parts(r.item.label, r.match.hits) as p, j (j)}{#if p.hit}<b>{p.ch}</b>{:else}{p.ch}{/if}{/each}</span>
          {#if r.item.keys}<Kbd keys={r.item.keys} />{/if}
        </div>
      {:else}
        <div class="none meta">Nothing found for "{query}"</div>
      {/each}
    </div>
  </div>
{/if}

<style>
  .scrim { position: fixed; inset: 0; background: rgba(23, 26, 18, 0.18); z-index: 40; }
  .pal { position: fixed; top: 64px; left: 50%; width: 600px; max-width: calc(100vw - 48px); margin-left: -300px; z-index: 41; background: var(--paper); border: 1px solid var(--rule2); border-radius: var(--radius); display: flex; flex-direction: column; max-height: min(520px, calc(100vh - 120px)); overflow: hidden; transform-origin: 50% 0; }
  .q { display: flex; align-items: center; gap: 10px; padding: 0 12px; height: 46px; border-bottom: 1px solid var(--rule); color: var(--ink3); }
  .q input { flex: 1; border: 0; outline: 0; background: none; font-size: 15px; color: var(--ink); }
  .q input::placeholder { color: var(--ink3); }
  .list { overflow: auto; padding: 4px 0 6px; }
  .grp { padding: 10px 14px 4px; font-size: 13px; color: var(--ink3); font-weight: 500; }
  .it { display: flex; align-items: center; gap: 10px; height: 36px; padding: 0 14px; cursor: pointer; color: var(--ink2); transition: background-color var(--t-fast) var(--ease); }
  .it.on { background: var(--sel); color: var(--ink); }
  .label { flex: 1; color: var(--ink); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .label b { font-weight: 700; text-decoration: underline; text-decoration-color: var(--leafdk); text-decoration-thickness: 2px; text-underline-offset: 3px; }
  .none { padding: 14px; }
</style>
