<script lang="ts">
  import { flip } from 'svelte/animate';
  import { fade, slide } from 'svelte/transition';
  import Button from '../components/Button.svelte';
  import InspectorSection from '../components/InspectorSection.svelte';
  import Segment from '../components/Segment.svelte';
  import { addDumpFolder } from '$lib/folders.svelte';
  import { FAST, MID, ease, ms } from '$lib/motion';
  import { inTauri } from '$lib/status.svelte';
  import { workspace } from '$lib/workspace.svelte';
  import type { AsmLine, Problem } from './api';
  import type { Doc } from './doc.svelte';
  import { problemLine } from './reasons';

  /** The live check: the cheat in front against a build's code, and every problem of the file. */
  let { doc }: { doc: Doc } = $props();

  const check = $derived(doc.check);
  const builds = $derived(doc.model?.builds ?? []);
  const build = $derived(doc.build ?? check?.checked ?? builds[0]?.key ?? '');
  const fresh = $derived(doc.checkedCheat === doc.sel ? check : null);
  const options = $derived(builds.map((b) => ({ value: b.key, label: b.version })));

  function line(l: AsmLine): string {
    const [op, ...rest] = l.text.split(' ');
    return `${l.addr}  ${op.padEnd(5)} ${rest.join(' ')}`;
  }

  async function addFolder(): Promise<void> {
    if (!inTauri) return;
    const { open } = await import('@tauri-apps/plugin-dialog');
    const dir = await open({ directory: true, title: 'Pick a dump folder' });
    if (typeof dir === 'string') {
      await addDumpFolder(dir);
      doc.recheck();
    }
  }

  function port(p: Problem): void {
    const to = p.builds[0];
    if (!to) return;
    workspace.open('port', `${doc.path} to ${to}`, `Port to ${to}`, { file: doc.path, to });
  }

  const meta = $derived(check ? `${check.errors} ${check.errors === 1 ? 'error' : 'errors'}, ${check.warnings} ${check.warnings === 1 ? 'warning' : 'warnings'}` : '');
</script>

<aside class="insp">
  <InspectorSection title="Check against the game's code" meta="live">
    {#if builds.length}
      <Segment label="Build" {options} bind:value={() => build, (b) => doc.pickBuild(b)} />
    {/if}
    {#if fresh}
      {#key `${doc.sel} ${build}`}
        <div class="detail" in:fade={{ duration: ms(FAST) }}>
          {#each fresh.detail as d (d.op)}
            <dl class="kv">
              {#if fresh.detail.length > 1}<dt>Operation</dt><dd class="mono">{d.kind} {d.op + 1}</dd>{/if}
              {#if d.pattern}<dt>Pattern</dt><dd class:ok={d.patternOk} class:bad={!d.patternOk}>{d.pattern}</dd>{/if}
              {#if d.place}<dt>Place</dt><dd class="mono" style="font-size:13px">{d.place}</dd>{/if}
              {#if d.expect}<dt>Expect</dt><dd class:ok={d.expectOk} class:bad={!d.expectOk}>{d.expect}</dd>{/if}
            </dl>
            {#if d.listing.length}
              <pre class="code">{#each d.listing as l, i (i)}{#if l.mark}<em>{line(l).padEnd(36)}{l.mark}</em>{:else}{line(l)}{/if}{'\n'}{/each}</pre>
            {:else if d.note}
              <span class="note">{d.note}</span>
            {/if}
          {/each}
          {#if fresh.detail.some((d) => d.listing.length)}
            <span class="note">The highlighted line is the game's instruction and what the cheat writes in its place.</span>
          {:else if fresh.note}
            <span class="note">{fresh.note}</span>
            {#if !check?.builds.some((b) => b.dump)}
              <Button onclick={addFolder} disabled={!inTauri}>Add a dump folder</Button>
            {/if}
          {:else if !fresh.places.length}
            <span class="note">This cheat has no place yet, so there is nothing to check.</span>
          {:else if !fresh.detail.length}
            <span class="note">This cheat writes to memory only, so there is no code to list. Its places are in the table.</span>
          {/if}
        </div>
      {/key}
    {:else}
      <span class="meta">Checking</span>
    {/if}
  </InspectorSection>
  <div class="last">
    <InspectorSection title="Problems in this file" {meta}>
      {#if check && !check.problems.length}
        <span class="note">Every cheat follows the format and fits every version the file names.</span>
      {/if}
      {#each check?.problems ?? [] as p, i (`${p.cheat} ${p.reason} ${p.text} ${i}`)}
        <div class="prob" animate:flip={{ duration: ms(MID), easing: ease }} transition:slide={{ duration: ms(MID), easing: ease }}>
          <i class="sq" class:warn={p.severity === 'warning'} class:bad={p.severity === 'error'}></i>
          <span class="what"><b>{p.name}</b><br /><span class="note">{problemLine(p, builds.length)}</span></span>
          {#if p.port}
            <Button onclick={() => port(p)}>Port</Button>
          {:else if p.cheat !== null && p.cheat !== doc.sel}
            <Button onclick={() => p.cheat !== null && doc.select(p.cheat)}>Go to</Button>
          {/if}
        </div>
      {/each}
    </InspectorSection>
  </div>
</aside>

<style>
  .detail { display: flex; flex-direction: column; gap: 10px; }
  .code em { font-style: normal; color: var(--ink); background: var(--okbg); display: inline-block; width: 100%; }
  .last { display: contents; }
  .last :global(.sect) { border-bottom: 0; }
  .prob { display: flex; gap: 10px; align-items: flex-start; }
  .prob .sq { margin-top: 6px; }
  .what { flex: 1; }
  .what b { font-weight: 600; }
</style>
