<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { Fit } from './FitCell.svelte';

  /** A state in words with its square: "Fits, expect matches". */
  let { fit, children }: { fit: Fit; children: Snippet } = $props();
  const cls = $derived(fit === 'off' ? 'mute' : fit);
</script>

<span class="st {cls}"><i class="sq {fit}"></i>{@render children()}</span>
