<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { fade } from 'svelte/transition';
  import Button from '../components/Button.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import Row from '../components/Row.svelte';
  import Segment from '../components/Segment.svelte';
  import State from '../components/State.svelte';
  import TableHead from '../components/TableHead.svelte';
  import Tag from '../components/Tag.svelte';
  import { handoff } from '$lib/handoff.svelte';
  import { library } from '$lib/library/store.svelte';
  import { FAST, ms } from '$lib/motion';
  import {
    afterCell, beforeCell, canAccept, canLeave, howText, kindFit, kindOf, kinds, KIND_WORDS, offNote, placeFacts, placeText,
    progressShare, progressText, shownVersion, subLine, summary, tabTitle, takes, undecided, writeWords,
  } from '$lib/port/model';
  import { message } from '$lib/port/store.svelte';
  import type { CheatView, Line } from '$lib/port/types';
  import { workspace } from '$lib/workspace.svelte';
  import { fixCheat, inputsOf, openAt, runOf, setup, writeRun, type PortTab } from './tab';

  /** One port: what became of each cheat before and after, the code at its places, and the player's decisions. */
  let { tab }: { tab: PortTab } = $props();

  const COLS = '1.3fr 110px 110px 1.6fr';
  const run = $derived(runOf(tab));
  const v = $derived(run.view);
  const inPack = $derived(!!tab.data.inPack);
  const sum = $derived(v ? summary(v, run.decisions) : null);
  const rest = $derived(v && run.phase === 'done' ? undecided(v, run.decisions) : []);
  const c = $derived(run.current);
  const live = $derived(run.phase === 'running' || run.phase === 'stopping');
  const frozen = $derived(run.phase !== 'done');
  const cols = $derived(Math.max(1, Math.min(v?.cheats.length ?? 1, 80)));
  const pools = $derived(v?.cheats.filter((x) => x.outcome === 'data-unused').length ?? 0);
  const leftAny = $derived(v?.cheats.some((x) => afterCell(x, run.decisions[x.id]) === 'off') ?? false);
  const leaf = (p: string) => p.split(/[\\/]/).pop() || p;

  let problems = $state<string[]>([]);
  let resolving = $state(false);
  let list: HTMLElement | undefined = $state();

  // a tab opens its run: at once where it knows its mains, else through the library's dumps (a tab another screen
  // opened with a file and a version, or one from an older start)
  $effect(() => {
    if (run.phase !== 'idle') return;
    untrack(() => void begin());
  });

  async function begin(): Promise<void> {
    const inputs = inputsOf(tab);
    if (inputs) return run.start(inputs);
    resolving = true;
    problems = [];
    try {
      if (!library.index) await library.start();
      await setup.load(tab.data.file, tab.data.inPack ?? null, tab.data.to, tab.data.from);
      const i = setup.inputs();
      problems = setup.problems;
      if (i) {
        Object.assign(tab.data, { old: i.old, new: i.new, from: i.from, version: i.version });
        workspace.save();
        await run.start(i);
      }
    } catch (e) {
      problems = [message(e)];
    } finally {
      resolving = false;
    }
  }

  function again(): void {
    const inputs = inputsOf(tab);
    if (inputs) void run.start(inputs);
    else void begin();
  }

  // decisions not written yet show as the tab's unsaved dot; the tab names its file and version
  $effect(() => workspace.setDirty(tab.id, run.unsaved));
  $effect(() => workspace.setTitle(tab.id, tabTitle(tab.data.file, tab.data.inPack ?? null, tab.data.to)));

  // J and K keep the selected row in sight
  $effect(() => {
    void run.sel;
    void tick().then(() => list?.querySelector('[aria-pressed="true"]')?.scrollIntoView({ block: 'nearest' }));
  });

  function decisionWord(x: CheatView): string | null {
    const d = run.decisions[x.id];
    if (d === 'accept') return 'Accepted';
    if (d === 'leave') return 'Left out';
    if (d === 'fix') return 'Fix by hand';
    return null;
  }

  function decisionNote(x: CheatView, version: string): string {
    const d = run.decisions[x.id];
    if (run.phase === 'written') return takes(x, d) ? `Written with its places in ${version}.` : 'Written as it was.';
    if (d === 'fix') return 'The file is written with the places that were found, then the cheat opens in the editor.';
    if (d === 'leave') return x.good ? `Left out: it stays as it was, without a place in ${version}.` : 'It stays as it was.';
    if (!x.changes && x.good) return `Nothing to change: it fits ${version} as it is.`;
    if (!x.good) return `It stays as it was. Fix it by hand to give it a place in ${version}.`;
    if (d === 'accept') return `Accepted: the file takes its new places.`;
    return `Waiting: the file takes its new places unless you leave it out.`;
  }

  function asm(l: Line): string {
    const [op, ...more] = l.text.split(' ');
    return more.length ? `${op.padEnd(4)} ${more.join(' ')}` : op;
  }

  function release(): void {
    // the pack, with the ported file written beside it to go into its next version
    handoff.release = { path: tab.data.file, takeIn: run.written ? { file: run.written.path, inPack: tab.data.inPack ?? null } : null };
    workspace.go('release');
  }
</script>

{#snippet listing(lines: Line[], bad: boolean)}<div class="code">{#each lines as l, i (i)}<span class="ln" class:mark={l.mark} class:bad={l.mark && bad} title="{l.addr}  {l.bytes}  {l.text}">{asm(l)}</span>{/each}</div>{/snippet}

<PageHeader title="Port to {v?.new.version ?? shownVersion(tab.data.to)}" sub={v ? subLine(v, inPack ? tab.data.file : null) : leaf(tab.data.inPack ?? tab.data.file)} mono>
  {#if live}
    <Button keys="Escape" disabled={run.phase === 'stopping'} onclick={() => void run.stop()}>{run.phase === 'stopping' ? 'Stopping' : 'Stop'}</Button>
  {:else if v && run.phase === 'done'}
    {#if rest.length}<Button onclick={() => run.leaveRest()}>Leave out the rest</Button>{/if}
    <Button variant="pri" keys="Ctrl S" onclick={() => void writeRun(run)}>{writeWords(v, inPack)}</Button>
  {:else if run.phase === 'writing'}
    <Button variant="pri" disabled>Writing</Button>
  {:else if run.phase === 'written' && run.written}
    {@const w = run.written}
    <Button onclick={again}>Port again</Button>
    {#if inPack}<Button title="Release with {leaf(tab.data.file)}" onclick={release}>Open Release</Button>{/if}
    <Button variant="pri" onclick={() => openAt(w.path, run.sel)}>Open in the editor</Button>
  {:else if run.phase === 'failed' || run.phase === 'stopped' || problems.length}
    <Button onclick={() => workspace.go('port')}>Change the setup</Button>
    <Button variant="pri" onclick={again}>Run again</Button>
  {/if}
</PageHeader>

{#if live || resolving}
  <div class="wait" in:fade={{ duration: ms(FAST) }}>
    <div class="bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(progressShare(run.progress) * 100)}>
      <i style="width:{progressShare(run.progress) * 100}%"></i>
    </div>
    <span class="note">{resolving ? 'Looking for the dumps of both versions' : run.phase === 'stopping' ? 'Stopping after this cheat' : progressText(run.progress)}</span>
  </div>
{:else if problems.length}
  <div class="msg">
    <span class="h3">The port cannot run yet</span>
    {#each problems as p (p)}<State fit="bad">{p}</State>{/each}
    <span class="note">Change the setup to pick the dumps by hand, or add a dump folder there.</span>
  </div>
{:else if run.phase === 'failed'}
  <div class="msg">
    <span class="h3">The port did not run</span>
    <span class="note selectable">{run.error}</span>
  </div>
{:else if run.phase === 'stopped'}
  <div class="msg">
    <span class="h3">Stopped</span>
    <span class="note">The port stopped before it was done. Nothing was written.</span>
  </div>
{:else if v && sum}
  {#if run.phase === 'written' && run.written}
    {@const w = run.written}
    <div class="strip" in:fade={{ duration: ms(FAST) }}>
      <State fit={w.fit === w.total ? 'ok' : 'warn'}>Wrote {leaf(w.path)}, checked after writing: {w.fit} of {w.total} cheats fit {shownVersion(w.version)}</State>
      {#if inPack}<span class="note">{leaf(tab.data.file)} is as it was. Release makes a new version of the pack with this file.</span>{/if}
    </div>
  {:else if run.writeError}
    <div class="strip"><State fit="bad">{run.writeError}</State></div>
  {/if}
  <div class="sum">
    <div class="big">
      <span class="n">{sum.fit}<span class="of">&nbsp;of {sum.total}</span></span>
      <span class="note">{sum.note}</span>
    </div>
    <div class="bands">
      {#each [{ label: 'Before the port', after: false }, { label: 'After the port', after: true }] as b (b.label)}
        <div class="band">
          <span class="meta">{b.label}</span>
          <div class="cells" style="grid-template-columns:repeat({cols},minmax(0,1fr))" class:small={v.cheats.length > 80}>
            {#each v.cheats as x (x.index)}
              {@const fit = b.after ? afterCell(x, run.decisions[x.id]) : beforeCell(x)}
              <button
                type="button"
                tabindex="-1"
                class="cell {fit}"
                class:dim={run.kind !== 'all' && kindOf(x) !== run.kind}
                class:at={x.index === run.sel}
                aria-label="{x.name}, {b.label.toLowerCase()}"
                title={x.name}
                onclick={() => (run.sel = x.index)}
              ></button>
            {/each}
          </div>
        </div>
      {/each}
      <div class="legend">
        <span class="st"><i class="sq ok"></i>Fits</span>
        <span class="st"><i class="sq warn"></i>Not ported yet</span>
        <span class="st"><i class="sq bad"></i>Stays off, needs a hand</span>
        {#if leftAny}<span class="st"><i class="sq off"></i>Left out</span>{/if}
      </div>
    </div>
  </div>
  <div class="filters">
    <Segment label="Filter by outcome" options={kinds(v)} bind:value={() => run.kind, (k) => run.filter(k)} />
  </div>
  <div class="split">
    <section class="list" bind:this={list}>
      <TableHead columns={COLS} labels={['Cheat', v.old.version, v.new.version, 'How it was found']} />
      {#each run.list as x (x.index)}
        {@const word = decisionWord(x)}
        <Row columns={COLS} selected={x.index === run.sel} onclick={() => (run.sel = x.index)}>
          <span class="st name"><i class="sq {afterCell(x, run.decisions[x.id])}"></i><span class="cut">{x.name}</span>{#if word}<Tag>{word}</Tag>{/if}</span>
          <span class="mono off2">{placeText(x, 'old')}</span>
          <span class="mono off1">{placeText(x, 'new')}</span>
          <span class="how">{howText(x, v.new.version)}</span>
        </Row>
      {:else}
        <div class="empty note">No cheat has this outcome.</div>
      {/each}
    </section>
    <aside class="insp">
      {#if c}
        {#key c.index}
          <div class="sect" in:fade={{ duration: ms(FAST) }}>
            <div class="ihead">
              <span class="h3 title">{c.name}</span>
              <span class="st push {kindFit(kindOf(c))}">{KIND_WORDS[kindOf(c)] ?? c.outcome}</span>
            </div>
            {#each c.places as p, i (i)}
              {#if c.places.length > 1}<span class="meta">{p.op} {i + 1} of {c.places.length}</span>{/if}
              <div class="cols">
                <div>
                  <div class="meta head">{v.old.version} <span class="mono">{p.old ?? 'none'}</span></div>
                  {#if p.oldListing.length}{@render listing(p.oldListing, false)}{/if}
                </div>
                <div>
                  <div class="meta head">{v.new.version} <span class="mono">{c.good || p.outcome === 'changed' ? (p.new ?? 'none') : 'none'}</span></div>
                  {#if p.newListing.length}{@render listing(p.newListing, !c.good)}{/if}
                </div>
              </div>
              {#if p.listed === 'uses'}<span class="meta">The code that uses the place in data, in both builds</span>{/if}
              <dl class="kv">
                {#each placeFacts(c, p, v.old, v.new) as f (f.k)}<dt>{f.k}</dt><dd class={f.cls} class:mono={f.k.startsWith('Bytes')}>{f.v}</dd>{/each}
              </dl>
            {:else}
              <span class="note">The cheat has no place in main to port.</span>
            {/each}
            {#if !c.good}<span class="note">{c.words[0].toUpperCase() + c.words.slice(1)}.</span>{/if}
            {#if offNote(c, v.new.version)}<span class="note bad">{offNote(c, v.new.version)}</span>{/if}
          </div>
        {/key}
        <div class="sect">
          <div class="acts">
            <Button variant="pri" keys="A" disabled={frozen || !canAccept(c)} onclick={() => run.decide(c.index, 'accept')}>Accept</Button>
            <Button keys="L" disabled={frozen || (c.good && !canLeave(c))} onclick={() => run.decide(c.index, 'leave')}>Leave out</Button>
            <Button keys="E" disabled={run.phase !== 'done' && run.phase !== 'written'} onclick={() => void fixCheat(run, c.index)}>Fix by hand</Button>
          </div>
          <span class="note">{decisionNote(c, v.new.version)}</span>
          <span class="note">J and K move through the list. Accepted cheats keep their id, so what players set stays.</span>
        </div>
        <div class="sect last">
          <span class="note">
            Mistel reads only the two main modules from your dumps folder.{#if pools}{' '}A place inside a large memory pool that code only reaches by its start cannot be ported from code alone:
              {pools === 1 ? 'the one here needs' : `the ${pools} here need`} Muninn, which finds such places in the running game.{/if}
          </span>
        </div>
      {/if}
    </aside>
  </div>
{/if}

<style>
  .wait { padding: 28px 24px; display: flex; flex-direction: column; gap: 10px; max-width: 640px; }
  .bar { height: 6px; background: var(--wash); border: 1px solid var(--rule); border-radius: var(--radius); overflow: hidden; }
  .bar i { display: block; height: 100%; background: var(--leaf); transition: width var(--t-mid) var(--ease); }
  .msg { padding: 28px 24px; display: flex; flex-direction: column; gap: 8px; align-items: flex-start; max-width: 760px; }
  .strip { display: flex; align-items: center; gap: 16px; padding: 10px 24px; border-bottom: 1px solid var(--rule); background: var(--wash); }
  .sum { display: grid; grid-template-columns: 200px minmax(0, 1fr); gap: 24px; align-items: center; padding: 18px 24px; border-bottom: 1px solid var(--rule); }
  .big { display: flex; flex-direction: column; }
  .n { font-size: 52px; font-weight: 700; letter-spacing: -0.03em; line-height: 1; }
  .of { font-size: 24px; color: var(--ink3); }
  .bands { display: flex; flex-direction: column; gap: 8px; }
  .band { display: grid; grid-template-columns: 110px 1fr; gap: 12px; align-items: center; }
  .cells { display: grid; gap: 3px; }
  .cell { display: block; height: 22px; padding: 0; border: 0; cursor: pointer; transition: background-color var(--t-mid) var(--ease), opacity var(--t-mid) var(--ease); }
  .cells.small .cell { height: 10px; }
  .cell.ok { background: var(--cell-ok); }
  .cell.warn { background: var(--cell-warn); }
  .cell.bad { background: var(--cell-bad); }
  .cell.off { background: var(--cell-off); }
  .cell.dim { opacity: 0.25; }
  .cell.at { outline: 2px solid var(--ink); outline-offset: 1px; }
  .legend { display: flex; gap: 16px; padding-left: 122px; font-size: 13px; color: var(--ink2); }
  .legend .st { font-weight: 400; }
  .filters { display: flex; align-items: center; gap: 12px; padding: 12px 24px; border-bottom: 1px solid var(--rule); flex-wrap: wrap; }
  .split { flex: 1; min-height: 0; display: grid; grid-template-columns: minmax(0, 1fr) 440px; }
  .list { overflow: auto; min-height: 0; }
  .list :global(.thead) { position: sticky; top: 0; z-index: 1; }
  .list :global(.row) { scroll-margin-top: 34px; }
  .name { font-size: 14px; font-weight: 500; color: var(--ink); }
  .cut { overflow: hidden; text-overflow: ellipsis; }
  .off2 { font-size: 13px; color: var(--ink2); }
  .off1 { font-size: 13px; }
  .how { font-size: 13px; color: var(--ink2); }
  .empty { padding: 18px 24px; }
  .ihead { display: flex; align-items: baseline; gap: 8px; }
  .title { font-size: 16px; }
  .cols { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; }
  .head { margin-bottom: 4px; }
  .code { padding: 8px 10px; overflow: hidden; }
  .ln { display: block; overflow: hidden; text-overflow: ellipsis; white-space: pre; }
  .ln.mark { color: var(--ink); background: var(--okbg); }
  .ln.mark.bad { background: var(--badbg); }
  .acts { display: flex; gap: 8px; }
  .acts :global(.btn) { flex: 1; }
  .last { border-bottom: 0; }
  .note.bad { color: var(--bad); }
</style>
