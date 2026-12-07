<script lang="ts">
  import Field from '../../components/Field.svelte';
  import Head from './Head.svelte';
  import { settingsStore as s } from '$lib/settings/store.svelte';

  /** The player's name as an author, and where Mistel keeps what it knows. */
  let name = $state(s.settings.author);
  $effect(() => {
    name = s.settings.author;
  });

  function save() {
    if (name.trim() !== s.settings.author) void s.patch({ author: name.trim() });
  }
</script>

<Head title="General" />
<div class="one">
  <Field label="Your name, as authors are named" placeholder="The name players read in your packs" bind:value={name} onblur={save} onkeydown={(e: KeyboardEvent) => e.key === 'Enter' && save()} />
  <span class="note">A new pack names you as its author. Cheat files name their authors themselves, in the editor.</span>
</div>
{#if s.folders}
  <div class="one">
    <span class="h3">Where Mistel keeps what it knows</span>
    <dl class="kv">
      <dt>Settings, your keys' public facts, the authors you trust</dt><dd class="mono selectable">{s.folders.config}</dd>
      <dt>Versions you released, the device journal</dt><dd class="mono selectable">{s.folders.data}</dd>
    </dl>
    <span class="note">Secret keys are not in these folders: they are in the keychain (Settings, Signing keys).</span>
  </div>
{/if}

<style>
  .one { display: flex; flex-direction: column; gap: 8px; max-width: 760px; }
  .kv dd { font-size: 13px; overflow-wrap: anywhere; }
</style>
