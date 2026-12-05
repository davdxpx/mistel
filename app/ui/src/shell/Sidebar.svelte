<script lang="ts">
  import { Spring } from 'svelte/motion';
  import Icon from '../components/Icon.svelte';
  import Logo from '../components/Logo.svelte';
  import { SLIDE, ms } from '$lib/motion';
  import { screens, type Screen, type ScreenId } from '$lib/screens';
  import { status } from '$lib/status.svelte';
  import { workspace } from '$lib/workspace.svelte';

  /** The leaf sidebar: the brand, the places in their groups, Settings at the foot. A paper marker slides to the lit place. */
  const groups = $derived.by(() => {
    const out: { name: string; items: Screen[] }[] = [];
    for (const s of screens.filter((s) => s.group)) {
      const g = out.find((g) => g.name === s.group);
      if (g) g.items.push(s);
      else out.push({ name: s.group!, items: [s] });
    }
    return out;
  });
  const foot = $derived(screens.filter((s) => !s.group));

  const links: Partial<Record<ScreenId, HTMLElement>> = $state({});
  const y = new Spring(0, SLIDE);
  let shown = $state(false);

  $effect(() => {
    const el = links[workspace.place];
    if (!el) return;
    const top = el.offsetTop;
    y.set(top, { instant: !shown || ms(1) === 0 });
    shown = true;
  });

  // The marker stays on the lit place when the window changes height (Settings sits at the foot).
  $effect(() => {
    const ro = new ResizeObserver(() => {
      const el = links[workspace.place];
      if (el) y.set(el.offsetTop, { instant: true });
    });
    const side = links.library?.parentElement;
    if (side) ro.observe(side);
    return () => ro.disconnect();
  });
</script>

{#snippet link(s: Screen)}
  <a
    href="#{s.id}"
    class="nav"
    class:on={workspace.place === s.id}
    aria-current={workspace.place === s.id ? 'page' : undefined}
    bind:this={links[s.id]}
    onclick={(e) => { e.preventDefault(); workspace.go(s.id); }}
  >
    <Icon name={s.icon} />{s.label}
    {#if status.badges[s.id]}<span class="n">{status.badges[s.id]}</span>{/if}
  </a>
{/snippet}

<aside class="side">
  <div class="brand" data-tauri-drag-region><Logo />Mistel</div>
  <nav class="list" aria-label="Places">
    {#if shown}<i class="marker" style="transform:translateY({y.current}px)" aria-hidden="true"></i>{/if}
    {#each groups as g (g.name)}
      <div class="grp">{g.name}</div>
      {#each g.items as s (s.id)}{@render link(s)}{/each}
    {/each}
    <div class="gap"></div>
    {#each foot as s (s.id)}{@render link(s)}{/each}
  </nav>
</aside>

<style>
  .side { grid-row: 1 / 3; background: var(--leaf); display: flex; flex-direction: column; padding: 0 0 12px 10px; }
  .brand { height: 38px; display: flex; align-items: center; gap: 8px; padding: 0 6px; font-weight: 700; font-size: 17px; letter-spacing: -0.02em; }
  .brand :global(svg) { pointer-events: none; }
  .list { position: relative; flex: 1; display: flex; flex-direction: column; min-height: 0; }
  .gap { margin-top: auto; }
  .grp { margin: 16px 6px 4px; font-size: 13px; color: #3f4a12; }
  .marker { position: absolute; left: 0; right: 0; top: 0; height: 32px; background: var(--paper); border-radius: 5px 0 0 5px; }
  .nav { position: relative; display: flex; align-items: center; gap: 10px; height: 32px; padding: 0 8px; margin-right: 10px; border-radius: 5px; font-weight: 500; color: var(--ink); transition: background-color var(--t-fast) var(--ease); }
  .nav:not(.on):hover { background: var(--leafdk); }
  .nav.on { margin-right: 0; padding-right: 18px; }
  .nav:focus-visible { outline-offset: -2px; }
  .n { margin-left: auto; font-size: 13px; font-weight: 600; background: var(--ink); color: var(--leaf); border-radius: 9px; padding: 0 7px; line-height: 18px; }
</style>
