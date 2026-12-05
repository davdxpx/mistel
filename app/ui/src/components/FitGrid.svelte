<script lang="ts">
  import FitCell, { type Fit } from './FitCell.svelte';

  /** A file as rows of squares: one square per cheat, wrapped at the given number of columns. */
  let { cells, columns = 30, size = 8, label }: { cells: Fit[]; columns?: number; size?: number; label?: string } = $props();
</script>

<div class="cells" role="img" aria-label={label} style="grid-template-columns:repeat({columns},{size}px)">
  {#each cells as fit, i (i)}<FitCell {fit} {size} />{/each}
</div>

<style>
  .cells { display: grid; gap: 2px; }
</style>
