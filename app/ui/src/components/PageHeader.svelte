<script lang="ts">
  import type { Snippet } from 'svelte';

  /** The head of a screen: its title, one line about it (in mono where it names files and builds), and its actions. */
  let { title, sub, mono = false, children }: { title: string; sub?: string; mono?: boolean; children?: Snippet } = $props();
</script>

<div class="phead">
  <h1 class:keep={mono}>{title}</h1>
  {#if sub}<span class="sub" class:mono class:small={mono}>{sub}</span>{/if}
  {#if children}<div class="acts push" class:keep={mono}>{@render children()}</div>{/if}
</div>

<style>
  .acts { display: flex; align-items: center; gap: 8px; }
  .small { font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  /* a long mono line gives way, the title and the actions keep their width */
  .keep { flex-shrink: 0; white-space: nowrap; }
</style>
