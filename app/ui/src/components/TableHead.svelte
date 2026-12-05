<script lang="ts">
  /** The grey head above a list of rows, with the same grid as the rows. */
  let { columns, labels }: { columns: string; labels: string[] } = $props();
</script>

<div class="thead" role="row" style="grid-template-columns:{columns}">
  {#each labels as l, i (i)}<span role="columnheader">{l}</span>{/each}
</div>
