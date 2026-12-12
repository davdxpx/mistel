<script lang="ts">
  import type { Snippet } from 'svelte';
  import { fade } from 'svelte/transition';
  import Button from './Button.svelte';
  import { FAST, ms } from '$lib/motion';

  /**
   * A confirmation before a step that cannot be taken back: what it is, each fact as a row, and the two answers.
   * Esc cancels, Ctrl Enter confirms. Rows and rules, 5px corners, no shadow.
   */
  interface Row {
    label: string;
    value: string;
    mono?: boolean;
  }
  let {
    title,
    note,
    rows,
    confirmLabel,
    cancelLabel = 'Cancel',
    onanswer,
    footer,
  }: {
    title: string;
    note?: string;
    rows: Row[];
    confirmLabel: string;
    cancelLabel?: string;
    onanswer: (yes: boolean) => void;
    footer?: Snippet;
  } = $props();

  let confirmBtn: HTMLElement | undefined = $state();

  function keydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onanswer(false);
    } else if (e.key === 'Enter' && e.ctrlKey) {
      e.preventDefault();
      e.stopPropagation();
      onanswer(true);
    }
  }

  $effect(() => {
    confirmBtn?.querySelector('button')?.focus();
  });
</script>

<svelte:window onkeydown={keydown} />

<div class="scrim" transition:fade={{ duration: ms(FAST) }}>
  <div class="dlg" role="dialog" aria-modal="true" aria-label={title}>
    <div class="dh">
      <span class="h2">{title}</span>
      {#if note}<span class="note">{note}</span>{/if}
    </div>
    {#each rows as r (r.label)}
      <div class="dl"><span class="k">{r.label}</span><span class:mono={r.mono}>{r.value}</span></div>
    {/each}
    <div class="df">
      {@render footer?.()}
      <span class="push"></span>
      <Button keys="Esc" onclick={() => onanswer(false)}>{cancelLabel}</Button>
      <span bind:this={confirmBtn}><Button variant="pri" keys="Ctrl Enter" onclick={() => onanswer(true)}>{confirmLabel}</Button></span>
    </div>
  </div>
</div>

<style>
  .scrim { position: absolute; inset: 0; background: rgba(23, 26, 18, 0.32); display: flex; align-items: flex-start; justify-content: center; padding-top: 90px; z-index: 40; }
  .dlg { width: 600px; background: var(--paper); border: 1px solid var(--rule2); border-radius: var(--radius); display: flex; flex-direction: column; }
  .dh { padding: 16px 20px 12px; border-bottom: 1px solid var(--rule); display: flex; flex-direction: column; gap: 4px; }
  .dl { display: grid; grid-template-columns: 140px minmax(0, 1fr); gap: 12px; padding: 9px 20px; border-bottom: 1px solid var(--rule); font-size: 14px; overflow-wrap: anywhere; }
  .dl .mono { font-size: 13px; }
  .k { color: var(--ink2); }
  .df { padding: 12px 20px; display: flex; gap: 8px; align-items: center; }
</style>
