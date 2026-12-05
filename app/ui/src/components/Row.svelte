<script lang="ts">
  import type { Snippet } from 'svelte';

  /** A 44px list row. The selected one is tinted leaf. Columns follow the table head's grid. */
  interface Props {
    columns: string;
    selected?: boolean;
    onclick?: () => void;
    height?: number;
    children: Snippet;
  }

  let { columns, selected = false, onclick, height = 44, children }: Props = $props();
</script>

<button type="button" class="row" class:on={selected} aria-pressed={selected} {onclick} style="grid-template-columns:{columns};min-height:{height}px">
  {@render children()}
</button>
