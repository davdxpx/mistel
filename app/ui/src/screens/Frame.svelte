<script lang="ts">
  import PageHeader from '../components/PageHeader.svelte';
  import Button from '../components/Button.svelte';
  import Field from '../components/Field.svelte';
  import { openFiles } from '../editor/tab';
  import type { ScreenId } from '$lib/screens';

  /** The empty frame of a screen with its page header, until its area brings the real screen. */
  const HEADS: Record<ScreenId, { title: string; sub?: string }> = {
    library: { title: 'Library', sub: 'Your games and the cheats for each game version' },
    packs: { title: 'Packs', sub: 'Several cheat files in one .mncp, signed once' },
    editor: { title: 'Editor', sub: 'Open a cheat file to change it' },
    convert: { title: 'Import and convert', sub: 'Every cheat comes in, with what it became and why' },
    port: { title: 'Port', sub: 'Move cheats to a new game version' },
    release: { title: 'Release and sign', sub: 'Sign a new version of a cheat file' },
    test: { title: 'Test on a device', sub: 'Push cheats to a test build and watch them run' },
    studio: { title: 'Studio', sub: 'Verify artifacts, export universal projects, merge content recipes, and plan screen layouts' },
    muninn: { title: 'Muninn', sub: 'Find a value in the running game, then make a cheat from it' },
    settings: { title: 'Settings' },
    gallery: { title: 'Components' },
  };

  let { id }: { id: ScreenId } = $props();
  const head = $derived(HEADS[id]);
</script>

<PageHeader title={head.title} sub={head.sub}>
  {#if id === 'editor'}<Button variant="pri" keys="Ctrl O" onclick={() => void openFiles()}>Open cheat files</Button>{/if}
  {#if id === 'settings'}<Field placeholder="Find a setting" aria-label="Find a setting" style="width:280px" />{/if}
</PageHeader>
