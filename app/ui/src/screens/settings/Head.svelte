<script lang="ts">
  /** The head of a settings section: its title and what it is for. */
  let { title, note }: { title: string; note?: string } = $props();
</script>

<div class="head"><span class="h2">{title}</span>{#if note}<span class="note">{note}</span>{/if}</div>

<style>
  .head { display: flex; flex-direction: column; gap: 4px; }
</style>
