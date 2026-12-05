<script lang="ts">
  import { ICONS, type IconName } from '$lib/icons';

  let { name, size = 16 }: { name: IconName; size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 16 16" aria-hidden="true">
  <path d={ICONS[name]} fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" stroke-linecap="round" />
</svg>

<style>
  svg { flex-shrink: 0; display: block; }
</style>
