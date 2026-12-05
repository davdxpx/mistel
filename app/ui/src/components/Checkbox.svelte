<script lang="ts">
  import type { Snippet } from 'svelte';

  /** A check box with its words. The tick draws itself in. */
  let { checked = $bindable(false), disabled = false, children }: { checked?: boolean; disabled?: boolean; children?: Snippet } = $props();
</script>

<label class="chk" class:disabled>
  <input type="checkbox" bind:checked {disabled} />
  <span class="box" aria-hidden="true">
    <svg width="12" height="12" viewBox="0 0 16 16"><path d="M3.5 8.5l3 3 6-7" /></svg>
  </span>
  {@render children?.()}
</label>

<style>
  .chk { display: inline-flex; align-items: center; gap: 8px; cursor: pointer; }
  .chk.disabled { opacity: 0.5; cursor: default; }
  input { position: absolute; opacity: 0; width: 0; height: 0; margin: 0; }
  .box { width: 16px; height: 16px; border: 1px solid var(--ink3); border-radius: 4px; display: grid; place-items: center; background: var(--paper); transition: background-color var(--t-fast) var(--ease), border-color var(--t-fast) var(--ease); }
  path { fill: none; stroke: #ffffff; stroke-width: 2; stroke-linecap: round; stroke-linejoin: round; stroke-dasharray: 14; stroke-dashoffset: 14; transition: stroke-dashoffset var(--t-mid) var(--ease); }
  input:checked + .box { background: var(--ink); border-color: var(--ink); }
  input:checked + .box path { stroke-dashoffset: 0; }
  input:focus-visible + .box { outline: 2px solid var(--ink); outline-offset: 1px; }
  .chk:hover input:not(:checked):not(:disabled) + .box { border-color: var(--ink); }
</style>
