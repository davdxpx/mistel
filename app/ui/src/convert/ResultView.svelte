<script lang="ts">
  import Button from '../components/Button.svelte';
  import Segment from '../components/Segment.svelte';
  import Select from '../components/Select.svelte';
  import State from '../components/State.svelte';
  import TableHead from '../components/TableHead.svelte';
  import { KIND_WORDS, RESULT_KINDS, baseName, buildsOf, counts, fitOf, kindHelp, kindOf, rowsOf, whatOf, type ResultKind } from './plan';
  import { queue } from './commands.svelte';
  import type { CheatRow } from './api';
  import type { Item, Result } from './queue.svelte';

  /** The right side of the Import screen: what the row in front became, cheat by cheat, or what it holds. */
  let { item, result, results, pick = $bindable(0) }: { item: Item | undefined; result: Result | null; results: Result[]; pick: number } = $props();

  let kind = $state<ResultKind | 'all'>('all');
  const COLS = '1.4fr 150px 2fr';

  const rows = $derived(result && item ? rowsOf(result.data, result.refs, item.id) : []);
  const builds = $derived(result && item ? buildsOf(result.data, result.refs, item.id) : []);
  const n = $derived(counts(rows));
  const mncf = $derived(!!result && result.job.sources.every((s) => s.file.kind === 'mncf'));
  const shown = $derived(kind === 'all' ? rows : rows.filter((r) => kindOf(r.outcome) === kind));
  // the strip groups the squares by what the cheats became, in the order of the kinds
  const order = (r: CheatRow) => RESULT_KINDS.findIndex((k) => k.kind === kindOf(r.outcome));
  const strip = $derived([...rows].sort((a, b) => order(a) - order(b)));
  const kinds = $derived([
    { value: 'all' as const, label: 'All', count: rows.length },
    ...RESULT_KINDS.map((k) => ({ value: k.kind, label: k.label, count: n[k.kind], fit: k.fit })),
  ]);
  const format = $derived.by(() => {
    const src = item?.found?.sources ?? [];
    const words = [...new Set(src.map((s) => KIND_WORDS[s.kind]))];
    return words.join(' and ');
  });
  const checked = $derived.by(() => {
    if (mncf) return 'read as it is';
    const c = builds.filter((b) => b.checked);
    if (!c.length) return 'kept as written: no game code to check against';
    const ex = c.reduce((x, b) => x + b.excluded, 0);
    const ids = c.map((b) => b.checked!.slice(0, 8)).join(', ');
    return `checked against ${result?.job.sources.some((s) => s.module && s.module !== 'main') ? 'the module' : 'main'} ${ids}${ex ? `, ${ex} rewritten ${ex === 1 ? 'place' : 'places'} left out` : ''}`;
  });
  const owner = $derived(result ? queue.item(result.owner) : undefined);
  const others = $derived(result ? result.data.builds.filter((b) => !builds.includes(b)).map((b) => b.version) : []);
</script>

{#if !item}
  <div class="empty">
    <span class="h2">Nothing to convert yet</span>
    <span class="note">Drop cheat files, folders or ZIPs on this window, or pick them on the left. Each one converts in turn, and every cheat shows what it became and why.</span>
  </div>
{:else}
  <div class="head">
    <div class="title">
      <span class="h2 mono-name">{item.name}</span>
      {#if result}
        <span class="meta">{format}, {rows.length} {rows.length === 1 ? 'cheat' : 'cheats'}, {checked}</span>
      {:else if item.found}
        <span class="meta">{whatOf(item.found)}</span>
      {/if}
      {#if results.length > 1}
        <span class="push pick">
          <Select
            options={results.map((r, i) => ({ value: String(i), label: r.data.gameName ?? r.data.gameId }))}
            bind:value={() => String(pick), (v) => (pick = Number(v))}
          />
        </span>
      {/if}
    </div>

    {#if result}
      <div class="strip" role="img" aria-label="{rows.length} cheats by what they became">
        {#each strip as r, i (i)}<i class="bar {fitOf(r.outcome)}" class:dim={kind !== 'all' && kindOf(r.outcome) !== kind} title={r.name}></i>{/each}
      </div>
      <Segment label="What the cheats became" options={kinds} bind:value={kind} />
      <span class="note">{kindHelp(kind, n, builds, mncf)}</span>
      {#if result.saved}
        <span class="note selectable">
          {item.id === result.owner ? 'Saved as' : `Merged into ${owner?.name ?? 'another row'}'s file,`}
          <span class="mono">{result.saved}</span>{others.length ? `, with ${others.join(', ')}` : ''}
        </span>
      {:else if result.saveError}
        <span class="note bad-note">Not saved: {result.saveError}
          <Button onclick={() => result && void queue.retrySave(result)}>Save again</Button></span>
      {/if}
      {#each result.data.warnings as w (w)}<span class="note warn-note">{w}</span>{/each}
      {#if result.data.notes.length}
        <span class="note">{result.data.notes.length} {result.data.notes.length === 1 ? 'line' : 'lines'} that {result.data.notes.length === 1 ? 'is' : 'are'} not cheat code went into the file's about.</span>
      {/if}
      {#if result.data.authors.length}<span class="meta">By {result.data.authors.join(', ')}</span>{/if}
    {:else if item.state === 'failed'}
      <span class="note bad-note selectable">{item.message}</span>
    {:else if queue.need(item)}
      <span class="note warn-note">{queue.need(item)}</span>
    {/if}
    {#if item.found?.skipped.length}
      <details class="skipped">
        <summary class="note">{item.found.skipped.length} {item.found.skipped.length === 1 ? 'file' : 'files'} left out</summary>
        {#each item.found.skipped as s (s.name)}<span class="meta selectable"><span class="mono">{s.name}</span>: {s.why}</span>{/each}
      </details>
    {/if}
  </div>

  {#if result}
    <TableHead columns={COLS} labels={['Cheat', 'Became', 'Why']} />
    {#each shown as r, i (`${r.build}-${r.name}-${i}`)}
      <div class="row res" style="grid-template-columns:{COLS}">
        <span class="name">{r.name}{#if builds.length > 1 && r.build}<span class="meta"> {r.build}</span>{/if}</span>
        <State fit={fitOf(r.outcome)}>{RESULT_KINDS.find((k) => k.kind === kindOf(r.outcome))?.label}</State>
        <span class="why">{r.why}{#each r.notes as note (note)}<span class="meta">{note}</span>{/each}</span>
      </div>
    {/each}
  {:else if item.found?.sources.length}
    <TableHead columns="1.6fr 1fr 1.2fr" labels={['File', 'Is', 'Build and game']} />
    {#each item.found.sources as s (s.name)}
      <div class="row res" style="grid-template-columns:1.6fr 1fr 1.2fr">
        <span class="mono src" title={s.name}>{baseName(s.name)}</span>
        <span>{KIND_WORDS[s.kind]}, {s.count}</span>
        <span class="meta mono">{s.version ?? s.buildId?.slice(0, 8) ?? 'build not named'} {s.gameId ?? ''}</span>
      </div>
    {/each}
  {/if}
{/if}

<style>
  .empty { margin: auto; max-width: 420px; display: flex; flex-direction: column; gap: 8px; padding: 24px; text-align: center; }
  .head { padding: 18px 24px 16px; border-bottom: 1px solid var(--rule); display: flex; flex-direction: column; gap: 12px; }
  .title { display: flex; align-items: baseline; gap: 12px; }
  .mono-name { overflow-wrap: anywhere; }
  .pick { min-width: 220px; }
  .strip { display: grid; grid-template-columns: repeat(auto-fill, 10px); gap: 3px; }
  .bar { display: block; height: 22px; transition: opacity var(--t-mid) var(--ease); }
  .bar.ok { background: var(--cell-ok); } .bar.warn { background: var(--cell-warn); }
  .bar.bad { background: var(--cell-bad); } .bar.off { background: var(--cell-off); }
  .bar.dim { opacity: 0.25; }
  .res { cursor: default; align-items: start; padding-top: 12px; padding-bottom: 12px; }
  .res:hover { background: none; }
  .name { font-weight: 500; }
  .why { color: var(--ink2); font-size: 13px; display: flex; flex-direction: column; gap: 2px; user-select: text; }
  .src { font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .warn-note { color: var(--warn); }
  .bad-note { color: var(--bad); display: flex; align-items: center; gap: 10px; }
  .skipped { display: flex; flex-direction: column; gap: 4px; }
  .skipped summary { cursor: pointer; }
</style>
