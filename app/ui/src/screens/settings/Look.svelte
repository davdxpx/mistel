<script lang="ts">
  import Segment from '../../components/Segment.svelte';
  import Head from './Head.svelte';
  import { SIZES, look, type Density, type Motion, type Size, type Theme } from '$lib/look.svelte';

  /** How the window looks: applied at once and kept for the next start. */
  const sizes = SIZES.map((n) => ({ value: String(n), label: `${n}%` }));
</script>

<Head title="Look" note="Changes show at once and stay for the next start." />
<div class="rows">
  <div class="r">
    <span class="two"><span class="h3">Theme</span><span class="note">More contrast makes quiet text and lines darker.</span></span>
    <Segment label="Theme" options={[{ value: 'light', label: 'Light' }, { value: 'contrast', label: 'Light, more contrast' }]}
      bind:value={() => look.current.theme, (v: Theme) => look.set({ theme: v })} />
  </div>
  <div class="r">
    <span class="two"><span class="h3">Density</span><span class="note">Compact rows show more cheats and files on one screen.</span></span>
    <Segment label="Density" options={[{ value: 'comfortable', label: 'Comfortable' }, { value: 'compact', label: 'Compact' }]}
      bind:value={() => look.current.density, (v: Density) => look.set({ density: v })} />
  </div>
  <div class="r">
    <span class="two"><span class="h3">Motion</span><span class="note">Less motion turns off the moves and fades, as the system setting does.</span></span>
    <Segment label="Motion" options={[{ value: 'system', label: 'As the system says' }, { value: 'reduced', label: 'Less motion' }]}
      bind:value={() => look.current.motion, (v: Motion) => look.set({ motion: v })} />
  </div>
  <div class="r">
    <span class="two"><span class="h3">Text size</span><span class="note">The whole window grows or shrinks with it.</span></span>
    <Segment label="Text size" options={sizes} bind:value={() => String(look.current.size), (v: string) => look.set({ size: Number(v) as Size })} />
  </div>
</div>

<style>
  .rows { border: 1px solid var(--rule); border-radius: var(--radius); max-width: 860px; }
  .r { display: flex; align-items: center; gap: 16px; padding: 14px; border-bottom: 1px solid var(--rule); }
  .r:last-child { border-bottom: 0; }
  .two { display: flex; flex-direction: column; gap: 2px; flex: 1; }
</style>
