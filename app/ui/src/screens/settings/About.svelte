<script lang="ts">
  import Head from './Head.svelte';
  import { settingsStore as s } from '$lib/settings/store.svelte';
  import { status } from '$lib/status.svelte';

  /** What this Mistel is, under which licence, and where it keeps its files. */
</script>

<Head title="About" />
<dl class="kv box">
  <dt>Mistel</dt><dd class="mono">{status.core ?? 'unknown'}</dd>
  <dt>Cheat format</dt><dd class="mono">{status.format}</dd>
  <dt>Licence</dt><dd>GPL-3.0; the format and its libraries (format/) are MIT, so that any emulator can read .mncf files</dd>
  <dt>Source</dt><dd class="mono selectable">https://github.com/davdxpx/mistel</dd>
  {#if s.folders}
    <dt>Settings</dt><dd class="mono selectable">{s.folders.config}</dd>
    <dt>Data</dt><dd class="mono selectable">{s.folders.data}</dd>
  {/if}
</dl>
<p class="note">Fonts: Familjen Grotesk and IBM Plex Mono, under the SIL Open Font License.</p>

<style>
  .box { border: 1px solid var(--rule); border-radius: var(--radius); padding: 14px; max-width: 860px; grid-template-columns: 140px 1fr; }
  .box dd { text-align: left; overflow-wrap: anywhere; }
</style>
