<script lang="ts">
  import { slide } from 'svelte/transition';
  import { MID, ease, ms } from '$lib/motion';
  import type { Doc } from './doc.svelte';

  /** The whole file as TOML. Typing here updates the form once the text reads; it is what Ctrl S saves. */
  let { doc }: { doc: Doc } = $props();

  function key(e: KeyboardEvent & { currentTarget: HTMLTextAreaElement }) {
    if (e.key !== 'Tab' || e.shiftKey || e.ctrlKey) return;
    // Tab indents by two spaces, as the file's sub-tables are indented.
    e.preventDefault();
    const t = e.currentTarget;
    t.setRangeText('  ', t.selectionStart, t.selectionEnd, 'end');
    doc.setText(t.value);
  }
</script>

{#if doc.error}
  <div class="err" transition:slide={{ duration: ms(MID), easing: ease }}>
    <span class="bad mono">{doc.error.code}</span><span class="note selectable">{doc.error.message}</span>
  </div>
{/if}
<textarea
  class="code src"
  spellcheck="false"
  aria-label="Source of the file as TOML"
  value={doc.text}
  oninput={(e) => doc.setText(e.currentTarget.value)}
  onkeydown={key}
></textarea>

<style>
  .src { flex: 1; min-height: 360px; margin: 18px 24px; padding: 16px 18px; color: var(--ink); resize: none; outline: none; }
  .src:focus-visible { outline: 2px solid var(--ink); outline-offset: 1px; }
  .err { margin: 16px 24px 0; padding: 10px 14px; border: 1px solid var(--rule); border-radius: var(--radius); background: var(--badbg); display: flex; gap: 10px; font-size: 13px; align-items: baseline; }
</style>
