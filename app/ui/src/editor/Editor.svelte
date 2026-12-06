<script lang="ts">
  import { fade } from 'svelte/transition';
  import Segment from '../components/Segment.svelte';
  import { FAST, ms } from '$lib/motion';
  import type { Tab } from '$lib/tabs/types';
  import CheatForm from './CheatForm.svelte';
  import CheatTree from './CheatTree.svelte';
  import CheckPanel from './CheckPanel.svelte';
  import { docFor } from './docs.svelte';
  import Source from './Source.svelte';

  /** One cheat file: the cheat tree, the cheat in front as Form or Source, and the live check. */
  let { tab }: { tab: Tab<'mncf'> } = $props();
  const doc = $derived(docFor(tab));
  const cheat = $derived(doc.model?.cheats[doc.sel]);
</script>

{#if doc.status === 'loading'}
  <div class="msg meta">Opening {tab.data.path}</div>
{:else if doc.status === 'failed'}
  <div class="msg"><span class="h3">This file does not open</span><span class="note selectable">{doc.failure}</span></div>
{:else}
  <div class="ed">
    <CheatTree {doc} />
    <section class="mid">
      <div class="head">
        <div class="names">
          <span class="h2 title">{cheat?.name ?? doc.model?.name ?? tab.title}</span>
          {#if cheat}<span class="meta mono">id = "{cheat.id}"</span>{/if}
        </div>
        <div class="push">
          <Segment label="View" options={[{ value: 'form', label: 'Form' }, { value: 'source', label: 'Source', count: 'TOML' }]} bind:value={doc.view} />
        </div>
      </div>
      {#key doc.view}
        <div class="body" in:fade={{ duration: ms(FAST) }}>
          {#if doc.view === 'source'}
            <Source {doc} />
          {:else if cheat}
            <CheatForm {doc} {cheat} />
          {:else if doc.model}
            <div class="msg"><span class="note">This file has no cheats yet. Add one with Ctrl N.</span></div>
          {:else}
            <div class="msg"><span class="note">The source does not read yet, so there is no form. Fix it in Source.</span></div>
          {/if}
        </div>
      {/key}
    </section>
    <CheckPanel {doc} />
  </div>
{/if}

<style>
  .ed { flex: 1; min-height: 0; display: grid; grid-template-columns: 248px minmax(0, 1fr) 388px; }
  .mid { overflow: auto; display: flex; flex-direction: column; min-height: 0; }
  .head { display: flex; align-items: center; gap: 12px; padding: 16px 24px; border-bottom: 1px solid var(--rule); }
  .names { display: flex; flex-direction: column; }
  .title { font-size: 22px; }
  .body { display: flex; flex-direction: column; flex: 1; min-height: 0; }
  .msg { padding: 24px; display: flex; flex-direction: column; gap: 8px; }
</style>
