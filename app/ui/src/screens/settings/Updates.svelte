<script lang="ts">
  import Button from '../../components/Button.svelte';
  import Head from './Head.svelte';
  import { status } from '$lib/status.svelte';
  import { lastUpdate } from '$lib/updateState.svelte';
  import { checkForUpdates, install } from '$lib/updates';

  /** The version that runs and what the last look for a newer one found. */
  const f = $derived(lastUpdate.found);
  let installing = $state(false);

  async function installOnce(v: string) {
    if (installing) return;
    installing = true;
    try {
      await install(v);
    } finally {
      installing = false;
    }
  }

  const when = $derived(lastUpdate.at ? new Date(lastUpdate.at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }) : null);
</script>

<Head title="Updates" note="Mistel looks for a newer version once at every start, quietly, and says so only when there is one. Each update is signed offline by the maintainer, and Mistel installs only what that signature proves." />
<div class="box">
  <dl class="kv">
    <dt>This version</dt><dd class="mono">{status.core ?? 'unknown'}</dd>
    <dt>Last look</dt>
    <dd>
      {#if lastUpdate.looking}Looking now
      {:else if lastUpdate.error}<span class="st bad">Could not look: {lastUpdate.error}</span>
      {:else if !f}Not yet in this window
      {:else if f.state === 'off'}<span class="st warn">Updates are off in this build</span>
      {:else if f.state === 'current'}<span class="st ok"><i class="sq ok"></i>Up to date</span>{when ? `, at ${when}` : ''}
      {:else}<span class="st ok"><i class="sq ok"></i>Mistel {f.version} is out</span>{/if}
    </dd>
  </dl>
  {#if f?.state === 'available' && f.notes}<p class="note notes selectable">{f.notes}</p>{/if}
  <div class="bf">
    <Button onclick={() => void checkForUpdates(false)} disabled={lastUpdate.looking}>Look now</Button>
    {#if f?.state === 'available'}{@const v = f.version}<Button variant="pri" disabled={installing} onclick={() => void installOnce(v)}>{installing ? `Installing ${v}` : `Install ${v} and start again`}</Button>{/if}
  </div>
</div>

<style>
  .box { border: 1px solid var(--rule); border-radius: var(--radius); padding: 14px; display: flex; flex-direction: column; gap: 12px; max-width: 760px; }
  .kv dd { text-align: left; }
  .kv { grid-template-columns: 140px 1fr; }
  .notes { margin: 0; white-space: pre-wrap; }
  .bf { display: flex; gap: 8px; }
</style>
