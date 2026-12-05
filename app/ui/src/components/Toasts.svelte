<script lang="ts">
  import { fly } from 'svelte/transition';
  import { flip } from 'svelte/animate';
  import { toasts } from '$lib/toasts.svelte';
  import { FAST, MID, ease, ms } from '$lib/motion';
  import Icon from './Icon.svelte';

  const SQ = { info: 'off', ok: 'ok', warn: 'warn', bad: 'bad' } as const;
</script>

<div class="toasts" role="status" aria-live="polite">
  {#each toasts.list as t (t.id)}
    <div class="toast" animate:flip={{ duration: ms(MID) }} in:fly={{ y: 10, duration: ms(MID), easing: ease }} out:fly={{ x: 16, duration: ms(FAST) }}>
      <i class="sq {SQ[t.kind]}"></i>
      <span class="text">{t.text}</span>
      {#if t.action}
        <button type="button" class="act" onclick={() => { t.action?.run(); toasts.dismiss(t.id); }}>{t.action.label}</button>
      {/if}
      <button type="button" class="x" aria-label="Dismiss" onclick={() => toasts.dismiss(t.id)}><Icon name="close" size={14} /></button>
    </div>
  {/each}
</div>

<style>
  .toasts { position: fixed; right: 16px; bottom: 38px; display: flex; flex-direction: column; gap: 8px; align-items: flex-end; z-index: 30; pointer-events: none; }
  .toast { pointer-events: auto; display: flex; align-items: center; gap: 10px; min-height: 40px; max-width: 420px; padding: 0 6px 0 14px; background: var(--ink); color: var(--bar-text); border-radius: var(--radius); font-size: 14px; }
  .text { flex: 1; padding: 9px 0; }
  .act { border: 0; background: none; color: var(--leaf); font-weight: 600; cursor: pointer; padding: 4px 6px; border-radius: 4px; }
  .act:hover { background: var(--ink-hover); }
  .x { border: 0; background: none; color: var(--bar-text); width: 28px; height: 28px; display: grid; place-items: center; cursor: pointer; border-radius: 4px; }
  .x:hover { background: var(--ink-hover); }
</style>
