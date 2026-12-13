<script lang="ts">
  import { onMount } from 'svelte';
  import { signable, shortId } from '$lib/settings/model';
  import { openSettings, settingsStore } from '$lib/settings/store.svelte';
  import { status } from '$lib/status.svelte';
  import { studio } from '$lib/studio/store.svelte';
  import { workspace } from '$lib/workspace.svelte';

  /** The ink bar at the foot: device, engine, dumps and signing key menu on the left, version on the right. */
  let keyMenuOpen = $state(false);
  let menuWrap: HTMLDivElement | undefined = $state();

  const availableKeys = $derived(settingsStore.keys.filter(signable));
  const engineLabel = $derived(
    studio.recompEngines.find((e) => e.id === status.activeEngine)?.name ?? status.activeEngine ?? 'peanuts',
  );

  function selectKey(keyId: string | null) {
    settingsStore.chooseSigningKey(keyId);
    studio.exportKeyId = keyId ?? '';
    studio.signConfirmed = false;
    keyMenuOpen = false;
  }

  function openKeySettings() {
    keyMenuOpen = false;
    openSettings('keys');
    workspace.go('settings');
  }

  function openEngineSettings() {
    keyMenuOpen = false;
    openSettings('engines');
    workspace.go('settings');
  }

  function openDeviceSettings() {
    keyMenuOpen = false;
    openSettings('devices');
    workspace.go('settings');
  }

  onMount(() => {
    const onPointer = (e: MouseEvent) => {
      if (keyMenuOpen && menuWrap && !menuWrap.contains(e.target as Node)) {
        keyMenuOpen = false;
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (keyMenuOpen && e.key === 'Escape') keyMenuOpen = false;
    };
    window.addEventListener('mousedown', onPointer);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('mousedown', onPointer);
      window.removeEventListener('keydown', onKey);
    };
  });
</script>

<footer class="sbar">
  <button type="button" class="cell btn" onclick={openDeviceSettings} title="Open device settings">
    <i class="dot" class:off={!status.device}></i>{status.device ? `${status.device} connected` : 'No device connected'}
  </button>

  <button type="button" class="cell btn" onclick={openEngineSettings} title="Configure target engines and prod.keys">
    Engine: {engineLabel}
  </button>

  <span class="cell">Dumps: {status.dumps ?? 'none set'}</span>

  <div class="keywrap" bind:this={menuWrap}>
    <button
      type="button"
      class="cell btn"
      class:open={keyMenuOpen}
      aria-haspopup="menu"
      aria-expanded={keyMenuOpen}
      onclick={() => (keyMenuOpen = !keyMenuOpen)}
    >
      Signing key: {status.signingKey ?? 'unsigned'}
      <span class="caret" aria-hidden="true">^</span>
    </button>

    {#if keyMenuOpen}
      <div class="menu" role="menu" aria-label="Choose signing key">
        {#each availableKeys as k (k.key_id)}
          <button
            type="button"
            class="item"
            class:sel={status.signingKeyId === k.key_id}
            role="menuitemradio"
            aria-checked={status.signingKeyId === k.key_id}
            onclick={() => selectKey(k.key_id)}
          >
            <span class="kname">{k.name}</span>
            <span class="kid mono">{shortId(k.key_id)}</span>
          </button>
        {/each}
        <button
          type="button"
          class="item"
          class:sel={!status.signingKeyId}
          role="menuitemradio"
          aria-checked={!status.signingKeyId}
          onclick={() => selectKey(null)}
        >
          <span class="kname">Unsigned (local test)</span>
          <span class="kid">no key</span>
        </button>
        <div class="sep"></div>
        <button type="button" class="item" role="menuitem" onclick={openKeySettings}>
          <span class="kname">Manage keys in Settings...</span>
        </button>
      </div>
    {/if}
  </div>

  <span class="cell r">{status.core ? `Rust core ${status.core}` : 'Rust core'}</span>
  <span class="cell">{status.core ? `Mistel ${status.core}` : 'Mistel'}</span>
</footer>

<style>
  .sbar { grid-column: 1 / 3; display: flex; align-items: stretch; background: var(--ink); color: var(--bar-text); font-size: 13px; position: relative; }
  .cell { display: flex; align-items: center; gap: 7px; padding: 0 12px; border-right: 1px solid var(--bar-rule); white-space: nowrap; }
  .btn { background: transparent; border-top: 0; border-bottom: 0; border-left: 0; color: inherit; font: inherit; cursor: pointer; }
  .btn:hover, .btn.open { background: var(--ink-hover); }
  .caret { font-size: 10px; opacity: 0.7; }
  .keywrap { position: relative; display: flex; align-items: stretch; }
  .menu {
    position: absolute;
    left: 0;
    bottom: calc(100% + 4px);
    min-width: 240px;
    background: var(--paper);
    color: var(--ink);
    border: 1px solid var(--rule2);
    border-radius: var(--radius);
    padding: 4px;
    z-index: 40;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 6px 8px;
    border: 0;
    border-radius: 3px;
    background: transparent;
    color: var(--ink);
    font: 13px var(--sans);
    text-align: left;
    cursor: pointer;
  }
  .item:hover { background: var(--wash); }
  .item.sel { background: var(--sel); font-weight: 600; }
  .kname { flex: 1; }
  .kid { font-size: 11px; color: var(--ink3); }
  .sep { height: 1px; background: var(--rule); margin: 3px 0; }
  .r { margin-left: auto; border-left: 1px solid var(--bar-rule); }
  .dot { transition: background-color var(--t-mid) var(--ease); }
  .dot.off { background: var(--ink3); }
</style>
