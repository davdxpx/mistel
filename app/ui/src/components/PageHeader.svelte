<script lang="ts">
  import type { Snippet } from 'svelte';

  /** The head of a screen: its title, one line about it, and its actions on the right. */
  let { title, sub, children }: { title: string; sub?: string; children?: Snippet } = $props();
</script>

<div class="phead">
  <h1>{title}</h1>
  {#if sub}<span class="sub">{sub}</span>{/if}
  {#if children}<div class="acts push">{@render children()}</div>{/if}
</div>

<style>
  .acts { display: flex; align-items: center; gap: 8px; }
</style>
