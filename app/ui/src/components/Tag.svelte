<script lang="ts">
  import type { Snippet } from 'svelte';

  let { mono = false, children }: { mono?: boolean; children: Snippet } = $props();
</script>

<span class="tag" class:mono>{@render children()}</span>
