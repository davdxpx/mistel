<script lang="ts">
  import { status } from '$lib/status.svelte';

  /** The ink bar at the foot: device, dumps and signing key on the left, core and format on the right. */
</script>

<footer class="sbar">
  <span><i class="dot" class:off={!status.device}></i>{status.device ? `${status.device} connected` : 'No device connected'}</span>
  <span>Dumps: {status.dumps ?? 'none set'}</span>
  <span>Signing key: {status.signingKey ?? 'none'}</span>
  <span class="r">{status.core ? `Rust core ${status.core}` : 'Rust core'}</span>
  <span>{status.format}</span>
</footer>

<style>
  .sbar { grid-column: 1 / 3; display: flex; align-items: stretch; background: var(--ink); color: var(--bar-text); font-size: 13px; }
  span { display: flex; align-items: center; gap: 7px; padding: 0 12px; border-right: 1px solid var(--bar-rule); white-space: nowrap; }
  .r { margin-left: auto; border-left: 1px solid var(--bar-rule); }
  .dot { transition: background-color var(--t-mid) var(--ease); }
  .dot.off { background: var(--ink3); }
</style>
