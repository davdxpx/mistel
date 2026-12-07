<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from '../components/Icon.svelte';
  import Kbd from '../components/Kbd.svelte';
  import { palette } from '$lib/commands.svelte';
  import { screen } from '$lib/screens';
  import { inTauri, status } from '$lib/status.svelte';
  import { workspace } from '$lib/workspace.svelte';

  /** The own title bar: where you are, the Ctrl K search, and the window buttons. Empty parts drag the window. */
  const crumb = $derived(
    workspace.activeTab?.title ?? (status.detail?.screen === workspace.screen ? status.detail.text : screen(workspace.screen).label),
  );
  let maximized = $state(false);
  let win: import('@tauri-apps/api/window').Window | null = null;

  onMount(() => {
    if (!inTauri) return;
    let off: (() => void) | undefined;
    import('@tauri-apps/api/window').then(async ({ getCurrentWindow }) => {
      win = getCurrentWindow();
      maximized = await win.isMaximized();
      off = await win.onResized(async () => {
        maximized = (await win?.isMaximized()) ?? false;
      });
    });
    return () => off?.();
  });
</script>

<header class="tbar" data-tauri-drag-region>
  <span class="crumb" data-tauri-drag-region>{crumb}</span>
  <button type="button" class="cmd" onclick={() => (palette.open = true)}>
    <Icon name="find" />Search games, cheats or run a command<span class="push"><Kbd keys="Ctrl K" /></span>
  </button>
  {#if inTauri}
    <div class="wc">
      <button type="button" aria-label="Minimize" onclick={() => win?.minimize()}>
        <svg width="10" height="10" aria-hidden="true"><path d="M0 5.5h10" /></svg>
      </button>
      <button type="button" aria-label={maximized ? 'Restore' : 'Maximize'} onclick={() => win?.toggleMaximize()}>
        {#if maximized}
          <svg width="10" height="10" aria-hidden="true"><path d="M.5 2.5h7v7h-7zM2.5 2.5V.5h7v7h-2" /></svg>
        {:else}
          <svg width="10" height="10" aria-hidden="true"><path d="M.5.5h9v9h-9z" /></svg>
        {/if}
      </button>
      <button type="button" class="close" aria-label="Close" onclick={() => win?.close()}>
        <svg width="10" height="10" aria-hidden="true"><path d="M0 0l10 10M10 0 0 10" /></svg>
      </button>
    </div>
  {/if}
</header>

<style>
  .tbar { grid-column: 2; display: flex; align-items: center; gap: 14px; padding-left: 18px; border-bottom: 1px solid var(--rule); font-size: 13px; color: var(--ink2); }
  .crumb { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; flex: 0 1 auto; }
  .cmd { flex-shrink: 0; margin: 0 auto; width: 420px; height: 26px; display: flex; align-items: center; gap: 8px; padding: 0 4px 0 10px; border: 1px solid var(--rule2); border-radius: var(--radius); color: var(--ink3); background: var(--wash); font-size: 13px; cursor: text; transition: border-color var(--t-fast) var(--ease), background-color var(--t-fast) var(--ease); }
  .cmd:hover { border-color: var(--ink3); background: var(--paper); }
  .cmd .push { display: flex; }
  .cmd :global(.kbd) { line-height: 16px; }
  .wc { display: flex; height: 37px; flex-shrink: 0; }
  .wc button { width: 46px; height: 100%; display: grid; place-items: center; border: 0; background: none; cursor: pointer; transition: background-color var(--t-fast) var(--ease); }
  .wc path { fill: none; stroke: var(--ink2); stroke-width: 1; }
  .wc button:hover { background: var(--wash); }
  .wc .close:hover { background: var(--ink); }
  .wc .close:hover path { stroke: #ffffff; }
  .wc button:focus-visible { outline-offset: -2px; }
</style>
