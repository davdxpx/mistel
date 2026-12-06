<script lang="ts">
  import { fade } from 'svelte/transition';
  import Kbd from '../components/Kbd.svelte';
  import { FAST, ms } from '$lib/motion';
  import type { Tab } from '$lib/tabs/types';
  import { docFor } from './docs.svelte';

  /** At the end of the tab strip: when the file in front was saved, and the key that saves it. */
  let { tab }: { tab: Tab<'mncf'> } = $props();
  const doc = $derived(docFor(tab));
  let now = $state(Date.now());

  $effect(() => {
    const t = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(t);
  });

  function ago(at: number): string {
    const min = Math.floor(Math.max(0, now - at) / 60_000);
    if (min < 1) return 'just now';
    if (min < 60) return `${min} min ago`;
    const h = Math.floor(min / 60);
    if (h < 24) return `${h} h ago`;
    return new Date(at).toLocaleDateString();
  }

  const words = $derived(doc.status !== 'ready' ? '' : doc.dirty ? 'Not saved' : doc.savedAt ? `Saved ${ago(doc.savedAt)}` : '');
</script>

{#key words}<span class="meta" in:fade={{ duration: ms(FAST) }}>{words}</span>{/key}
<Kbd keys="Ctrl S" />
