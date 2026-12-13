<script lang="ts">
  import { onMount } from 'svelte';
  import { fade } from 'svelte/transition';
  import Field from '../components/Field.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import About from './settings/About.svelte';
  import Devices from './settings/Devices.svelte';
  import Engines from './settings/Engines.svelte';
  import Folders from './settings/Folders.svelte';
  import General from './settings/General.svelte';
  import Keys from './settings/Keys.svelte';
  import LookSection from './settings/Look.svelte';
  import Runtimes from './settings/Runtimes.svelte';
  import Updates from './settings/Updates.svelte';
  import { device } from '$lib/device/store.svelte';
  import { library } from '$lib/library/store.svelte';
  import { look } from '$lib/look.svelte';
  import { FAST, ms } from '$lib/motion';
  import { SECTIONS, findSections, navHint } from '$lib/settings/model';
  import { settingsStore as s } from '$lib/settings/store.svelte';
  import { status } from '$lib/status.svelte';

  /** Everything the player sets: folders, devices, signing keys and the authors they trust, updates, the look. */

  let query = $state('');
  const found = $derived(findSections(query));
  const shown = $derived(SECTIONS.filter((x) => found.includes(x.id)));
  const devices = $derived(device.discovery ? device.discovery.devices.length : null);

  $effect(() => {
    // a search that finds one section opens it
    if (found.length === 1 && s.section !== found[0]) s.section = found[0];
  });

  // the title bar says the section, as the board has it
  $effect(() => {
    const label = SECTIONS.find((x) => x.id === s.section)?.label ?? '';
    status.detail = { screen: 'settings', text: `Settings, ${label.toLowerCase()}` };
    return () => (status.detail = null);
  });

  onMount(() => {
    void s.load();
    library.start();
  });
</script>

<PageHeader title="Settings">
  <Field class="find" placeholder="Find a setting" aria-label="Find a setting" bind:value={query} />
</PageHeader>
<div class="body">
  <nav aria-label="Settings">
    {#each shown as x (x.id)}
      <button type="button" class:on={s.section === x.id} aria-current={s.section === x.id ? 'page' : undefined} onclick={() => (s.section = x.id)}>
        <span class="label">{x.label}</span>
        <span class="meta">{navHint(x.id, { settings: s.settings, keys: s.keys, devices, theme: look.current.theme, version: status.core, activeEngine: status.activeEngine })}</span>
      </button>
    {:else}
      <p class="note none">No setting has these words.</p>
    {/each}
  </nav>
  <section class="content">
    {#if s.error}<p class="st bad err">{s.error}</p>{/if}
    {#key s.section}
      <div class="sec" in:fade={{ duration: ms(FAST) }}>
        {#if s.section === 'general'}<General />
        {:else if s.section === 'folders'}<Folders />
        {:else if s.section === 'engines'}<Engines />
        {:else if s.section === 'devices'}<Devices />
        {:else if s.section === 'keys'}<Keys />
        {:else if s.section === 'runtimes'}<Runtimes />
        {:else if s.section === 'updates'}<Updates />
        {:else if s.section === 'look'}<LookSection />
        {:else}<About />{/if}
      </div>
    {/key}
  </section>
</div>

<style>
  .body { flex: 1; min-height: 0; display: grid; grid-template-columns: 240px minmax(0, 1fr); }
  nav { border-right: 1px solid var(--rule); padding: 10px 0; overflow: auto; }
  nav button { display: flex; align-items: center; gap: 8px; width: 100%; height: 36px; padding: 0 20px; border: 0; text-align: left; cursor: pointer; font-size: 14px; background: transparent; transition: background-color var(--t-fast) var(--ease); }
  nav button:hover { background: var(--wash); }
  nav button.on { background: var(--sel); font-weight: 600; }
  .label { flex: 1; }
  .none { padding: 8px 20px; margin: 0; }
  .content { overflow: auto; padding: 20px 28px; min-height: 0; }
  .sec { display: flex; flex-direction: column; gap: 22px; }
  .err { margin: 0 0 12px; }
  :global(.phead .find) { width: 280px; }
</style>
