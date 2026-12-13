<script lang="ts">
  import { fade } from 'svelte/transition';
  import CommandPalette from './components/CommandPalette.svelte';
  import Toasts from './components/Toasts.svelte';
  import Frame from './screens/Frame.svelte';
  import Convert from './screens/Convert.svelte';
  import Library from './screens/Library.svelte';
  import Packs from './screens/Packs.svelte';
  import Port from './screens/Port.svelte';
  import Release from './screens/Release.svelte';
  import Settings from './screens/Settings.svelte';
  import Studio from './screens/Studio.svelte';
  import Sidebar from './shell/Sidebar.svelte';
  import StatusBar from './shell/StatusBar.svelte';
  import TabStrip from './shell/TabStrip.svelte';
  import TitleBar from './shell/TitleBar.svelte';
  import Test from './screens/Test.svelte';
  import { commands, palette } from '$lib/commands.svelte';
  import { FAST, ms } from '$lib/motion';
  import { tabType } from '$lib/tabs/registry';
  import { workspace } from '$lib/workspace.svelte';

  const tab = $derived(workspace.activeTab);
  const view = $derived(tab ? tabType(tab.kind)?.view : undefined);
  const viewKey = $derived(tab ? tab.id : workspace.screen);

  function keydown(e: KeyboardEvent) {
    // While the palette is open it owns the keys, except Ctrl K which closes it.
    if (palette.open && !(e.ctrlKey && e.key.toLowerCase() === 'k')) return;
    commands.handle(e);
  }
</script>

<svelte:window onkeydown={keydown} />

<div class="win">
  <Sidebar />
  <TitleBar />
  <main class="main">
    {#if workspace.tabs.length}<TabStrip />{/if}
    {#key viewKey}
      <div class="view" in:fade={{ duration: ms(FAST) }}>
        {#if tab && view}
          {@const View = view}
          <View {tab} />
        {:else if workspace.screen === 'test'}
          <Test />
        {:else if workspace.screen === 'library'}
          <Library />
        {:else if workspace.screen === 'packs'}
          <Packs />
        {:else if workspace.screen === 'convert'}
          <Convert />
        {:else if workspace.screen === 'port'}
          <Port />
        {:else if workspace.screen === 'release'}
          <Release />
        {:else if workspace.screen === 'settings'}
          <Settings />
        {:else if workspace.screen === 'studio'}
          <Studio />
        {:else if workspace.screen === 'gallery' && import.meta.env.DEV}
          {#await import('./screens/Gallery.svelte') then m}<m.default />{/await}
        {:else}
          <Frame id={workspace.screen} />
        {/if}
      </div>
    {/key}
  </main>
  <StatusBar />
</div>
<CommandPalette />
<Toasts />

<style>
  .win { width: 100vw; height: 100vh; display: grid; grid-template-columns: 216px minmax(0, 1fr); grid-template-rows: 38px minmax(0, 1fr) 26px; overflow: hidden; }
  .main { grid-column: 2; min-height: 0; display: flex; flex-direction: column; overflow: hidden; }
  .view { flex: 1; min-height: 0; display: flex; flex-direction: column; overflow: auto; }
</style>
