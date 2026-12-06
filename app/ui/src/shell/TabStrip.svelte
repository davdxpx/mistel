<script lang="ts">
  import { flip } from 'svelte/animate';
  import { slide } from 'svelte/transition';
  import Icon from '../components/Icon.svelte';
  import { MID, ease, ms } from '$lib/motion';
  import { tabType } from '$lib/tabs/registry';
  import { workspace } from '$lib/workspace.svelte';

  /**
   * The open things, one tab each: type icon, title, unsaved dot, close. Middle click closes,
   * dragging reorders (pointer events, so it works the same in WebView2 and WebKitGTK).
   */
  let strip: HTMLElement | undefined = $state();
  const els: Record<string, HTMLElement> = $state({});

  let drag: { id: string; startX: number; startLeft: number; moved: boolean } | null = $state(null);
  let dx = $state(0);

  function down(e: PointerEvent, id: string) {
    if (e.button === 1) e.preventDefault(); // no auto scroll on middle press
    if (e.button !== 0 || (e.target as HTMLElement).closest('.x')) return;
    const el = els[id];
    drag = { id, startX: e.clientX, startLeft: el.offsetLeft, moved: false };
    el.setPointerCapture(e.pointerId);
  }

  function move(e: PointerEvent) {
    if (!drag) return;
    const el = els[drag.id];
    if (!drag.moved && Math.abs(e.clientX - drag.startX) < 5) return;
    drag.moved = true;
    // Swap with a neighbour once the pointer passes its middle.
    const order = workspace.tabs.map((t) => t.id);
    const at = order.indexOf(drag.id);
    const x = e.clientX;
    const right = els[order[at + 1]];
    const left = els[order[at - 1]];
    if (right && x > right.getBoundingClientRect().left + right.offsetWidth / 2) workspace.move(drag.id, at + 1);
    else if (left && x < left.getBoundingClientRect().left + left.offsetWidth / 2) workspace.move(drag.id, at - 1);
    // Keep the dragged tab under the pointer, wherever the layout has put it now.
    queueMicrotask(() => {
      if (drag) dx = x - drag.startX - (el.offsetLeft - drag.startLeft);
    });
  }

  function up(id: string) {
    const was = drag;
    drag = null;
    dx = 0;
    if (was && !was.moved) workspace.activate(id);
  }

  function aux(e: MouseEvent, id: string) {
    if (e.button === 1) {
      e.preventDefault();
      workspace.close(id);
    }
  }

  function wheel(e: WheelEvent) {
    if (strip && e.deltaY && !e.deltaX) {
      strip.scrollLeft += e.deltaY;
      e.preventDefault();
    }
  }

  function key(e: KeyboardEvent, id: string) {
    const at = workspace.tabs.findIndex((t) => t.id === id);
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      workspace.activate(id);
    } else if (e.key === 'Delete') {
      workspace.close(id);
    } else if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
      const n = workspace.tabs[at + (e.key === 'ArrowRight' ? 1 : -1)];
      if (n) {
        if (e.shiftKey && e.ctrlKey) workspace.move(id, workspace.tabs.indexOf(n));
        else els[n.id]?.focus();
      }
      e.preventDefault();
    }
  }

  // The tab in front is always in view.
  $effect(() => {
    const id = workspace.active;
    if (id) queueMicrotask(() => els[id]?.scrollIntoView({ block: 'nearest', inline: 'nearest' }));
  });
</script>

<div class="strip" role="tablist" aria-label="Open tabs" bind:this={strip} onwheel={wheel}>
  {#each workspace.tabs as tab (tab.id)}
    {@const type = tabType(tab.kind)}
    {@const on = tab.id === workspace.active}
    <div
      class="tab"
      class:on
      class:dirty={tab.dirty}
      class:dragging={drag?.id === tab.id && drag.moved}
      role="tab"
      tabindex={on || (!workspace.active && workspace.tabs[0] === tab) ? 0 : -1}
      aria-selected={on}
      title={type ? `${type.label}: ${tab.key}` : tab.key}
      bind:this={els[tab.id]}
      style={drag?.id === tab.id && drag.moved ? `transform:translateX(${dx}px)` : undefined}
      animate:flip={{ duration: drag?.id === tab.id ? 0 : ms(MID), easing: ease }}
      transition:slide={{ axis: 'x', duration: ms(MID), easing: ease }}
      onpointerdown={(e) => down(e, tab.id)}
      onpointermove={move}
      onpointerup={() => up(tab.id)}
      onpointercancel={() => { drag = null; dx = 0; }}
      onauxclick={(e) => aux(e, tab.id)}
      onkeydown={(e) => key(e, tab.id)}
    >
      <span class="ic"><Icon name={type?.icon ?? 'file'} size={14} /></span>
      <span class="title">{tab.title}</span>
      <button type="button" class="x" tabindex="-1" aria-label="Close {tab.title}" onclick={() => workspace.close(tab.id)}>
        <i class="dot" title="Not saved"></i>
        <Icon name="close" size={14} />
      </button>
    </div>
  {/each}
  {#if workspace.activeTab}
    {@const front = workspace.activeTab}
    {@const Aside = tabType(front.kind)?.aside}
    {#if Aside}<div class="aside"><Aside tab={front} /></div>{/if}
  {/if}
</div>

<style>
  .strip { display: flex; align-items: stretch; height: 38px; flex-shrink: 0; border-bottom: 1px solid var(--rule); background: var(--wash); overflow-x: auto; overflow-y: hidden; scrollbar-width: none; }
  .strip::-webkit-scrollbar { display: none; }
  .tab { position: relative; display: flex; align-items: center; gap: 8px; padding: 0 8px 0 16px; max-width: 240px; flex-shrink: 0; border-right: 1px solid var(--rule); color: var(--ink2); cursor: pointer; white-space: nowrap; background: var(--wash); transition: background-color var(--t-fast) var(--ease), color var(--t-fast) var(--ease); }
  .tab:hover { color: var(--ink); }
  .tab.on { background: var(--paper); color: var(--ink); font-weight: 600; margin-bottom: -1px; }
  .tab.dragging { z-index: 2; cursor: grabbing; transition: none; }
  .tab:focus-visible { outline-offset: -2px; }
  .ic { display: flex; color: var(--ink3); }
  .on .ic { color: var(--ink); }
  .title { overflow: hidden; text-overflow: ellipsis; }
  .x { width: 20px; height: 20px; display: grid; place-items: center; border: 0; border-radius: 4px; background: none; padding: 0; color: var(--ink2); cursor: pointer; }
  .x > :global(*) { grid-area: 1 / 1; transition: opacity var(--t-fast) var(--ease); }
  .x:hover { background: var(--rule); color: var(--ink); }
  .x .dot { background: var(--ink); opacity: 0; }
  .x :global(svg) { opacity: 0; }
  .tab.on .x :global(svg), .tab:hover .x :global(svg) { opacity: 1; }
  .tab.dirty .x .dot { opacity: 1; }
  .tab.dirty .x :global(svg) { opacity: 0; }
  .tab.dirty .x:hover .dot { opacity: 0; }
  .tab.dirty .x:hover :global(svg) { opacity: 1; }
  .aside { position: sticky; right: 0; margin-left: auto; display: flex; align-items: center; gap: 8px; padding: 0 16px; background: var(--wash); white-space: nowrap; }
</style>
