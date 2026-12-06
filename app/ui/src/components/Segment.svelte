<script lang="ts" generics="T extends string">
  import { Spring } from 'svelte/motion';
  import { SLIDE, ms } from '$lib/motion';
  import type { Fit } from './FitCell.svelte';

  /** A row of choices where one is on. The ink marker slides to the chosen one. */
  interface Option {
    value: T;
    label: string;
    /** A count beside the label, in leaf while on. */
    count?: number | string;
    /** A state square before the label, as the result kinds of the import show it. */
    fit?: Fit;
  }

  let { options, value = $bindable(), label }: { options: Option[]; value: T; label?: string } = $props();

  let buttons: HTMLButtonElement[] = $state([]);
  let root: HTMLElement | undefined = $state();
  const x = new Spring(0, SLIDE);
  const w = new Spring(0, SLIDE);
  let ready = false;

  $effect(() => {
    const at = options.findIndex((o) => o.value === value);
    const b = buttons[at];
    if (!b) return;
    // The first place is set at once, later moves slide.
    const instant = !ready || ms(1) === 0;
    x.set(b.offsetLeft, { instant });
    w.set(b.offsetWidth, { instant });
    ready = true;
  });

  // Widths change when the fonts arrive or a count changes: the marker follows at once.
  $effect(() => {
    if (!root) return;
    const ro = new ResizeObserver(() => {
      const b = buttons[options.findIndex((o) => o.value === value)];
      if (b) {
        x.set(b.offsetLeft, { instant: true });
        w.set(b.offsetWidth, { instant: true });
      }
    });
    for (const b of buttons) if (b) ro.observe(b);
    return () => ro.disconnect();
  });

  function key(e: KeyboardEvent, i: number) {
    const step = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    const n = (i + step + options.length) % options.length;
    value = options[n].value;
    buttons[n]?.focus();
  }
</script>

<div class="seg" role="tablist" bind:this={root} aria-label={label}>
  <i class="marker" style="transform:translateX({x.current}px);width:{w.current}px" aria-hidden="true"></i>
  {#each options as o, i (o.value)}
    <button
      bind:this={buttons[i]}
      role="tab"
      type="button"
      aria-selected={o.value === value}
      tabindex={o.value === value ? 0 : -1}
      class:on={o.value === value}
      onclick={() => (value = o.value)}
      onkeydown={(e) => key(e, i)}
    >{#if o.fit}<i class="sq {o.fit}"></i>{/if}{o.label}{#if o.count !== undefined}<b>{o.count}</b>{/if}</button>
  {/each}
</div>

<style>
  .seg { position: relative; display: inline-flex; border: 1px solid var(--rule2); border-radius: var(--radius); overflow: hidden; background: var(--paper); align-self: flex-start; }
  .marker { position: absolute; top: 0; bottom: 0; left: 0; background: var(--ink); }
  button { position: relative; height: 30px; padding: 0 12px; border: 0; border-right: 1px solid var(--rule2); background: none; font-weight: 500; font-size: 14px; cursor: pointer; display: flex; align-items: center; gap: 7px; white-space: nowrap; transition: color var(--t-fast) var(--ease), background-color var(--t-fast) var(--ease); }
  button:last-of-type { border-right: 0; }
  button:not(.on):hover { background: var(--wash); }
  button.on { color: #ffffff; }
  button:focus-visible { outline: 2px solid var(--ink); outline-offset: -3px; }
  button.on:focus-visible { outline-color: var(--leaf); }
  b { font-weight: 500; color: var(--ink3); transition: color var(--t-fast) var(--ease); }
  .on b { color: var(--leaf); }
</style>
